use super::*;
use recant_sim::spatial_cosim::{
    SignoffVerdict, Violation, links::Signal, solver::RunawayCause, thermal::ThermalNetwork,
    transient_step,
};

#[test]
fn budgets_match_raw_simulation_and_uniform_ambient_reference() {
    for row in &suite().rows {
        let a = &row.activity;
        let t = topology(a, Floorplan::default()).unwrap();
        let sim = solve(&t).unwrap();
        let p = sim.point.unwrap();
        let s = &row.signoff;
        let m = s.metrics.unwrap();
        for (budget, link) in p.links.iter().zip(&a.run.links) {
            assert_eq!(
                u128::from(budget.conversions) * u128::from(link.traffic.words),
                u128::from(link.eo_events) + u128::from(link.oe_events)
            );
        }
        assert_eq!(
            s.verdict == Verdict::Pass,
            sim.verdict == SignoffVerdict::Pass
        );
        assert_eq!(s.ambient_headroom_k > 0.0, s.verdict == Verdict::Pass);
        let initial = vec![25.0; t.islands.len()];
        let cold = transient_step(&t, &initial, 1e-22).unwrap().point.unwrap();
        near(s.decoupled_power_w, cold.power_w());
        near(m.total_power_w, p.rejected_w);
        near(m.link_power_w, p.islands.iter().map(|i| i.links_w).sum());
        near(
            m.heater_power_w,
            p.links
                .iter()
                .map(|l| l.heaters_w[0] + l.heaters_w[1])
                .sum(),
        );
        assert_eq!(m.heater_power_w > 0.0, row.fabric == OpticalWdm);
        assert!(m.coupled_over_decoupled_ratio > 1.0);
        near(m.coupled_over_decoupled_ratio, p.power_w() / cold.power_w());
        near(
            m.edp_j_s,
            p.power_w() * (a.run.elapsed_ps as f64).powi(2) * 1e-24,
        );
        near(
            m.peak_temp_c,
            p.islands
                .iter()
                .map(|i| i.junction_c)
                .fold(f64::NEG_INFINITY, f64::max),
        );
        near(
            m.min_clock_q,
            p.islands.iter().map(|i| i.q).fold(f64::INFINITY, f64::min),
        );
        near(m.clock_q_margin, m.min_clock_q - t.config.min_q);
        let margin = p
            .links
            .iter()
            .map(|l| match l.signal {
                Signal::Optical { margin_db, .. } | Signal::Serial { margin_db, .. } => margin_db,
                Signal::Synchronous { margin_deg, .. } => margin_deg,
            })
            .fold(f64::INFINITY, f64::min);
        near(m.worst_link_margin, margin);
    }
}

#[test]
fn vertical_heat_path_and_physical_ambient_boundary() {
    let r = row("commit_horizon_mir", HybridBond, Depth::Full);
    let mut t = topology(&r.activity, Floorplan::default()).unwrap();
    let net = ThermalNetwork::new(&t).unwrap();
    near(-net.matrix()[0][1], 0.05 + 0.0704);
    assert_eq!(net.sink_w_per_k()[1], 0.0);
    let limit = t.config.ambient_c + r.signoff.ambient_headroom_k;
    assert!(limit > 80.0 && limit < 105.0);
    t.config.ambient_c = limit - 1e-7;
    assert_eq!(solve(&t).unwrap().verdict, SignoffVerdict::Pass);
    t.config.ambient_c = limit + 1e-7;
    assert!(matches!(
        solve(&t).unwrap().verdict,
        SignoffVerdict::Fail(_)
    ));
}

#[test]
fn preserve_stable_failures_and_reject_thermal_runaway() {
    let s = suite();
    let a = &s.rows[s.probe_index].activity;
    let mut floor = Floorplan::default();
    assert_eq!(signoff(a, floor).unwrap().verdict, Verdict::Pass);
    floor.config.min_q = 500.0;
    let clock = signoff(a, floor).unwrap();
    assert_eq!(clock.verdict, Verdict::ClockQFail);
    assert!(clock.metrics.unwrap().clock_q_margin < 0.0);
    floor.config.ambient_c = 106.0;
    let hot = signoff(a, floor).unwrap();
    assert_eq!(hot.verdict, Verdict::ThermalFail);
    assert!(hot.metrics.unwrap().peak_temp_c > 105.0);
    assert!(
        hot.violations
            .iter()
            .any(|v| matches!(v, Violation::ClockQ(_)))
    );
    let wire = &row("rev_transformer", SyncWire, Depth::One).signoff;
    assert_eq!(wire.verdict, Verdict::LinkBudgetFail);
    assert!(wire.metrics.unwrap().worst_link_margin < 0.0);
    assert_eq!(s.probe.verdict, Verdict::Runaway);
    assert_eq!(
        s.probe.violations,
        [Violation::ThermalRunaway(RunawayCause::Cutoff)]
    );
    assert!(s.probe.metrics.is_none());
    assert_eq!(s.probe.ambient_headroom_k, 0.0);
    assert!(s.probe.decoupled_power_w > 40.0);
    assert!(s.stress.config.ambient_c < s.stress.config.t_runaway_c);
}
