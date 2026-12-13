//! App 2, `auv_drone_kalman_pid` (`recant_cli::apps_auv`, #46): one control
//! tick of the real lifted `pid::PidQ15::step` on the Recant-Core model,
//! from `recant-workloads`' own RV32IM IR, against the native step and
//! Baseline A's measured `ekf_q16` and `pid` rows; the lifter's live
//! refusal of both EKF entries; the #18 bank tank on the core's own traces.

use crate::tiers::root;
use recant_cli::apps_auv::{self, EKF_STEPS, MODES, NOT_PRICED, TICK_HZ};
use recant_cli::apps_auv_tank;
use recant_cli::scorecard::emit_workloads_ir;
use recant_core_model::energy::{Baseline, Hold, Prices, Tables};
use recant_core_model::timing::Timing;
use recant_workloads::pid::{GainsQ16, PidQ15};
use std::path::PathBuf;

/// Baseline A's per-tick figures are its measured rows over their own run
/// lengths: `pid` over its 32 closed-loop samples, `ekf_q16` over its
/// steps; the EKF is most of the tick.
#[test]
fn auv_baseline_a_tick_is_ekf_over_its_steps_and_pid_over_its_samples() {
    let t = Tables::committed().expect("the committed tables");
    let (pid, ekf) = apps_auv::baseline(&t).expect("Baseline A per tick");
    let row = |n| Baseline::of(&t, n).expect("a Baseline A row").energy;
    assert_eq!(pid, row("pid") / 32.0);
    assert_eq!(ekf, row("ekf_q16") / EKF_STEPS as f64);
    assert!(ekf > 100.0 * pid, "{ekf} {pid}");
}

#[test]
#[ignore = "tier2"]
fn tier2_auv_tick_runs_lifted_pid_on_the_core_against_native_and_baseline_a() {
    let _budget = recant_meter_budgets::budget!();
    let tmp = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("apps-auv");
    let ir_path = tmp.join("recant_workloads.ll");
    emit_workloads_ir(&root(), &ir_path, &tmp.join("target")).expect("RV32IM IR");
    let ir = std::fs::read_to_string(&ir_path).expect("the IR");
    let t = Tables::committed().expect("the committed tables");
    let prices = Prices::all(&t).expect("prices at every pick");
    let timing = Timing::at(prices[0].hz).expect("the core's shape");
    let tick = apps_auv::run(&ir, timing).expect("App 2's tick");

    // the lifter refuses both EKF entries, by its own reason
    let entries: Vec<&str> = tick.ekf.iter().map(|e| e.entry).collect();
    assert_eq!(
        entries,
        [
            "recant_workloads::ekf_q16::EkfQ16::predict",
            "recant_workloads::ekf_q16::EkfQ16::update"
        ]
    );
    for e in &tick.ekf {
        assert!(
            e.reason.contains("captures(address, read_provenance)"),
            "{e:?}"
        );
    }

    // every call is the native `PidQ15::step` on the same inputs, chained
    let ([kp, ki, kd], (lo, hi)) = tick.config;
    let mut native = PidQ15::new(GainsQ16 { kp, ki, kd }, lo, hi);
    assert_eq!(tick.steps.len(), 32);
    assert_eq!(tick.steps[0].input.1, 0);
    for s in &tick.steps {
        assert_eq!(s.u, native.step(s.input.0, s.input.1), "{:?}", s.input);
        assert!(s.core.lockstep >= 2 * s.core.events.retired && s.core.events.retired > 0);
        assert!(!s.core.trace.rows.is_empty());
    }
    assert_eq!(tick.integ, native.integrator());

    // every pick, both hold modes, every η; ratios against `pid` only
    let rows = apps_auv::rows(&tick, &t, &prices).expect("the rows");
    let etas: usize = prices.iter().map(|p| p.etas().len()).sum();
    assert_eq!(rows.len(), MODES.len() * etas);
    for r in &rows {
        assert_eq!(r.label, crate::support::want_label(&r.set));
        let (rc, rr) = r.ratios();
        assert!(rc.0 > 0.0 && rc.0 <= rc.1 && rr.0 >= rc.0, "{r:?}");
        assert!(r.ekf_a > r.pid_a, "{r:?}");
    }
    for p in &prices {
        for &eta in p.etas() {
            let all = tick.ledger(p, eta, Hold::All).0;
            let stopped = tick.ledger(p, eta, Hold::Stopped).0;
            assert!(stopped.1 < all.1, "{}: {stopped:?} {all:?}", p.name);
        }
    }

    let tank = apps_auv_tank::tank(&tick, &prices).expect("the tank");
    assert_eq!(tank.len(), prices.len());
    for (k, p) in tank.iter().zip(&prices) {
        assert_eq!(k.period_cycles, (p.hz / TICK_HZ).round() as u64);
        assert!(k.stored_j > 0.0 && k.loss_per_cycle_j > 0.0 && k.tau_cycles > 0.0);
        assert!(k.peak_f >= k.mean_f && k.mean_f > 0.0);
        assert!(k.continuous_j > 0.0 && k.burst_j > k.enable_j);
    }

    let md = apps_auv::markdown(&tick, &rows, &tank);
    println!("{md}");
    for want in [
        "## App 2: auv_drone_kalman_pid (#46)",
        NOT_PRICED,
        "refused: ",
        "not priced [I]",
        "CALIBRATED (stage2-10MHz",
        "UNCALIBRATED (stage2-1MHz",
        "Continuous vs burst, one control tick at 100 Hz [I]",
        "LOWER BOUND",
        "UPPER BOUND",
    ] {
        assert!(md.contains(want), "{want}:\n{md}");
    }
    assert_eq!(md, apps_auv::markdown(&tick, &rows, &tank), "deterministic");

    crate::apps_battery::check_with_auv(&tick);
}
