//! Live `ngspice 45.2` post-layout schedule-comparison signoff tests (#2506).
//!
//! Needs the ASAP7 SPICE tools fetched by `scripts/spice/setup.sh`
//! (`RECANT_TOOLS` or `config/tools-dir`). Run with:
//! `cargo test -p recant-spice --features opt-in --test spice schedule_signoff_live -- --ignored --nocapture`.

use recant_spice::ngspice;
use recant_spice::schedule_signoff::{
    ANALYTICAL_PROVENANCE, SPICE_PROVENANCE, ScheduleKind, canonical_benchmarks, locate_ngspice,
    run_suite_spice, suite_to_json, suite_to_markdown,
};

#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh)"]
fn live_ngspice_confirms_phase_balanced_beats_unbalanced_across_all_four_benchmarks() {
    let tools = locate_ngspice().expect("live ngspice 45.2 available");
    let benchmarks = canonical_benchmarks();
    let report = run_suite_spice(&benchmarks, &tools).expect("live spice signoff suite");

    assert!(report.spice_executed);
    assert_eq!(report.benchmarks.len(), 4);

    for b in &report.benchmarks {
        assert!(
            b.ranking.analytical_beats_unbalanced,
            "{}: analytical model did not rank PhaseBalanced over Unbalanced",
            b.benchmark_id
        );
        assert_eq!(
            b.ranking.spice_beats_unbalanced,
            Some(true),
            "{}: live ngspice did not rank PhaseBalanced over Unbalanced",
            b.benchmark_id
        );
        assert_eq!(
            b.ranking.ranking_agrees,
            Some(true),
            "{}: analytical and live ngspice rankings disagreed",
            b.benchmark_id
        );

        let unb = b
            .candidates
            .iter()
            .find(|c| c.kind == ScheduleKind::Unbalanced)
            .and_then(|c| c.spice.as_ref())
            .expect("unbalanced spice");
        let bal = b
            .candidates
            .iter()
            .find(|c| c.kind == ScheduleKind::PhaseBalanced)
            .and_then(|c| c.spice.as_ref())
            .expect("balanced spice");
        let wst = b
            .candidates
            .iter()
            .find(|c| c.kind == ScheduleKind::WorstSkew)
            .and_then(|c| c.spice.as_ref())
            .expect("worst skew spice");

        for (label, m) in [("unb", unb), ("bal", bal), ("wst", wst)] {
            assert_eq!(m.provenance, SPICE_PROVENANCE);
            assert!(
                m.stored_energy_drift_ratio < 0.01,
                "{} {label}: steady-state drift {} >= 1%",
                b.benchmark_id,
                m.stored_energy_drift_ratio
            );
            assert!(
                m.min_rail_swing_v >= 0.55 && m.max_rail_swing_v <= 0.90,
                "{} {label}: swing [{}, {}] out of locked bounds",
                b.benchmark_id,
                m.min_rail_swing_v,
                m.max_rail_swing_v
            );
            assert_eq!(m.cycle_supply_energy_fj.len(), 4);
            assert!(m.cycle_supply_energy_fj.iter().all(|&e| e > 0.0));
        }

        assert!(
            bal.eta_recovery > unb.eta_recovery && unb.eta_recovery > wst.eta_recovery,
            "{}: eta ordering failed: bal={} unb={} wst={}",
            b.benchmark_id,
            bal.eta_recovery,
            unb.eta_recovery,
            wst.eta_recovery
        );
        assert!(
            bal.i_ripple_papr < unb.i_ripple_papr,
            "{}: PAPR did not drop: bal={} unb={}",
            b.benchmark_id,
            bal.i_ripple_papr,
            unb.i_ripple_papr
        );
        assert!(
            bal.skew_ps < unb.skew_ps && unb.skew_ps < wst.skew_ps,
            "{}: skew ordering failed: bal={} unb={} wst={}",
            b.benchmark_id,
            bal.skew_ps,
            unb.skew_ps,
            wst.skew_ps
        );
        assert!(
            bal.e_diss_fj < unb.e_diss_fj && unb.e_diss_fj < wst.e_diss_fj,
            "{}: dissipation ordering failed: bal={} unb={} wst={}",
            b.benchmark_id,
            bal.e_diss_fj,
            unb.e_diss_fj,
            wst.e_diss_fj
        );

        if b.benchmark_id == "multi_island_hybrid_bond" {
            let bal_hb = bal.hybrid_bridge_loss_fj.expect("bal hybrid bridge loss");
            let unb_hb = unb.hybrid_bridge_loss_fj.expect("unb hybrid bridge loss");
            assert!(
                bal_hb > 0.0 && bal_hb < unb_hb,
                "hybrid bridge loss did not drop: bal={bal_hb} unb={unb_hb}"
            );
        }

        println!(
            "{}: bal(eta={:.4}, PAPR={:.2}, skew={:.2}ps, Ediss={:.2}fJ) vs unb(eta={:.4}, PAPR={:.2}, skew={:.2}ps, Ediss={:.2}fJ)",
            b.benchmark_id,
            bal.eta_recovery,
            bal.i_ripple_papr,
            bal.skew_ps,
            bal.e_diss_fj,
            unb.eta_recovery,
            unb.i_ripple_papr,
            unb.skew_ps,
            unb.e_diss_fj,
        );
    }

    let report2 = run_suite_spice(&benchmarks, &tools).expect("second independent spice run");
    let json1 = suite_to_json(&report);
    let json2 = suite_to_json(&report2);
    let md1 = suite_to_markdown(&report);
    let md2 = suite_to_markdown(&report2);
    assert_eq!(json1, json2, "live JSON report must be byte-identical");
    assert_eq!(md1, md2, "live Markdown report must be byte-identical");
    assert!(json1.contains(ANALYTICAL_PROVENANCE));
    assert!(json1.contains(SPICE_PROVENANCE));
    assert!(md1.contains(ANALYTICAL_PROVENANCE));
    assert!(md1.contains(SPICE_PROVENANCE));

    ngspice::assert_budget_kept();
}
