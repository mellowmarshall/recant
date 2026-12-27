use super::*;
use DutySchedule::{Constant, PeriodicBurst, StepPulse};

fn periodic(period_s: f64, duty: f64) -> DutySchedule {
    PeriodicBurst {
        period_s,
        duty,
        active_scale: 2.0,
        idle_scale: 0.0,
    }
}

#[test]
fn pulse_and_periodic_boundaries_are_right_endpoint_samples() {
    let pulse = StepPulse {
        start_s: 0.1,
        end_s: 0.3,
        active_scale: 1.0,
        idle_scale: 0.25,
    };
    let burst = periodic(0.3, 1.0 / 3.0);
    for (k, (a, b)) in [
        (0.25, 2.0),
        (1.0, 0.0),
        (1.0, 0.0),
        (0.25, 2.0),
        (0.25, 0.0),
    ]
    .into_iter()
    .enumerate()
    {
        let t = k as f64 * 0.1;
        assert_eq!(pulse.scale_at(t), a);
        assert_eq!(burst.scale_at(t), b);
        assert_eq!(periodic(0.3, 0.0).scale_at(t), 0.0);
        assert_eq!(periodic(0.3, 1.0).scale_at(t), 2.0);
    }
    assert_eq!(burst.scale_at(0.9), 2.0);
    let t = linear_rc();
    let mut cfg = TransientConfig::new(&t, 0.1, 4);
    cfg.island_duty[0] = pulse;
    let mut samples = Vec::new();
    solve_with(&t, &cfg, |s| samples.push(s.islands[0].active_w)).unwrap();
    assert_eq!(samples, [1.0, 1.0, 0.25, 0.25]);
}

#[test]
fn scheduled_wire_and_switching_leave_clock_and_leakage_live() {
    let mut t = planar_2lal_pair();
    t.islands[0].fixed_w = 1.0;
    let mut cfg = TransientConfig::new(&t, 0.001, 8);
    cfg.t0_c = vec![60.0, 40.0];
    cfg.island_duty[0] = periodic(0.004, 0.5);
    cfg.island_duty[1] = Constant(0.0);
    cfg.link_duty[0] = periodic(0.002, 0.5);
    let mut k = 0;
    let run = solve_with(&t, &cfg, |s| {
        k += 1;
        let wire_active = k % 2 == 0;
        assert_eq!(s.links[0].signal.is_some(), wire_active);
        let endpoint_w = if wire_active {
            0.25 * 248e-15 * 0.64 * 32e9
        } else {
            0.0
        };
        for a in &s.islands {
            close(a.links_w, endpoint_w, 1e-15);
            assert!(a.clock_w > 0.0);
            let leak = 0.02 * ((a.junction_c - 25.0) / 22.0).exp2();
            close(a.leakage_w, leak, 1e-14);
        }
        let expected = if k % 4 < 2 { 2.32 } else { 0.0 };
        close(s.islands[0].active_w, expected, 1e-14);
        assert_eq!(s.islands[1].active_w, 0.0);
    })
    .unwrap();
    assert_eq!(run.completed_steps, 8);
    assert_eq!(run.islands[0].t_max_c, 60.0);
    assert!(run.islands[0].delta_t_c.is_some());
    cfg.steps = 3;
    assert!(solve(&t, &cfg).unwrap().islands[0].delta_t_c.is_none());
}

#[test]
fn continuous_ring_tracking_and_rate_dependent_margins() {
    let (t, mut cfg) = photonic_wdm_burst();
    cfg.steps = 80;
    let (mut peak, mut shift, mut margin) = (0.0_f64, 0.0_f64, f64::INFINITY);
    let mut parked = 0;
    let run = solve_with(&t, &cfg, |s| {
        let (tx, rx) = (
            s.islands[0].junction_c - 25.0,
            s.islands[1].junction_c - 25.0,
        );
        let heater = 4.0 * 0.012 * 0.08 * (tx + rx) / 20.0;
        close(s.links[0].heater_w, heater, 1e-14);
        peak = peak.max(heater);
        shift = shift.max(tx.max(rx) * 0.08);
        match s.links[0].signal {
            Some(Signal::Optical { margin_db, .. }) => margin = margin.min(margin_db),
            None => {
                parked += 1;
                assert!(s.links[1].signal.is_none());
                close(
                    s.islands[0].links_w,
                    0.08 + 4.0 * 0.012 * 0.08 * tx / 20.0,
                    1e-14,
                );
                close(
                    s.islands[2].links_w,
                    4.0 * 0.012 * 0.08 * (s.islands[2].junction_c - 25.0) / 20.0,
                    1e-14,
                );
            }
            _ => panic!(),
        }
    })
    .unwrap();
    assert_eq!(parked, 60);
    let l = run.links[0];
    close(l.peak_heater_w, peak, 1e-14);
    close(l.heater_excursion_w, peak, 1e-14);
    close(l.peak_shift_nm, shift, 1e-14);
    let Some(Signal::Optical { margin_db, .. }) = l.worst else {
        panic!()
    };
    close(margin, margin_db, 1e-12);
    cfg.link_duty[0] = Constant(0.5);
    let slower = solve(&t, &cfg).unwrap();
    let Some(Signal::Optical { margin_db, .. }) = slower.links[0].worst else {
        panic!()
    };
    assert!(margin_db > margin);
}

#[test]
fn peak_violations_survive_cooldown_and_idle_links() {
    let mut t = stacked_3d_hybrid_4island();
    let mut cfg = TransientConfig::new(&t, 1e-3, 20);
    cfg.link_duty[4] = StepPulse {
        start_s: 0.002,
        end_s: 0.004,
        active_scale: 4.0,
        idle_scale: 0.0,
    };
    t.config.min_snr_db = 70.0;
    let mut min_snr = f64::INFINITY;
    let mut max_skew = 0.0_f64;
    let run = solve_with(&t, &cfg, |s| {
        if let Some(Signal::Serial { snr_db, .. }) = s.links[4].signal {
            min_snr = min_snr.min(snr_db);
        }
        let Some(Signal::Synchronous { skew_deg, .. }) = s.links[2].signal else {
            panic!()
        };
        max_skew = max_skew.max(skew_deg);
    })
    .unwrap();
    let Some(Signal::Serial {
        snr_db, margin_db, ..
    }) = run.links[4].worst
    else {
        panic!()
    };
    assert_eq!(min_snr, snr_db);
    assert!(margin_db < 0.0);
    let Some(Signal::Synchronous { skew_deg, .. }) = run.links[2].worst else {
        panic!()
    };
    assert_eq!(max_skew, skew_deg);
    assert_eq!(run.verdict, TransientVerdict::LinkMarginViolation);
    cfg.link_duty[4] = Constant(0.0);
    assert_eq!(solve(&t, &cfg).unwrap().verdict, TransientVerdict::Pass);
    t.config.max_skew_deg = 1.0;
    assert_eq!(
        solve(&t, &cfg).unwrap().verdict,
        TransientVerdict::LinkMarginViolation
    );
    let mut t = linear_rc();
    t.islands[0].t_max_c = Some(30.0);
    let mut cfg = TransientConfig::new(&t, 0.001, 40);
    cfg.island_duty[0] = StepPulse {
        start_s: 0.0,
        end_s: 0.006,
        active_scale: 1.0,
        idle_scale: 0.0,
    };
    let r = solve(&t, &cfg).unwrap();
    assert!(
        r.islands[0].t_min_c == 25.0
            && r.islands[0].t_final_c < 30.0
            && r.islands[0].t_max_c > 30.0
    );
    assert_eq!(r.verdict, TransientVerdict::ThermalCapViolation);
}

#[test]
fn config_rejects_invalid_states_scales_and_topologies() {
    let mut t = planar_2lal_pair();
    t.islands[1].area_mm2 = 0.5;
    t.config.ambient_c = 32.0;
    let base = TransientConfig::new(&t, 0.001, 2);
    assert_eq!(base.t0_c, vec![32.0; 2]);
    assert_eq!(base.c_th_j_per_k, [0.0002, 0.0001]);
    let reject = |edit: &dyn Fn(&mut TransientConfig)| {
        let mut c = base.clone();
        edit(&mut c);
        assert!(c.validate(&t).is_err(), "{c:?}");
        assert!(solve(&t, &c).is_err());
    };
    reject(&|c| c.steps = 0);
    reject(&|c| c.max_iters = 0);
    reject(&|c| c.t0_c.clear());
    reject(&|c| c.c_th_j_per_k.push(1.0));
    reject(&|c| c.island_duty.clear());
    reject(&|c| c.link_duty.clear());
    for x in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -1.0, 0.0] {
        reject(&|c| c.dt_s = x);
        reject(&|c| c.tol_k = x);
        reject(&|c| c.c_th_j_per_k[0] = x);
        reject(&|c| c.link_duty[0] = periodic(x, 0.5));
        if !x.is_finite() {
            reject(&|c| c.t0_c[0] = x);
            reject(&|c| c.t_runaway_c = x);
        }
        if x != 0.0 {
            reject(&|c| c.island_duty[0] = Constant(x));
            reject(&|c| c.link_duty[0] = periodic(0.01, x));
            reject(&|c| {
                c.link_duty[0] = StepPulse {
                    start_s: 0.0,
                    end_s: 0.01,
                    active_scale: 1.0,
                    idle_scale: x,
                }
            });
        }
    }
    reject(&|c| c.link_duty[0] = periodic(0.01, 1.01));
    reject(&|c| {
        c.island_duty[0] = StepPulse {
            start_s: 0.01,
            end_s: 0.01,
            active_scale: 1.0,
            idle_scale: 0.0,
        }
    });
    reject(&|c| c.t0_c[0] = -273.15);
    t.links[0].dst = 999;
    assert!(solve(&t, &base).is_err());
}

#[test]
fn canonical_summary_is_deterministic_and_labelled() {
    let report = report::canonical_report().unwrap();
    assert_eq!(report, report::canonical_report().unwrap());
    assert!(
        report
            .json
            .starts_with(r#"{"provenance":"[I] UNCALIBRATED","benchmarks":["#)
    );
    for (name, _, _) in canonical() {
        assert!(
            report
                .markdown
                .contains(&format!("[I] UNCALIBRATED {name}"))
        );
        assert_eq!(report.json.matches(name).count(), 1);
    }
    assert_eq!(report.json.matches("thermal_runaway_cutoff").count(), 1);
    assert_eq!(report.json.matches(r#""verdict":"pass""#).count(), 3);
    assert_eq!(report.json.matches(r#""t_runaway_ms":null"#).count(), 3);
    assert_eq!(
        report
            .json
            .matches(r#""constant_steady_error_k":null"#)
            .count(),
        1
    );
    for forbidden in ["-0.0", "NaN", "inf", ",]", ",}"] {
        assert!(!report.json.contains(forbidden));
    }
}

fn reject_before_streaming(t: &SpatialSimTopology, cfg: &TransientConfig) {
    assert!(cfg.validate(t).is_err());
    assert!(solve(t, cfg).is_err());
    assert!(solve_with(t, cfg, |_| panic!("unexpected endpoint")).is_err());
}

#[test]
fn scheduled_link_rates_are_validated_before_streaming() {
    let (t, mut cfg) = photonic_wdm_burst();
    cfg.steps = 10;
    cfg.link_duty[0] = Constant(1e-10);
    reject_before_streaming(&t, &cfg);
    let pulse = |start_s| StepPulse {
        start_s,
        end_s: 0.003,
        active_scale: 1e-10,
        idle_scale: 1.0,
    };
    cfg.link_duty[0] = pulse(0.002);
    cfg.validate(&t).unwrap();
    assert_eq!(solve(&t, &cfg).unwrap().completed_steps, cfg.steps);
    cfg.link_duty[0] = pulse(0.0005);
    reject_before_streaming(&t, &cfg);
    let burst = |duty| PeriodicBurst {
        period_s: 0.002,
        duty,
        active_scale: 1.0,
        idle_scale: 1e-10,
    };
    cfg.link_duty[0] = burst(1.0);
    cfg.validate(&t).unwrap();
    cfg.link_duty[0] = burst(0.5);
    reject_before_streaming(&t, &cfg);
    let wire = planar_2lal_pair();
    let mut cfg = TransientConfig::new(&wire, 0.001, 2);
    cfg.link_duty[0] = Constant(1e305);
    reject_before_streaming(&wire, &cfg);
}

#[test]
fn scheduled_island_overflow_is_rejected_before_streaming() {
    let mut t = planar_2lal_pair();
    t.islands[0].fixed_w = 0.95;
    let mut cfg = TransientConfig::new(&t, 0.001, 4);
    cfg.island_duty[0] = Constant(f64::MAX);
    reject_before_streaming(&t, &cfg);
    cfg.island_duty[0] = StepPulse {
        start_s: 0.002,
        end_s: 0.003,
        active_scale: f64::MAX,
        idle_scale: 1.0,
    };
    reject_before_streaming(&t, &cfg);
}

#[test]
fn burst_cycle_ceiling_preserves_the_last_quarter_duty() {
    let t = linear_rc();
    let limit = 2.0_f64.powi(24);
    let mut cfg = TransientConfig::new(&t, limit, 1);
    let burst = periodic(1.0, 0.25);
    cfg.island_duty[0] = burst;
    cfg.validate(&t).unwrap();
    for i in 0..100 {
        let time = limit - 1.0 + f64::from(i) / 100.0;
        assert_eq!(burst.scale_at(time), if i < 25 { 2.0 } else { 0.0 });
    }
    cfg.dt_s = limit.next_up();
    reject_before_streaming(&t, &cfg);
}

#[test]
fn pulse_edges_interrupt_the_final_ripple_period() {
    let t = planar_2lal_pair();
    let mut cfg = TransientConfig::new(&t, 0.001, 10);
    cfg.island_duty[0] = periodic(0.004, 0.5);
    for (start_s, end_s, interrupted) in [
        (0.001, 0.006, false),
        (0.006, 0.011, false),
        (0.007, 0.011, true),
        (0.003, 0.009, true),
        (0.007, 0.008, true),
        (0.003, 0.010, true),
    ] {
        cfg.link_duty[0] = StepPulse {
            start_s,
            end_s,
            active_scale: 1.0,
            idle_scale: 0.0,
        };
        let run = solve(&t, &cfg).unwrap();
        assert_eq!(run.completed_steps, cfg.steps);
        for a in &run.islands {
            assert_eq!(a.delta_t_c.is_none(), interrupted);
        }
    }
}

#[test]
fn time_zero_link_counts_for_signoff_without_streaming() {
    let mut t = planar_2lal_pair();
    t.config.max_skew_deg = 1.0;
    let mut cfg = TransientConfig::new(&t, 0.001, 2);
    cfg.link_duty[0] = periodic(0.01, 0.05);
    let mut endpoints = Vec::new();
    let run = solve_with(&t, &cfg, |s| {
        assert!(s.links[0].signal.is_none());
        endpoints.push(s.time_s);
    })
    .unwrap();
    assert_eq!(endpoints, [0.001, 0.002]);
    assert!(run.links[0].worst.is_some());
    assert_eq!(run.verdict, TransientVerdict::LinkMarginViolation);
}
