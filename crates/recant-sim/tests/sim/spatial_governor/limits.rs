use super::*;

#[test]
fn reject_every_nonfinite_field_and_invalid_envelope_before_observation() {
    let (t, c) = planar_2lal_step();
    let p = GovernorPolicy::default();
    let reject = |bad: GovernorPolicy| {
        assert!(bad.validate().is_err(), "{bad:?}");
        assert!(solve_with(&t, &c, &bad, |_| panic!("observed invalid control")).is_err());
    };
    for x in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -273.15] {
        reject(GovernorPolicy { warn_c: x, ..p });
        reject(GovernorPolicy { target_c: x, ..p });
        reject(GovernorPolicy { cutoff_c: x, ..p });
        reject(GovernorPolicy { wdm_park_c: x, ..p });
        reject(GovernorPolicy { gain: x, ..p });
        reject(GovernorPolicy { ramp_down: x, ..p });
        reject(GovernorPolicy { ramp_up: x, ..p });
        reject(GovernorPolicy {
            hysteresis_k: x,
            ..p
        });
    }
    for x in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -0.1, 0.0, 1.001] {
        reject(GovernorPolicy {
            min_freq_scale: x,
            ..p
        });
        reject(GovernorPolicy {
            min_credit_scale: x,
            ..p
        });
    }
    let coincident = GovernorPolicy {
        warn_c: p.target_c,
        ..p
    };
    assert_eq!(
        coincident.validate(),
        Err("invalid governor temperature thresholds")
    );
    reject(coincident);
    reject(GovernorPolicy {
        target_c: p.warn_c - 1.0,
        ..p
    });
    reject(GovernorPolicy {
        target_c: p.cutoff_c,
        ..p
    });
    reject(GovernorPolicy {
        target_c: p.cutoff_c + 1.0,
        ..p
    });
    reject(GovernorPolicy {
        wdm_park_c: p.warn_c - 1.0,
        ..p
    });
    reject(GovernorPolicy {
        wdm_park_c: p.cutoff_c,
        ..p
    });
    reject(GovernorPolicy {
        hysteresis_k: p.target_c - p.warn_c,
        ..p
    });
    let idle = GovernorPolicy {
        min_freq_scale: 1.0,
        min_credit_scale: 1.0,
        gain: 0.0,
        ramp_up: 0.0,
        ramp_down: 0.0,
        hysteresis_k: 0.0,
        ..p
    };
    assert_eq!(solve(&t, &c, &idle).unwrap(), open_loop(&t, &c).unwrap());
}

#[test]
fn invalid_transient_inputs_and_unattainable_targets_fail_closed() {
    let (t, c) = planar_2lal_step();
    let p = GovernorPolicy::default();
    let reject = |change: fn(&mut TransientConfig)| {
        let mut bad = c.clone();
        change(&mut bad);
        assert!(solve_with(&t, &bad, &p, |_| panic!("observed invalid config")).is_err());
    };
    reject(|c| c.steps = 0);
    reject(|c| c.steps = usize::MAX);
    reject(|c| c.dt_s = 0.0);
    reject(|c| c.dt_s = f64::MAX);
    reject(|c| c.dt_s = f64::NAN);
    reject(|c| c.dt_s = f64::from_bits(1));
    reject(|c| c.c_th_j_per_k[0] = f64::MAX);
    reject(|c| c.tol_k = -1.0);
    reject(|c| c.max_iters = 0);
    reject(|c| c.t_runaway_c = f64::NAN);
    reject(|c| c.t_runaway_c = 55.0);
    reject(|c| c.c_th_j_per_k.clear());
    reject(|c| c.c_th_j_per_k[0] = -1.0);
    reject(|c| c.t0_c.clear());
    reject(|c| c.t0_c[0] = -273.15);
    reject(|c| c.island_duty.clear());
    reject(|c| c.link_duty.clear());
    reject(|c| c.island_duty[0] = DutySchedule::Constant(-1.0));
    reject(|c| c.link_duty[0] = DutySchedule::Constant(f64::MAX));
    let cold = GovernorPolicy {
        warn_c: 20.0,
        target_c: t.config.ambient_c,
        ..p
    };
    assert!(solve(&t, &c, &cold).is_err());
    let mut bad = t;
    bad.links[0].dst = 999;
    assert!(solve(&bad, &c, &p).is_err());
}

#[test]
fn cutoff_and_failed_newton_steps_never_claim_completed_work() {
    let (t, mut c) = supercritical_runaway_onset();
    let p = GovernorPolicy {
        cutoff_c: 60.0,
        ..Default::default()
    };
    c.t0_c[0] = 60.0;
    let hot = solve_with(&t, &c, &p, |_| panic!("initial cutoff")).unwrap();
    assert_eq!(hot.transient.t_runaway_ms(), Some(0.0));
    assert_eq!(hot.min_clock_q, None);
    assert_eq!(hot.delivered_work_fraction, 0.0);
    c.t0_c[0] = 25.0;
    c.max_iters = 1;
    let failed = solve_with(&t, &c, &p, |_| panic!("unresolved step")).unwrap();
    assert_eq!(
        failed.transient.runaway_cause,
        Some(RunawayCause::IterationLimit)
    );
    assert_eq!(failed.transient.completed_steps, 0);
    assert_eq!(failed.transient.energy.energy_in_j, 0.0);
    assert_eq!(failed.throttle_duty_fraction, 0.0);
    assert_eq!(failed.delivered_work_fraction, 0.0);
    c.max_iters = t.config.max_iters;
    let stuck = GovernorPolicy {
        min_freq_scale: 1.0,
        min_credit_scale: 1.0,
        ..p
    };
    let stopped = solve(&t, &c, &stuck).unwrap();
    assert_eq!(stopped.transient.runaway_cause, Some(RunawayCause::Cutoff));
    assert!((60.0..61.0).contains(&stopped.peak_temp_c));
    assert!(pareto::sweep(&t, &c, &stuck, &[55.0]).is_err());
    c.t_runaway_c = 58.0;
    assert!((58.0..59.0).contains(&solve(&t, &c, &stuck).unwrap().peak_temp_c));
}

#[test]
fn unrepresentable_scales_and_scheduled_work_are_rejected() {
    let (mut t, _) = planar_2lal_step();
    let mut c = TransientConfig::new(&t, 1e-5, 2);
    c.t0_c.fill(65.0);
    let p = GovernorPolicy {
        ramp_down: 1.0,
        ..Default::default()
    };
    let tiny = f64::from_bits(1);
    assert!(
        solve(
            &t,
            &c,
            &GovernorPolicy {
                min_freq_scale: tiny,
                ..p
            }
        )
        .is_err()
    );
    assert!(
        solve(
            &t,
            &c,
            &GovernorPolicy {
                min_credit_scale: tiny,
                ..p
            }
        )
        .is_err()
    );
    for a in &mut t.islands {
        a.activity = 0.0;
    }
    c.island_duty.fill(DutySchedule::Constant(f64::MAX));
    assert_eq!(solve(&t, &c, &p), Err("scheduled work overflow"));
    c.island_duty.fill(DutySchedule::Constant(0.0));
    c.link_duty.fill(DutySchedule::Constant(0.0));
    assert_eq!(solve(&t, &c, &p).unwrap().delivered_work_fraction, 0.0);

    let (wt, mut wc) = photonic_wdm_burst();
    wc.t0_c = vec![55.0, 25.0, 25.0];
    let wp = GovernorPolicy {
        ramp_down: 1.0,
        wdm_park_c: 80.0,
        min_credit_scale: 1e-11,
        ..Default::default()
    };
    assert!(solve(&wt, &wc, &wp).is_err());
}
