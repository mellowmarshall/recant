use recant_sim::spatial_cosim::links::Signal;
use recant_sim::spatial_cosim::solver::RunawayCause;
use recant_sim::spatial_cosim::thermal::ThermalNetwork;
use recant_sim::spatial_governor::*;
use recant_sim::spatial_transient::benchmarks::*;
use recant_sim::spatial_transient::{self, DutySchedule, TransientConfig, TransientVerdict};

mod limits;
mod tradeoffs;

fn close(actual: f64, expected: f64, tolerance: f64) {
    assert!(
        (actual - expected).abs() <= tolerance,
        "{actual} vs {expected}"
    );
}

#[test]
fn independent_heat_ledgers_at_every_accepted_boundary() {
    for (_, t, cfg) in canonical() {
        let net = ThermalNetwork::new(&t).unwrap();
        let mut prev = cfg.t0_c.clone();
        let mut count = 0;
        let (mut input, mut sink) = (0.0, 0.0);
        let (mut worst_step, mut worst_prefix) = (0.0_f64, 0.0_f64);
        let mut last = None;
        let run = solve_with(&t, &cfg, &GovernorPolicy::default(), |step| {
            count += 1;
            let s = step.sample;
            assert_eq!(s.time_s, count as f64 * cfg.dt_s);
            let (mut generated, mut rejected, mut stored, mut total) = (0.0, 0.0, 0.0, 0.0);
            for (i, a) in s.islands.iter().enumerate() {
                let added = cfg.dt_s * (a.active_w + a.clock_w + a.leakage_w + a.links_w);
                let delta = cfg.c_th_j_per_k[i] * (a.junction_c - prev[i]);
                let flux: f64 = net.matrix()[i]
                    .iter()
                    .zip(&s.islands)
                    .map(|(g, node)| g * (node.junction_c - t.config.ambient_c))
                    .sum();
                close(added, delta + cfg.dt_s * flux, 1e-13);
                generated += added;
                rejected += cfg.dt_s * net.sink_w_per_k()[i] * (a.junction_c - t.config.ambient_c);
                stored += delta;
                total += cfg.c_th_j_per_k[i] * (a.junction_c - cfg.t0_c[i]);
                prev[i] = a.junction_c;
            }
            input += generated;
            sink += rejected;
            let e = s.energy;
            let sum = step.cumulative;
            close(e.energy_in_j, generated, 1e-15);
            close(e.energy_dissipated_sink_j, rejected, 1e-15);
            close(e.energy_stored_delta_j, stored, 1e-15);
            close(sum.energy_in_j, input, 1e-13);
            close(sum.energy_dissipated_sink_j, sink, 1e-13);
            close(sum.energy_stored_delta_j, total, 1e-13);
            close(generated, rejected + stored, 1e-13);
            close(input, sink + total, 1e-12);
            assert!(e.error_j() <= 1e-10 * generated.max(rejected));
            assert!(sum.error_j() <= 1e-10 * input.max(sink));
            worst_step = worst_step.max(e.error_j());
            worst_prefix = worst_prefix.max(sum.error_j());
            last = Some(sum);
        })
        .unwrap();
        assert_eq!(count, cfg.steps);
        assert_eq!(run.transient.verdict, TransientVerdict::Pass);
        assert_eq!(run.transient.energy, last.unwrap());
        assert_eq!(run.transient.max_step_error_j, worst_step);
        assert_eq!(run.max_cumulative_error_j, worst_prefix);
        assert!(worst_prefix > 0.0);
    }
}

#[test]
fn leaky_tier_survives_the_entire_horizon() {
    let (t, c) = supercritical_runaway_onset();
    let baseline = open_loop(&t, &c).unwrap();
    assert_eq!(
        baseline.transient,
        spatial_transient::solve(&t, &c).unwrap()
    );
    assert_eq!(baseline.transient.runaway_cause, Some(RunawayCause::Cutoff));
    assert_eq!(
        baseline.transient.verdict,
        TransientVerdict::ThermalRunaway { onset_ms: 6.808 }
    );
    assert_eq!(baseline.delivered_work_fraction, 3404.0 / 12000.0);
    let mut previous = c.t0_c.clone();
    let (mut work, mut throttled) = (0.0, 0);
    let mut at_end = 0.0;
    let policy = GovernorPolicy::default();
    let run = solve_with(&t, &c, &policy, |step| {
        if previous[1] <= policy.warn_c {
            assert_eq!(step.frequency, [1.0, 1.0]);
            assert_eq!(step.credit, [1.0]);
        } else {
            assert_eq!(step.frequency[0], 1.0);
            assert!((policy.min_freq_scale..1.0).contains(&step.frequency[1]));
            assert!((policy.min_credit_scale..1.0).contains(&step.credit[0]));
            throttled += 1;
        }
        assert!(!step.parked[0]);
        for (old, a) in previous.iter_mut().zip(&step.sample.islands) {
            *old = a.junction_c;
        }
        if step.sample.time_s >= 0.023 && at_end == 0.0 {
            at_end = previous[1];
        }
        work += 1.0 + step.frequency[1] + step.credit[0];
    })
    .unwrap();
    assert_eq!(run.transient.verdict, TransientVerdict::Pass);
    assert_eq!(run.transient.completed_steps, c.steps);
    assert_eq!(run.transient.runaway_cause, None);
    assert!(run.peak_temp_c < policy.target_c && policy.target_c < c.t_runaway_c);
    close(run.peak_temp_c, previous[1], 1e-10);
    close(at_end, previous[1], 0.001);
    assert_eq!(
        run.throttle_duty_fraction,
        throttled as f64 / c.steps as f64
    );
    assert_eq!(run.delivered_work_fraction, work / (3 * c.steps) as f64);
    assert!(run.delivered_work_fraction > 0.65);
    assert!(run.min_clock_q.unwrap() > t.config.min_q);
    assert!(run.min_phase_deg.unwrap() > 0.0);
}

#[test]
fn below_warning_every_sample_and_summary_match_the_transient() {
    let p = GovernorPolicy {
        warn_c: 60.0,
        target_c: 70.0,
        wdm_park_c: 70.0,
        ..Default::default()
    };
    for (_, t, c) in canonical().into_iter().take(3) {
        let mut samples = Vec::new();
        let expected = spatial_transient::solve_with(&t, &c, |s| samples.push(s.clone())).unwrap();
        let mut samples = samples.into_iter();
        let actual = solve_with(&t, &c, &p, |step| {
            assert_eq!(step.sample, &samples.next().unwrap());
            assert!(step.frequency.iter().chain(step.credit).all(|&x| x == 1.0));
            assert!(!step.parked.contains(&true));
        })
        .unwrap();
        assert!(samples.next().is_none());
        assert!(actual.peak_temp_c < p.warn_c);
        assert_eq!(actual.transient, expected);
        assert_eq!(actual, open_loop(&t, &c).unwrap());
        assert_eq!(actual.throttle_duty_fraction, 0.0);
        assert_eq!(actual.delivered_work_fraction, 1.0);
    }
}

#[test]
fn uniform_feedback_matches_directly_rescaled_four_medium_physics() {
    let (t, mut c) = stacked_3d_burst_ai();
    c.steps = 1;
    c.t0_c.fill(50.0);
    let p = GovernorPolicy {
        ramp_down: 1.0,
        ..Default::default()
    };
    let mut reference = t.clone();
    for node in &mut reference.islands {
        node.frequency_hz *= 0.6;
        node.leak_ref_w *= 0.6;
    }
    reference.config.vdd_v *= 0.6;
    for link in &mut reference.links {
        link.words_per_sec *= 0.625;
    }
    let mut expected = None;
    spatial_transient::solve_with(&reference, &c, |s| expected = Some(s.clone())).unwrap();
    let run = solve_with(&t, &c, &p, |step| {
        assert_eq!(step.frequency, [0.6; 4]);
        assert_eq!(step.credit, [0.625; 5]);
        assert_eq!(step.sample, expected.as_ref().unwrap());
        assert_eq!(step.requested, 9.0);
        assert_eq!(step.delivered, 4.0 * 0.6 + 5.0 * 0.625);
    })
    .unwrap();
    assert_eq!(run.transient.completed_steps, 1);
    assert_eq!(run.throttle_duty_fraction, 1.0);
    assert_eq!(run.delivered_work_fraction, 5.525 / 9.0);
    assert!(run.min_clock_q.unwrap() > 0.0);
    assert!(run.min_optical_db.unwrap() > 0.0);
    assert!(run.min_serial_db.unwrap() > 0.0);
    assert!(run.min_phase_deg.unwrap() > 0.0);
}

#[test]
fn hot_receiver_parks_only_its_own_bank_then_releases_after_cooling() {
    let (t, _) = photonic_wdm_burst();
    let mut c = TransientConfig::new(&t, 1e-5, 40);
    c.t0_c[2] = 55.0;
    let mut previous = c.t0_c[2];
    let mut off = 0;
    let mut in_band = false;
    let mut resumed = false;
    let p = GovernorPolicy::default();
    let run = solve_with(&t, &c, &p, |step| {
        let channel = step.sample.links[1];
        assert!(!step.parked[0]);
        assert!(step.sample.links[0].signal.is_some());
        assert_eq!(step.parked[1], previous >= 54.5);
        if step.parked[1] {
            off += 1;
            in_band |= previous < 55.0;
            assert_eq!(channel.signal, None);
            assert_eq!(channel.heater_w, 0.0);
            assert_eq!(step.sample.islands[2].links_w, 0.0);
            assert!(channel.shift_nm > 0.0);
            assert_eq!(step.delivered, 3.0 + step.frequency[2]);
        } else {
            resumed = true;
            assert!(matches!(channel.signal, Some(Signal::Optical { .. })));
            assert!(channel.heater_w > 0.0);
        }
        previous = step.sample.islands[2].junction_c;
    })
    .unwrap();
    assert!(in_band && resumed);
    assert_eq!(run.park_duty_fraction, off as f64 / c.steps as f64);
    assert!(run.min_optical_db.is_some());
}

#[test]
fn rate_limits_and_hysteresis_act_on_the_previous_junction() {
    let (t, _) = planar_2lal_step();
    let mut c = TransientConfig::new(&t, 2e-5, 160);
    c.t0_c[0] = 60.0;
    let p = GovernorPolicy {
        ramp_down: 0.25,
        ramp_up: 0.01,
        ..Default::default()
    };
    let mut previous = 60.0;
    let mut prior = 1.0;
    let mut floor = false;
    let mut held = false;
    let mut recovering = false;
    let run = solve_with(&t, &c, &p, |step| {
        let f = step.frequency[0];
        assert_eq!(step.frequency[1], 1.0);
        if previous >= 55.0 {
            assert_eq!(f, (prior - 0.25_f64).max(0.2));
            if f == 0.2 {
                assert_eq!(step.credit[0], 0.25);
                floor = true;
            }
        } else if previous >= 54.5 {
            assert_eq!(f, 0.2);
            held = true;
        } else {
            let demand = 1.0 - 0.8 * ((previous + 0.5 - 45.0) / 10.0_f64).max(0.0);
            close(f, demand.min(prior + 0.01), 1e-14);
            recovering |= demand > prior + 0.01;
        }
        prior = f;
        previous = step.sample.islands[0].junction_c;
    })
    .unwrap();
    assert_eq!(run.transient.completed_steps, c.steps);
    assert!(floor && held && recovering);
}

#[test]
fn parking_removes_pump_and_tracking_even_between_bursts() {
    let (t, _) = photonic_wdm_burst();
    let mut c = TransientConfig::new(&t, 1e-5, 1);
    c.link_duty.fill(DutySchedule::Constant(0.0));
    c.t0_c[1] = 55.0;
    let p = GovernorPolicy {
        min_freq_scale: 1.0,
        min_credit_scale: 1.0,
        ..Default::default()
    };
    let live = open_loop(&t, &c).unwrap();
    let parked = solve_with(&t, &c, &p, |step| {
        assert_eq!(step.parked, [true, true]);
        assert!(step.sample.islands.iter().all(|a| a.links_w == 0.0));
        assert!(
            step.sample
                .links
                .iter()
                .all(|l| l.heater_w == 0.0 && l.signal.is_none())
        );
    })
    .unwrap();
    assert_eq!(parked.min_optical_db, None);
    assert_eq!(parked.park_duty_fraction, 1.0);
    assert_eq!(parked.throttle_duty_fraction, 1.0);
    assert_eq!(parked.delivered_work_fraction, 1.0);
    assert!(parked.transient.energy.energy_in_j < live.transient.energy.energy_in_j);
}

#[test]
fn extrema_and_work_use_the_observed_mixed_fabric_trajectory() {
    let (t, cfg) = stacked_3d_burst_ai();
    let p = GovernorPolicy {
        warn_c: 30.0,
        target_c: 40.0,
        wdm_park_c: 40.0,
        ..Default::default()
    };
    let mut q = f64::INFINITY;
    let mut phase = f64::INFINITY;
    let mut serial = f64::INFINITY;
    let mut optical = f64::INFINITY;
    let mut work = 0.0;
    let mut requested = 0.0;
    let run = solve_with(&t, &cfg, &p, |step| {
        let time = step.sample.time_s;
        for (i, a) in step.sample.islands.iter().enumerate() {
            q = q.min(a.q);
            let duty = cfg.island_duty[i].scale_at(time);
            requested += duty;
            work += duty * step.frequency[i];
        }
        for (k, link) in step.sample.links.iter().enumerate() {
            let duty = cfg.link_duty[k].scale_at(time);
            requested += duty;
            if !step.parked[k] {
                work += duty * step.credit[k];
            }
            match link.signal {
                Some(Signal::Synchronous { margin_deg, .. }) => phase = phase.min(margin_deg),
                Some(Signal::Serial { margin_db, .. }) => serial = serial.min(margin_db),
                Some(Signal::Optical { margin_db, .. }) => optical = optical.min(margin_db),
                None => assert!(step.parked[k]),
            }
        }
    })
    .unwrap();
    assert_eq!(run.transient.completed_steps, cfg.steps);
    assert_eq!(run.min_clock_q, Some(q));
    assert_eq!(run.min_phase_deg, Some(phase));
    assert_eq!(run.min_serial_db, Some(serial));
    assert_eq!(run.min_optical_db, Some(optical));
    close(run.delivered_work_fraction, work / requested, 1e-13);
}
