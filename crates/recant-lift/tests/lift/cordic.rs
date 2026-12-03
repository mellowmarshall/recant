//! Production Q16.16 `recant_workloads::cordic::vector` and `cordic::atan2`
//! (#1184) on RV32IM LLVM IR from the whole `recant-workloads` library
//! (`key_gen_ir::ir`, `opt-level=1`, `debuginfo=0`) and standalone `cordic.rs`
//! (`debuginfo=2`). Runs forward and backward on BOTH R-MIR and compiled PISA-T
//! bit-exact against native `cordic::vector` and `cordic::atan2` across origin,
//! axes, branch cut, all four quadrants, small/large Q16.16 vectors, and
//! `i32::MIN` / `i32::MAX` boundaries, checks clean ancilla recovery and zero
//! `Burn`, verifies sound near-miss refusals by name, and confirms semantic IR
//! mutants are caught.

use crate::cordic_ir;
use crate::key_gen_ir;
use recant_backend::Compiled;
use recant_backend::exec::Outcome;
use recant_emu::machine::Dir as EmuDir;
use recant_lift::Lifted;
use recant_mir::interp::run;
use recant_mir::ir::Dir;
use recant_mir::wf::Checked;
use recant_workloads::cordic::{self, Polar};
use recant_workloads::q16::ONE;

fn ir() -> &'static str {
    key_gen_ir::ir(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn dbg2_ir() -> &'static str {
    cordic_ir::standalone_dbg2(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn lift_vector(ir: &str) -> Lifted {
    recant_lift::lift(ir, &cordic_ir::vector(ir)).unwrap_or_else(|e| panic!("cordic::vector: {e}"))
}

fn lift_atan2(ir: &str) -> Lifted {
    recant_lift::lift(ir, &cordic_ir::atan2(ir)).unwrap_or_else(|e| panic!("cordic::atan2: {e}"))
}

/// Comprehensive Q16.16 vector suite covering origin, axes, branch cut, all
/// four quadrants, small/large vectors, and `i32::MIN`/`i32::MAX` boundaries.
const VECTORS: [(i32, i32); 29] = [
    // Origin
    (0, 0),
    // Positive / negative axes (including branch cut (-ONE, 0))
    (ONE, 0),
    (-ONE, 0),
    (0, ONE),
    (0, -ONE),
    // Four quadrants
    (ONE, ONE),
    (-ONE, ONE),
    (-ONE, -ONE),
    (ONE, -ONE),
    (3 * ONE, 4 * ONE),
    (-5 * ONE, 12 * ONE),
    (-7 * ONE, -24 * ONE),
    (8 * ONE, -15 * ONE),
    // Smallest non-zero vectors
    (1, 0),
    (0, 1),
    (-1, 0),
    (0, -1),
    (1, 1),
    (-1, 1),
    (-1, -1),
    (1, -1),
    // Large Q16.16 vectors
    (1_000_000_000, 1_000_000_000),
    (-1_000_000_000, 500_000_000),
    // i32::MIN / i32::MAX boundary vectors
    (i32::MIN, 0),
    (0, i32::MIN),
    (i32::MAX, 0),
    (0, i32::MAX),
    (i32::MAX, i32::MAX),
    (i32::MIN, i32::MIN),
];

const EXTRA_BOUNDARIES: [(i32, i32); 2] = [(i32::MIN, i32::MAX), (i32::MAX, i32::MIN)];

fn run_scalar(
    l: &Lifted,
    checked: &Checked,
    compiled: Option<&Compiled>,
    inputs: &[u32],
) -> Vec<u32> {
    assert!(l.memory.is_none(), "pure scalar lifted program");
    let start = l.store(inputs);
    let fuel = l.fuel();
    let end = run(checked, Dir::Forward, fuel, 64, &start).expect("R-MIR forward");
    assert_eq!(
        run(checked, Dir::Backward, fuel, 64, &end),
        Ok(start.clone()),
        "R-MIR backward restores exact start state"
    );
    for (idx, &val) in inputs.iter().enumerate() {
        assert_eq!(end[idx], val, "input {idx} stays unchanged");
    }
    for (idx, &v) in end.iter().enumerate() {
        let is_io = idx < l.inputs.len() || l.outputs.contains(&idx);
        if !is_io {
            assert_eq!(v, 0, "clean ancilla recovery at var {idx}");
        }
    }
    if let Some(pisa) = compiled {
        for (from, to, dir) in [
            (&start[..], &end[..], EmuDir::Forward),
            (&end[..], &start[..], EmuDir::Backward),
        ] {
            match pisa.run(pisa.load(from, dir), 20_000_000) {
                Outcome::Done(got) => assert_eq!(got, to, "PISA-T {dir:?}"),
                other => panic!("PISA-T {dir:?}: {other:?}"),
            }
        }
    }
    l.outputs.iter().map(|&slot| end[slot]).collect()
}

fn decode_polar(words: &[u32]) -> Polar {
    assert_eq!(words.len(), 3, "Polar returns [mag.lo, mag.hi, angle]");
    let mag = (u64::from(words[0]) | (u64::from(words[1]) << 32)) as i64;
    Polar {
        magnitude: mag,
        angle: words[2] as i32,
    }
}

#[test]
fn cordic_vector_and_atan2_lift_and_run_bit_exact_on_both_engines() {
    let ir = ir();
    let ir_dbg = dbg2_ir();

    let lv = lift_vector(ir);
    let lv_dbg = lift_vector(ir_dbg);
    assert_eq!(lv.inputs.len(), 2, "vector(x, y)");
    assert_eq!(
        lv.outputs.len(),
        3,
        "Polar {{ magnitude: i64, angle: i32 }}"
    );
    assert!(lv.memory.is_none());
    assert_eq!(lv_dbg.stats.llvm_instructions, lv.stats.llvm_instructions);
    assert!(!format!("{:?}", lv.module).contains("Burn"), "zero Burn");

    let la = lift_atan2(ir);
    let la_dbg = lift_atan2(ir_dbg);
    assert_eq!(la.inputs.len(), 2, "atan2(y, x)");
    assert_eq!(la.outputs.len(), 1, "i32 angle");
    assert!(la.memory.is_none());
    assert_eq!(la_dbg.stats.llvm_instructions, la.stats.llvm_instructions);
    assert!(!format!("{:?}", la.module).contains("Burn"), "zero Burn");

    let cv = lv.checked().expect("vector checked");
    let pv = recant_backend::compile(&cv).expect("vector compiles to PISA-T");
    let ca = la.checked().expect("atan2 checked");
    let pa = recant_backend::compile(&ca).expect("atan2 compiles to PISA-T");

    for &(x, y) in VECTORS.iter().chain(&EXTRA_BOUNDARIES) {
        let got_v = decode_polar(&run_scalar(&lv, &cv, Some(&pv), &[x as u32, y as u32]));
        let want_v = cordic::vector(x, y);
        assert_eq!(got_v, want_v, "cordic::vector({x}, {y})");

        let got_a = run_scalar(&la, &ca, Some(&pa), &[y as u32, x as u32])[0] as i32;
        let want_a = cordic::atan2(y, x);
        assert_eq!(got_a, want_a, "cordic::atan2({y}, {x})");
        assert_eq!(got_a, want_v.angle, "atan2 matches vector.angle");
    }
}

#[test]
fn cordic_near_misses_and_mutants() {
    let ir = ir();
    for m in cordic_ir::near_misses(ir) {
        let e = recant_lift::lift(&m.ir, &m.read)
            .expect_err(m.what)
            .to_string();
        assert!(e.contains(&m.names), "{}: {e}", m.what);
    }
    // Probe vectors exercising every mutant: (-5*ONE, 12*ONE) hits x<0, y>=0
    // (HALF_PI), ATAN_TABLE, INV_GAIN, magnitude round_shift, and wrap_angle
    // (combined with (-ONE, 0) for branch-cut wrap).
    let probes = [(-5 * ONE, 12 * ONE), (-ONE, 0), (3 * ONE, 4 * ONE)];
    for (what, bad_ir, affects_atan2) in cordic_ir::mutants(ir) {
        let lv = lift_vector(&bad_ir);
        let cv = lv.checked().expect("mutant vector checked");
        let differs_v = probes.iter().any(|&(x, y)| {
            decode_polar(&run_scalar(&lv, &cv, None, &[x as u32, y as u32])) != cordic::vector(x, y)
        });
        assert!(differs_v, "mutant `{what}` disagrees with native vector");
        if affects_atan2 {
            let la = lift_atan2(&bad_ir);
            let ca = la.checked().expect("mutant atan2 checked");
            let differs_a = probes.iter().any(|&(x, y)| {
                run_scalar(&la, &ca, None, &[y as u32, x as u32])[0] as i32 != cordic::atan2(y, x)
            });
            assert!(differs_a, "mutant `{what}` disagrees with native atan2");
        }
    }
}
