//! Extraction and reporting against the built-in architecture profiles.

use crate::pebble_fixtures::lowered;
use recant_mir::ir::{BinOp, Expr, Instr, ShiftOp};
use recant_mir::{park, print, wf};
use recant_opt::target_opt::{
    TARGET_OPT_SCHEMA_VERSION, TargetArch, TargetOptConfig, TargetOptError,
    compare_target_optimizations, optimize_for_target,
};
use recant_opt::{cost, pipeline};

const PROGRAM: &str = "x y z t
procedure step
  x += (y * 4) + (z ^ z);
  x ^= y;
  x ^= z
procedure main
  call step;
  park t;
  x ^= y;
  y ^= x;
  x ^= y;
  z += (x + x) ^ 0;
  x ^= (y ^ 3) ^ 3;
  wake t;
  y += z & z;
  y -= z;
  uncall step
";

#[test]
fn pisa_matches_backend_and_existing_pipeline() {
    let cfg = TargetOptConfig::default();
    for src in [
        PROGRAM,
        "x y z\nprocedure main\n x ^= y; x ^= z; x ^= y; z += 1; z -= 1\n",
    ] {
        let m = lowered(src);
        let (out, metrics) = optimize_for_target(&m, TargetArch::PisaT, &cfg).unwrap();
        let (expected, log) = pipeline::optimize_with_workers(&m, 1);
        assert_eq!(out, expected);
        let size = |m| cost::of(m).unwrap().pisa.unwrap() as u64;
        assert_eq!(metrics.baseline_cost, size(&m));
        assert_eq!(metrics.optimized_cost, size(&expected));
        let kept = log.updates.iter().filter(|u| u.accepted).count()
            + log.regions.iter().filter(|r| r.accepted).count()
            + log.folds;
        assert_eq!(metrics.rewrites_applied, kept);
    }
}

#[test]
fn egraph_extraction_distinguishes_addition_from_a_shift() {
    let m = lowered("x y\nprocedure main\n x += y + y\n");
    let optimize = |t| optimize_for_target(&m, t, &TargetOptConfig::default()).unwrap();
    let (host, native) = optimize(TargetArch::NativeHost);
    assert_eq!(host, m);
    assert_eq!(native.rewrites_applied, 0);
    assert!(matches!(
        host.main.blocks[0].body[0],
        Instr::Update {
            e: Expr::Bin(BinOp::Add, _, _),
            ..
        }
    ));
    for arch in [TargetArch::Adiabatic2Lal, TargetArch::OpticalMzi] {
        let (out, metrics) = optimize(arch);
        assert!(matches!(
            out.main.blocks[0].body[0],
            Instr::Update {
                e: Expr::Shift(ShiftOp::Left, _, 1),
                ..
            }
        ));
        assert_eq!(metrics.rewrites_applied, 1);
        assert!(metrics.cost_delta > 0);
    }
}

#[test]
fn optical_extraction_uses_the_passive_crossing_price() {
    let m = lowered("x y\nprocedure main\n x ^= y; y ^= x; x ^= y\n");
    let optimize = |t| optimize_for_target(&m, t, &TargetOptConfig::default()).unwrap();
    let (pisa, base) = optimize(TargetArch::PisaT);
    assert!(matches!(
        pisa.main.blocks[0].body.as_slice(),
        [Instr::Swap { .. }]
    ));
    assert!(base.cost_delta > 0);
    let (optical, mesh) = optimize(TargetArch::OpticalMzi);
    assert_eq!(optical, pisa);
    assert_ne!(mesh.baseline_cost, base.baseline_cost);
    let model = TargetArch::OpticalMzi.default_model();
    let swap = &optical.main.blocks[0].body[0];
    assert_eq!(
        mesh.optimized_cost,
        model.instr_cost(swap) + model.block_end_cost()
    );
    assert!(mesh.cost_delta > 0);
}

#[test]
fn burn_and_switch_prices_come_from_the_target_model() {
    let m = lowered("x y\nprocedure main\n park x; burn y; wake x; parkz y; wakez y\n");
    for t in [
        TargetArch::Adiabatic2Lal,
        TargetArch::OpticalMzi,
        TargetArch::NativeHost,
    ] {
        let model = t.default_model();
        let w = model.park_weights();
        let switches = if t == TargetArch::NativeHost {
            0
        } else {
            w.park_cost + w.wake_cost + w.parkz_cost + w.wakez_cost
        };
        let (_, row) = optimize_for_target(&m, t, &TargetOptConfig::default()).unwrap();
        assert_eq!(
            row.baseline_cost,
            model.burn_word_cost() + model.block_end_cost() + switches
        );
        assert_eq!(row.cost_delta, 0);
    }
}

#[test]
fn parallel_targets_have_identical_mir_prices_and_rendering() {
    let m = lowered(PROGRAM);
    let serial = TargetOptConfig::default();
    let parallel = TargetOptConfig {
        workers: 6,
        ..serial.clone()
    };
    let a = compare_target_optimizations(&m, &serial).unwrap();
    let b = compare_target_optimizations(&m, &parallel).unwrap();
    assert_eq!(a, b);
    assert_eq!(a.to_json(), b.to_json());
    assert_eq!(a.to_markdown(), b.to_markdown());
    assert_eq!(a.entries.len(), TargetArch::ALL.len());
    assert_eq!(
        a.best_target,
        a.entries
            .iter()
            .min_by_key(|e| e.optimized_cost)
            .unwrap()
            .target
    );
    let md = a.to_markdown();
    for (i, t) in TargetArch::ALL.into_iter().enumerate() {
        let row = &a.entries[i];
        assert_eq!(row.target, t);
        assert_eq!(row.cost_delta, row.baseline_cost - row.optimized_cost);
        assert_eq!(
            row.reduction_pct,
            100.0 * row.cost_delta as f64 / row.baseline_cost as f64
        );
        assert!(row.rewrites_applied > 0);
        let (x, r) = optimize_for_target(&m, t, &serial).unwrap();
        let (y, s) = optimize_for_target(&m, t, &parallel).unwrap();
        assert_eq!(x, y);
        assert_eq!(print::print(&x), print::print(&y));
        assert_eq!((&r, &s), (row, row));
        park::check(&wf::check(&x).unwrap()).unwrap();
        assert!(
            md.lines()
                .nth(i + 2)
                .unwrap()
                .starts_with(&format!("| {t} |"))
        );
    }
}

#[test]
fn json_escapes_controls_and_guards_nonfinite_percentages() {
    let m = lowered("x\nprocedure main\n skip\n");
    let mut report = compare_target_optimizations(&m, &TargetOptConfig::default()).unwrap();
    assert_eq!(TARGET_OPT_SCHEMA_VERSION, "1.0.0");
    assert_eq!(report.entries[3].baseline_cost, 0);
    assert!(report.entries.iter().all(|e| e.reduction_pct == 0.0));
    report.kernel = "λ\"\\\n\r\t\u{0000}\u{000b}\u{001f}".into();
    for (row, value) in report
        .entries
        .iter_mut()
        .zip([f64::NAN, f64::INFINITY, f64::NEG_INFINITY])
    {
        row.reduction_pct = value;
    }
    let json = report.to_json();
    assert!(
        json.starts_with(r#"{"schema_version":"1.0.0","kernel":"λ\"\\\n\r\t\u0000\u000b\u001f","#)
    );
    assert!(!json.chars().any(|c| c < ' '));
    assert_eq!(json.matches("\"reduction_pct\":null").count(), 3);
    assert_eq!(report.to_markdown().matches("n/a").count(), 3);
}

#[test]
fn invalid_inputs_and_exhausted_runs_cannot_produce_a_report() {
    let mut m = lowered("x y\nprocedure main\n x += 1; y += 1\n");
    let mut cfg = TargetOptConfig {
        samples: vec![vec![0]],
        ..TargetOptConfig::default()
    };
    assert_eq!(
        compare_target_optimizations(&m, &cfg),
        Err(TargetOptError::InvalidSample(0))
    );
    cfg.samples = vec![vec![4, 5, 6]];
    cfg.step_limit = 1;
    assert!(matches!(
        compare_target_optimizations(&m, &cfg),
        Err(TargetOptError::StepLimit(..))
    ));
    m.vars.pop();
    assert_eq!(
        compare_target_optimizations(&m, &cfg),
        Err(TargetOptError::InvalidInput)
    );
}
