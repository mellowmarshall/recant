//! Production `recant_workloads::qmatrix::Fmt::fit` and
//! `recant_workloads::ekf_q16::RangeBearingQ16::innovation` (#1329) on RV32IM
//! LLVM IR from the whole `recant-workloads` library (`opt-level=1`,
//! `debuginfo=0` and `2`): lifts cleanly and runs bit-exact against native
//! Rust, forward and backward, on R-MIR and on compiled PISA-T, with zero
//! ancilla leaks and zero `Burn`. Every near miss is refused by name, and every
//! semantic IR mutant lifts and disagrees with the native function.

use crate::key_gen_ir;
use crate::qmatrix_fit_ir;
use recant_backend::Compiled;
use recant_backend::exec::Outcome;
use recant_emu::machine::Dir as EmuDir;
use recant_lift::Lifted;
use recant_lift::wrap::FUEL;
use recant_mir::interp::run;
use recant_mir::ir::Dir;
use recant_mir::wf::Checked;
use recant_workloads::ekf_q16::RangeBearingQ16;
use recant_workloads::q16::Q16Error;
use recant_workloads::qmatrix::{Fmt, QMat};

fn ir() -> &'static str {
    key_gen_ir::ir(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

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

fn run_innov(
    l: &Lifted,
    c: &Checked,
    pisa: Option<&Compiled>,
    z: [i32; 2],
    zhat: [i32; 2],
) -> Vec<u32> {
    let w = l.memory.as_ref().expect("innovation memory wrapper");
    let mut start = w.store(l, &[]);
    let vars = start.len();
    let mut mem = vec![0u32; w.msize() as usize];
    assert_eq!(w.memory.arrays.len(), 3, "self, z, zhat arrays");
    assert_eq!(
        (
            w.memory.arrays[0].bytes,
            w.memory.arrays[1].bytes,
            w.memory.arrays[2].bytes,
        ),
        (80, 8, 8),
        "self (80 B), z (8 B), zhat (8 B)"
    );
    for (arr, pair) in [(&w.memory.arrays[1], z), (&w.memory.arrays[2], zhat)] {
        let step = 4 / (arr.width / 8);
        mem[arr.base as usize] = pair[0] as u32;
        mem[(arr.base + step) as usize] = pair[1] as u32;
    }
    start.extend_from_slice(&mem);
    let outs: Vec<usize> = l
        .outputs
        .iter()
        .map(|&o| w.var(l, o).expect("out"))
        .collect();
    let loaded: Vec<(usize, u32)> = w
        .inputs
        .iter()
        .copied()
        .zip(
            w.memory
                .words
                .iter()
                .map(|x| mem[(w.memory.arrays[x.array].base + x.index) as usize]),
        )
        .collect();
    let end = run(c, Dir::Forward, FUEL, 64, &start).expect("R-MIR forward");
    assert_eq!(
        run(c, Dir::Backward, FUEL, 64, &end),
        Ok(start.clone()),
        "R-MIR backward"
    );
    assert_eq!(&end[vars..], &mem[..], "read-only memory unchanged");
    for (k, &v) in end[..vars].iter().enumerate() {
        match (loaded.iter().find(|(i, _)| *i == k), outs.contains(&k)) {
            (Some(&(_, want)), _) => assert_eq!(v, want, "loaded input {k}"),
            (None, false) => assert_eq!(v, 0, "ancilla {k} cleared"),
            _ => {}
        }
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
    outs.iter().map(|&k| end[k]).collect()
}

fn words_i128(v: i128) -> [u32; 4] {
    let u = v as u128;
    [
        u as u32,
        (u >> 32) as u32,
        (u >> 64) as u32,
        (u >> 96) as u32,
    ]
}

fn decode_fit(ws: &[u32]) -> Result<i64, Q16Error> {
    match ws {
        [0, 0, lo, hi] => Ok((u64::from(*lo) | (u64::from(*hi) << 32)) as i64),
        [1, e, 0, 0] => Err(match e {
            0 => Q16Error::Overflow,
            1 => Q16Error::DivisionByZero,
            2 => Q16Error::NotPositiveDefinite,
            e => panic!("discriminant {e}"),
        }),
        other => panic!("not a Result<i64, Q16Error>: {other:?}"),
    }
}

fn decode_innov(ws: &[u32]) -> Result<[i32; 2], Q16Error> {
    match ws {
        [0, 0, r, b] => Ok([*r as i32, *b as i32]),
        [1, e, 0, 0] => Err(match e {
            0 => Q16Error::Overflow,
            1 => Q16Error::DivisionByZero,
            2 => Q16Error::NotPositiveDefinite,
            e => panic!("discriminant {e}"),
        }),
        other => panic!("not a Result<[i32; 2], Q16Error>: {other:?}"),
    }
}

fn fit_values() -> Vec<i128> {
    let mut vs = vec![
        0,
        1,
        -1,
        i128::from(i32::MIN) - 1,
        i128::from(i32::MIN),
        i128::from(i32::MIN) + 1,
        i128::from(i32::MAX) - 1,
        i128::from(i32::MAX),
        i128::from(i32::MAX) + 1,
        i128::from(i64::MIN) - 1,
        i128::from(i64::MIN),
        i128::from(i64::MIN) + 1,
        i128::from(i64::MAX) - 1,
        i128::from(i64::MAX),
        i128::from(i64::MAX) + 1,
        i128::from(u32::MAX),
        i128::from(u64::MAX),
        -(1i128 << 64),
        (1i128 << 64) - 1,
        1i128 << 64,
        (1i128 << 96) | 0xdead_beef,
        -(1i128 << 96),
        i128::MIN,
        i128::MIN + 1,
        i128::MAX - 1,
        i128::MAX,
    ];
    let mut s = 0x517c_c1b7_2722_0a95u64;
    let mut next = || {
        s = s.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        s
    };
    for _ in 0..32 {
        let lo = u128::from(next());
        let hi = u128::from(next());
        vs.push((lo | (hi << 64)) as i128);
        vs.push(i128::from(next() as i64));
        vs.push(i128::from(next() as i32));
    }
    vs
}

fn innov_cases() -> Vec<([i32; 2], [i32; 2])> {
    let pi = 205_887i32;
    let two_pi = 411_774i32;
    vec![
        ([0, 0], [0, 0]),
        ([65_536, 10_000], [32_768, 5_000]),
        ([100, pi], [0, -pi]),
        ([100, -pi], [0, pi]),
        ([100, two_pi], [0, 0]),
        ([100, -two_pi], [0, 0]),
        ([100, 10 * two_pi + 1234], [50, -5 * two_pi - 77]),
        ([i32::MAX, 0], [0, 0]),
        ([i32::MIN, 0], [0, 0]),
        ([i32::MAX, 10], [-1, 5]),
        ([i32::MIN, 10], [1, 5]),
        ([100, i32::MAX], [50, -1]),
        ([100, i32::MIN], [50, 1]),
        ([i32::MAX, i32::MIN], [-1, 1]),
        ([123_456, 205_887], [123_456, 0]),
        ([123_456, -205_887], [123_456, 0]),
        ([123_456, 205_888], [123_456, 0]),
        ([123_456, -205_888], [123_456, 0]),
    ]
}

fn dummy_model() -> RangeBearingQ16 {
    let z = QMat::zeros(1, 1, Fmt::Q32);
    RangeBearingQ16 {
        f: z.clone(),
        q: z.clone(),
        r: z,
        beacon: [0, 0],
    }
}

#[test]
fn qmatrix_fit_and_innovation_run_bit_exact_on_both_engines() {
    let ir = ir();
    let dbg2 = qmatrix_fit_ir::whole_dbg2(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"));

    // 1. qmatrix::Fmt::fit
    let l_fit = lift_fn(ir, &qmatrix_fit_ir::fit(ir));
    assert_eq!(l_fit.inputs, [1, 32, 32, 32, 32], "Fmt::fit inputs");
    assert_eq!(l_fit.out_widths, [8, 8, 32, 32], "Fmt::fit outputs");
    assert!(l_fit.memory.is_none(), "Fmt::fit pure scalar");
    assert!(l_fit.unrolled.is_empty(), "Fmt::fit no loop");
    assert!(
        !format!("{:?}", l_fit.module).contains("Burn"),
        "Fmt::fit zero Burn"
    );
    let o_fit = lift_fn(dbg2, &qmatrix_fit_ir::fit(dbg2));
    assert_eq!(o_fit.stats.llvm_instructions, l_fit.stats.llvm_instructions);
    assert_eq!(o_fit.module.vars.len(), l_fit.module.vars.len());
    let c_fit = l_fit.checked().expect("Fmt::fit checked");
    let p_fit = recant_backend::compile(&c_fit).expect("Fmt::fit compiles");
    let mut fit_outcomes = [0usize; 2];
    for fmt in [Fmt::Q16, Fmt::Q32] {
        let tag = u32::from(matches!(fmt, Fmt::Q32));
        for v in fit_values() {
            let ws = words_i128(v);
            let got = decode_fit(&run_words(
                &l_fit,
                &c_fit,
                Some(&p_fit),
                &[tag, ws[0], ws[1], ws[2], ws[3]],
            ));
            let want = fmt.fit(v);
            assert_eq!(got, want, "Fmt::fit({fmt:?}, {v})");
            fit_outcomes[usize::from(want.is_err())] += 1;
        }
    }
    assert!(fit_outcomes[0] > 0 && fit_outcomes[1] > 0);

    // 2. ekf_q16::RangeBearingQ16::innovation
    let l_innov = lift_fn(ir, &qmatrix_fit_ir::innovation(ir));
    assert_eq!(
        l_innov.inputs,
        [32, 32, 32, 32],
        "RangeBearingQ16::innovation inputs"
    );
    assert_eq!(
        l_innov.out_widths,
        [8, 8, 32, 32],
        "RangeBearingQ16::innovation outputs"
    );
    let w_innov = l_innov.memory.as_ref().expect("innovation memory wrapper");
    assert_eq!(w_innov.memory.arrays.len(), 3, "self, z, and zhat arrays");
    assert!(
        !format!("{:?}", l_innov.module).contains("Burn"),
        "innovation zero Burn"
    );
    let o_innov = lift_fn(dbg2, &qmatrix_fit_ir::innovation(dbg2));
    assert_eq!(
        o_innov.stats.llvm_instructions,
        l_innov.stats.llvm_instructions
    );
    let c_innov = recant_mir::wf::check(&w_innov.module).expect("innovation wrapper checked");
    let p_innov =
        recant_backend::compile_mem(&c_innov, w_innov.msize()).expect("innovation compiles");
    let m = dummy_model();
    let mut innov_outcomes = [0usize; 2];
    for (z, zhat) in innov_cases() {
        let got = decode_innov(&run_innov(&l_innov, &c_innov, Some(&p_innov), z, zhat));
        let want = m.innovation(&z, &zhat);
        assert_eq!(got, want, "innovation({z:?}, {zhat:?})");
        innov_outcomes[usize::from(want.is_err())] += 1;
    }
    assert!(innov_outcomes[0] > 0 && innov_outcomes[1] > 0);
}

#[test]
fn qmatrix_fit_refuses_near_misses_and_mutants_disagree() {
    let ir = ir();
    for nm in qmatrix_fit_ir::near_misses(ir) {
        let err = recant_lift::lift(&nm.ir, &nm.read)
            .expect_err(nm.what)
            .to_string();
        assert!(err.contains(&nm.names), "{}: {err}", nm.what);
        if let Some((want_lift, _)) = nm.two64 {
            let e2 = recant_lift::two64::read(&nm.ir, &nm.read)
                .expect_err(nm.what)
                .to_string();
            assert!(e2.contains(want_lift), "two64, {}: {e2}", nm.what);
        }
    }

    let m = dummy_model();
    for mut_case in qmatrix_fit_ir::mutants(ir) {
        let l = lift_fn(&mut_case.ir, &mut_case.sym);
        let disagrees = match mut_case.target {
            "qmatrix::Fmt::fit" => {
                let c = l.checked().expect("mutant checked");
                [Fmt::Q16, Fmt::Q32].into_iter().any(|fmt| {
                    let tag = u32::from(matches!(fmt, Fmt::Q32));
                    fit_values().into_iter().any(|v| {
                        let ws = words_i128(v);
                        decode_fit(&run_words(&l, &c, None, &[tag, ws[0], ws[1], ws[2], ws[3]]))
                            != fmt.fit(v)
                    })
                })
            }
            "ekf_q16::RangeBearingQ16::innovation" => {
                let w = l.memory.as_ref().expect("mutant wrapper");
                let c = recant_mir::wf::check(&w.module).expect("mutant checked");
                innov_cases().into_iter().any(|(z, zhat)| {
                    decode_innov(&run_innov(&l, &c, None, z, zhat)) != m.innovation(&z, &zhat)
                })
            }
            other => panic!("unexpected target {other}"),
        };
        assert!(disagrees, "mutant `{}` must disagree", mut_case.what);
    }
}
