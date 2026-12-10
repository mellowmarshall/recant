//! Production `recant_workloads::q16::round_div` (#1730) on RV32IM LLVM IR from
//! the whole `recant-workloads` library (`debuginfo=0` and `debuginfo=2`) and
//! `q16.rs` alone (`debuginfo=0` and `debuginfo=2`): lifts cleanly with zero
//! `Burn`, clean ancilla recovery, `dbg0 == dbg2` parity, and bit-exact forward
//! and backward execution on R-MIR and compiled PISA-T across all edge cases.

use crate::q16_round_div_ir;
use crate::q16_round_div_near;
use recant_backend::Compiled;
use recant_backend::exec::Outcome;
use recant_emu::machine::Dir as EmuDir;
use recant_lift::Lifted;
use recant_mir::interp::run;
use recant_mir::ir::Dir;
use recant_mir::wf::Checked;
use recant_workloads::q16::{self, Q16Error};

fn whole_dbg0() -> &'static str {
    q16_round_div_ir::whole_dbg0(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn whole_dbg2() -> &'static str {
    q16_round_div_ir::whole_dbg2(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn standalone_dbg0() -> &'static str {
    q16_round_div_ir::standalone_dbg0(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn standalone_dbg2() -> &'static str {
    q16_round_div_ir::standalone_dbg2(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn lift_fn(ir: &str, sym: &str) -> Lifted {
    recant_lift::lift(ir, sym).unwrap_or_else(|e| panic!("{sym}: {e}"))
}

fn split128(v: i128) -> [u32; 4] {
    let u = v as u128;
    [
        u as u32,
        (u >> 32) as u32,
        (u >> 64) as u32,
        (u >> 96) as u32,
    ]
}

fn join128(ws: &[u32]) -> i128 {
    let u = u128::from(ws[0])
        | (u128::from(ws[1]) << 32)
        | (u128::from(ws[2]) << 64)
        | (u128::from(ws[3]) << 96);
    u as i128
}

fn inputs_of(n: i128, d: i128) -> [u32; 8] {
    let a = split128(n);
    let b = split128(d);
    [a[0], a[1], a[2], a[3], b[0], b[1], b[2], b[3]]
}

fn decode(ws: &[u32]) -> Result<i128, Q16Error> {
    match ws {
        [0, 0, w0, w1, w2, w3] => Ok(join128(&[*w0, *w1, *w2, *w3])),
        [1, e, 0, 0, 0, 0] => Err(match e {
            0 => Q16Error::Overflow,
            1 => Q16Error::DivisionByZero,
            other => panic!("unexpected Q16Error discriminant {other}"),
        }),
        other => panic!("not Result<i128, Q16Error>: {other:?}"),
    }
}

fn encode(r: Result<i128, Q16Error>) -> Vec<u32> {
    match r {
        Ok(v) => {
            let w = split128(v);
            vec![0, 0, w[0], w[1], w[2], w[3]]
        }
        Err(e) => vec![1, e as u32, 0, 0, 0, 0],
    }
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
            match p.run(p.load(from, dir), 100_000_000) {
                Outcome::Done(got) => assert_eq!(&got, to, "PISA-T {dir:?}"),
                other => panic!("PISA-T {dir:?}: {other:?}"),
            }
        }
    }
    l.outputs.iter().map(|&k| end[k]).collect()
}

fn cases() -> Vec<(i128, i128)> {
    let d32 = 1i128 << 30;
    let d64 = (1i128 << 62) + 6;
    let d96 = (1i128 << 94) + 12;
    let d126 = (1i128 << 125) + 4;
    vec![
        // d == 0
        (0, 0),
        (1, 0),
        (-1, 0),
        (i128::MIN, 0),
        (i128::MAX, 0),
        // Overflow boundaries: MIN / -1, d == MIN, MIN / d < 0
        (i128::MIN, -1),
        (i128::MIN, -2),
        (0, i128::MIN),
        (1, i128::MIN),
        (-1, i128::MIN),
        (i128::MAX, i128::MIN),
        (i128::MIN, i128::MIN),
        // MIN / d > 0 (valid! no overflow)
        (i128::MIN, 1),
        (i128::MIN, 2),
        (i128::MIN, 3),
        (i128::MIN, i128::MAX),
        (i128::MIN, d64),
        (i128::MIN, d96),
        // i128::MAX edges
        (i128::MAX, 1),
        (i128::MAX, -1),
        (i128::MAX, 2),
        (i128::MAX, -2),
        (i128::MAX, i128::MAX),
        (i128::MAX, -i128::MAX),
        // |n| < |d| and n == ±d
        (0, 1),
        (0, -1),
        (0, d96),
        (1, 3),
        (-1, 3),
        (1, -3),
        (-1, -3),
        (d64, d64),
        (-d64, d64),
        (d64, -d64),
        (-d64, -d64),
        // Exact half-up ties for ± quotients across 32/64/96/128-bit divisors
        (1, 2),
        (-1, 2),
        (3, 2),
        (-3, 2),
        (1, -2),
        (-1, -2),
        (3, -2),
        (-3, -2),
        (d32 / 2, d32),
        (-(d32 / 2), d32),
        (3 * (d32 / 2), -d32),
        (-3 * (d32 / 2), -d32),
        (d64 / 2, d64),
        (-(d64 / 2), d64),
        (d64 / 2 - 1, d64),
        (-(d64 / 2) - 1, d64),
        (5 * d64 + d64 / 2, d64),
        (-(5 * d64 + d64 / 2), d64),
        (5 * d64 + d64 / 2, -d64),
        (-(5 * d64 + d64 / 2), -d64),
        (d96 / 2, d96),
        (-(d96 / 2), d96),
        (3 * d96 + d96 / 2, d96),
        (-(3 * d96 + d96 / 2), -d96),
        (d126 / 2, d126),
        (-(d126 / 2), d126),
        (d126 + d126 / 2, d126),
        (-(d126 + d126 / 2), d126),
        (d126 + d126 / 2, -d126),
        // High-word general 4-word quotients
        (
            0x1234_5678_9abc_def0_1122_3344_5566_7788i128,
            0x0000_0001_0000_0003_0000_0005i128,
        ),
        (
            -0x1234_5678_9abc_def0_1122_3344_5566_7788i128,
            0x0000_0001_0000_0003_0000_0005i128,
        ),
        (
            0x7fff_ffff_0000_0001_dead_beef_cafe_babei128,
            -0x0000_0000_ffff_ffff_0000_0007i128,
        ),
    ]
}

#[test]
fn q16_round_div_lifts_and_runs_bit_exact_on_both_engines() {
    let ir0 = whole_dbg0();
    let ir2 = whole_dbg2();
    let l0 = lift_fn(ir0, &q16_round_div_ir::round_div(ir0));
    let l2 = lift_fn(ir2, &q16_round_div_ir::round_div(ir2));
    assert_eq!(l0.inputs, vec![32; 8], "two i128 params -> 8 i32 words");
    assert_eq!(l0.outputs.len(), 6, "Result<i128, Q16Error> -> 6 words");
    assert!(l0.memory.is_none(), "pure scalar");
    assert!(l0.unrolled.is_empty(), "no loop");
    assert!(!crate::support::has_burn(&l0.module), "zero Burn");
    assert!(!crate::support::has_burn(&l2.module), "dbg2 zero Burn");

    for (tag, other) in [
        ("whole dbg2", ir2),
        ("standalone dbg0", standalone_dbg0()),
        ("standalone dbg2", standalone_dbg2()),
    ] {
        let o = lift_fn(other, &q16_round_div_ir::round_div(other));
        assert_eq!(
            o.stats.llvm_instructions, l0.stats.llvm_instructions,
            "{tag}: llvm_instructions"
        );
        assert_eq!(o.module.vars.len(), l0.module.vars.len(), "{tag}: vars");
        assert_eq!(o.module.procs.len(), l0.module.procs.len(), "{tag}: procs");
    }

    let c0 = l0.checked().expect("checked dbg0");
    let c2 = l2.checked().expect("checked dbg2");
    let p0 = recant_backend::compile(&c0).expect("dbg0 compiles to PISA-T");
    let p2 = recant_backend::compile(&c2).expect("dbg2 compiles to PISA-T");

    let mut kinds = [0usize; 3];
    for (idx, &(n, d)) in cases().iter().enumerate() {
        let inp = inputs_of(n, d);
        let got0 = run_words(&l0, &c0, Some(&p0), &inp);
        let decoded = decode(&got0);
        assert_eq!(decoded, q16::round_div(n, d), "q16::round_div({n}, {d})");
        if idx < 16 {
            let got2 = run_words(&l2, &c2, Some(&p2), &inp);
            assert_eq!(got0, got2, "dbg0 == dbg2 parity on ({n}, {d})");
        }
        kinds[match decoded {
            Ok(_) => 0,
            Err(Q16Error::Overflow) => 1,
            Err(Q16Error::DivisionByZero) => 2,
            Err(e) => panic!("unexpected Q16Error: {e:?}"),
        }] += 1;
    }
    assert!(
        kinds.iter().all(|&k| k > 0),
        "Ok, Err(Overflow), and Err(DivisionByZero) all exercised: {kinds:?}"
    );
}

#[test]
fn q16_round_div_near_misses_are_refused_and_mutants_disagree() {
    let ir = whole_dbg0();
    let misses = q16_round_div_near::near_misses(ir);
    assert!(
        misses.len() >= 25,
        "expected >= 25 near misses, got {}",
        misses.len()
    );
    for m in &misses {
        let e = match recant_lift::lift(&m.ir, &m.read) {
            Err(e) => e.to_string(),
            Ok(_) => panic!("lifter unexpectedly accepted near miss `{}`", m.what),
        };
        assert!(e.contains(&m.lifter), "{}: {e}", m.what);
    }

    let probes = [
        (5, 0),
        (5, 1),
        (i128::MIN, -1),
        (1, 2),
        (-1, 2),
        (-5, 3),
        (5, -3),
        (7, 4),
    ];
    let muts = q16_round_div_ir::mutants(ir);
    assert!(muts.len() >= 6, "expected >= 6 mutants, got {}", muts.len());
    for m in &muts {
        let l = lift_fn(&m.ir, &m.sym);
        let c = l.checked().expect("mutant checked");
        let differs = probes.iter().any(|&(n, d)| {
            run_words(&l, &c, None, &inputs_of(n, d)) != encode(q16::round_div(n, d))
        });
        assert!(differs, "mutant `{}` must disagree with native", m.what);
    }
}
