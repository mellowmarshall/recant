use crate::key_gen_ir;
use crate::q16_round_shift_ir;
use recant_backend::Compiled;
use recant_backend::exec::Outcome;
use recant_emu::machine::Dir as EmuDir;
use recant_lift::Lifted;
use recant_mir::interp::run;
use recant_mir::ir::Dir;
use recant_mir::wf::Checked;
use recant_workloads::q16;

fn lift_fn(ir: &str, sym: &str) -> Lifted {
    recant_lift::lift(ir, sym).unwrap_or_else(|e| panic!("{sym}: {e}"))
}

fn run_words(l: &Lifted, c: &Checked, pisa: Option<&Compiled>, inputs: &[u32]) -> Vec<u32> {
    let start = l.store(inputs);
    let end = run(c, Dir::Forward, l.fuel(), 64, &start).expect("R-MIR forward");
    assert_eq!(
        run(c, Dir::Backward, l.fuel(), 64, &end),
        Ok(start.clone()),
        "R-MIR backward"
    );
    assert_eq!(&end[..inputs.len()], inputs, "inputs unchanged");
    for (k, w) in end.iter().enumerate().skip(inputs.len()) {
        assert!(l.outputs.contains(&k) || *w == 0, "ancilla {k} cleared");
    }
    if let Some(p) = pisa {
        for (from, to, dir) in [
            (&start, &end, EmuDir::Forward),
            (&end, &start, EmuDir::Backward),
        ] {
            match p.run(p.load(from, dir), 50_000_000) {
                Outcome::Done(got) => assert_eq!(&got, to, "PISA-T {dir:?}"),
                other => panic!("PISA-T {dir:?}: {other:?}"),
            }
        }
    }
    l.outputs.iter().map(|&k| end[k]).collect()
}

fn pack_inputs(v: i128, s: u32) -> [u32; 5] {
    let u = v as u128;
    [
        u as u32,
        (u >> 32) as u32,
        (u >> 64) as u32,
        (u >> 96) as u32,
        s,
    ]
}

fn unpack_i128(ws: &[u32]) -> i128 {
    assert_eq!(ws.len(), 4);
    let u = ws
        .iter()
        .enumerate()
        .fold(0u128, |a, (k, &w)| a | (u128::from(w) << (32 * k)));
    u as i128
}

fn wrapping_round_shift(v: i128, s: u32) -> i128 {
    if s == 0 {
        v
    } else {
        v.wrapping_shr(s)
            .wrapping_add(v.wrapping_shr(s.wrapping_sub(1)) & 1)
    }
}

fn shift_boundaries() -> &'static [u32] {
    &[
        0, 1, 2, 15, 16, 17, 31, 32, 33, 63, 64, 65, 95, 96, 97, 126, 127,
    ]
}

fn value_extremes() -> Vec<i128> {
    vec![
        0,
        1,
        -1,
        2,
        -2,
        3,
        -3,
        4,
        -4,
        i128::MIN,
        i128::MIN + 1,
        i128::MAX,
        i128::MAX - 1,
        (1i128 << 32) - 1,
        -(1i128 << 32),
        (1i128 << 64) - 1,
        1i128 << 64,
        -(1i128 << 64),
        -((1i128 << 64) + 1),
        (1i128 << 96) - 1,
        -(1i128 << 96),
        i128::MIN + (1i128 << 126),
        0x0123_4567_89ab_cdef_fedc_ba98_7654_3210u128 as i128,
        -0x0123_4567_89ab_cdef_fedc_ba98_7654_3210i128,
    ]
}

#[test]
fn q16_round_shift_lifts_and_runs_bit_exact_on_both_engines() {
    let (m, t) = (env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"));
    let ir0 = q16_round_shift_ir::whole_dbg0(m, t);
    let ir2 = q16_round_shift_ir::whole_dbg2(m, t);
    let sym0 = q16_round_shift_ir::symbol(ir0);
    let sym2 = q16_round_shift_ir::symbol(ir2);
    let l0 = lift_fn(ir0, &sym0);
    let l2 = lift_fn(ir2, &sym2);
    assert_eq!(l0.inputs, [32; 5], "v (4 words) + s (1 word)");
    assert_eq!(l0.outputs.len(), 4, "i128 result words");
    assert!(l0.memory.is_none(), "pure scalar");
    assert!(l0.unrolled.is_empty(), "straight-line, no loops");
    assert!(!crate::support::has_burn(&l0.module), "zero Burn");
    assert_eq!(l2.module, l0.module, "dbg2 lifts identically to dbg0");
    assert_eq!(l2.stats.llvm_instructions, l0.stats.llvm_instructions);

    let outer = key_gen_ir::ir(m, t);
    if let Some(osym) = q16_round_shift_ir::try_symbol(outer) {
        let lo = lift_fn(outer, &osym);
        assert_eq!(lo.module, l0.module, "outer-env IR lifts identically");
    }

    let c = l0.checked().expect("checked R-MIR");
    let pisa = recant_backend::compile(&c).expect("compiles to PISA-T");

    let ties: &[(i128, u32, i128)] = &[
        (-1, 1, 0),
        (-3, 1, -1),
        (1, 1, 1),
        (i128::MAX, 1, 1i128 << 126),
        (i128::MIN, 127, -1),
        (i128::MIN + (1i128 << 126), 127, 0),
        (1i128 << 126, 127, 1),
        ((1i128 << 126) - 1, 127, 0),
    ];
    for &(v, s, want) in ties {
        assert_eq!(q16::round_shift(v, s), want, "native tie ({v}, {s})");
        let got = unpack_i128(&run_words(&l0, &c, Some(&pisa), &pack_inputs(v, s)));
        assert_eq!(got, want, "lifted tie ({v}, {s})");
    }

    let vals = value_extremes();
    for &s in shift_boundaries() {
        for &v in &vals {
            let got = unpack_i128(&run_words(&l0, &c, Some(&pisa), &pack_inputs(v, s)));
            assert_eq!(got, q16::round_shift(v, s), "round_shift({v:#x}, {s})");
        }
    }

    for &s in &[128u32, 129, 255, u32::MAX] {
        for &v in &[0i128, 1, -1, 2, -2, -3, i128::MIN, i128::MAX] {
            let got = unpack_i128(&run_words(&l0, &c, Some(&pisa), &pack_inputs(v, s)));
            assert_eq!(
                got,
                wrapping_round_shift(v, s),
                "wrapping round_shift({v:#x}, {s})"
            );
        }
    }
}

#[test]
fn q16_round_shift_near_misses_refused_and_mutants_disagree() {
    let (m, t) = (env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"));
    let ir0 = q16_round_shift_ir::whole_dbg0(m, t);
    let misses = q16_round_shift_ir::near_misses(ir0);
    assert_eq!(misses.len(), 22);
    for nm in &misses {
        let lift_err = recant_lift::lift(&nm.ir, &nm.read)
            .expect_err(nm.what)
            .to_string();
        if nm.lowered {
            let (_, low_err) =
                recant_lift::wide128_arith::lowered(&nm.ir, &nm.read).expect_err(nm.what);
            assert!(low_err.contains(&nm.lifter), "{}: {low_err}", nm.what);
        } else {
            assert!(lift_err.contains(&nm.lifter), "{}: {lift_err}", nm.what);
        }
    }

    let probes: &[(i128, u32)] = &[
        (-4, 1),
        (1, 1),
        (3, 1),
        (4, 1),
        (1i128 << 64, 64),
        (1i128 << 64, 65),
        (-1, 1),
        (i128::MIN, 1),
    ];
    for mut_case in q16_round_shift_ir::mutants(ir0) {
        let l = lift_fn(&mut_case.ir, &mut_case.sym);
        let c = l.checked().expect("mutant checked");
        let differs = probes.iter().any(|&(v, s)| {
            unpack_i128(&run_words(&l, &c, None, &pack_inputs(v, s))) != q16::round_shift(v, s)
        });
        assert!(
            differs,
            "mutant `{}` must disagree with native",
            mut_case.what
        );
    }
}
