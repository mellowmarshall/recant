use recant_sim::spatial_cosim::benchmarks::{planar_2lal_pair, stacked_3d_hybrid_4island};
use recant_sim::spatial_cosim::links::Signal;
use recant_sim::spatial_cosim::solver::RunawayCause;
use recant_sim::spatial_cosim::thermal::ThermalNetwork;
use recant_sim::spatial_cosim::{self, SpatialSimTopology};
use recant_sim::spatial_transient::benchmarks::*;
use recant_sim::spatial_transient::*;

mod schedules;

fn close(a: f64, b: f64, tol: f64) {
    assert!((a - b).abs() < tol, "{a} vs {b} at {tol}");
}

/// Make the required positive clock load smaller than one ulp of the
/// fixed watt. Assert the exact floating-point power at every sample.
fn linear_rc() -> SpatialSimTopology {
    let mut t = planar_2lal_pair();
    t.islands.truncate(1);
    t.links.clear();
    let node = &mut t.islands[0];
    node.capacitance_f = 1e-30;
    node.leak_ref_w = 0.0;
    node.activity = 0.0;
    node.fixed_w = 1.0;
    t
}

#[test]
fn rc_step_matches_discrete_curve_and_first_order_exponential_limit() {
    let t = linear_rc();
    let tau = 0.0002 * 12.0;
    let error = |steps| {
        let cfg = TransientConfig::new(&t, tau / steps as f64, steps);
        let mut k = 0;
        let run = solve_with(&t, &cfg, |s| {
            k += 1;
            assert_eq!(s.islands[0].power_w(), 1.0);
            let discrete = 25.0 + 12.0 * (1.0 - (1.0 + cfg.dt_s / tau).powi(-k));
            close(s.islands[0].junction_c, discrete, 1e-11);
        })
        .unwrap();
        assert_eq!(run.completed_steps, steps);
        let exact = 25.0 + 12.0 * (1.0 - (-1.0_f64).exp());
        exact - run.islands[0].t_final_c
    };
    let (coarse, fine) = (error(64), error(128));
    assert!(fine > 0.0 && (1.97..2.01).contains(&(coarse / fine)));
    let stiff = solve(&t, &TransientConfig::new(&t, 1e4 * tau, 1)).unwrap();
    close(stiff.islands[0].t_final_c, 37.0 - 12.0 / 10001.0, 1e-12);
}

#[test]
fn independent_local_and_integral_balance_at_every_endpoint() {
    for (name, t, cfg) in canonical() {
        let net = ThermalNetwork::new(&t).unwrap();
        let mut prev = cfg.t0_c.clone();
        let (mut input, mut sink, mut count) = (0.0, 0.0, 0);
        let mut worst = 0.0_f64;
        let run = solve_with(&t, &cfg, |s| {
            count += 1;
            assert_eq!(s.time_s, count as f64 * cfg.dt_s);
            let (mut generated, mut rejected, mut stored) = (0.0, 0.0, 0.0);
            for (i, a) in s.islands.iter().enumerate() {
                let delta = cfg.c_th_j_per_k[i] * (a.junction_c - prev[i]);
                let conduction: f64 = net.matrix()[i]
                    .iter()
                    .zip(&s.islands)
                    .map(|(g, b)| g * (b.junction_c - t.config.ambient_c))
                    .sum();
                let heat = (a.active_w + a.leakage_w + a.links_w + a.clock_w) * cfg.dt_s;
                close(heat, delta + conduction * cfg.dt_s, 1e-12);
                if t.islands[i].tier == 0 {
                    rejected +=
                        (a.junction_c - t.config.ambient_c) * t.islands[i].area_mm2 * cfg.dt_s
                            / t.config.sink_k_mm2_per_w;
                }
                generated += heat;
                stored += delta;
                prev[i] = a.junction_c;
            }
            close(generated, rejected + stored, 1e-10);
            close(s.energy.energy_in_j, generated, 1e-15);
            close(s.energy.energy_stored_delta_j, stored, 1e-15);
            close(s.energy.energy_dissipated_sink_j, rejected, 1e-15);
            worst = worst.max(s.energy.error_j());
            input += generated;
            sink += rejected;
        })
        .unwrap();
        assert_eq!(count, run.completed_steps);
        assert!(count > 0);
        assert_eq!(worst, run.max_step_error_j);
        assert!(worst < 1e-10 && run.energy.error_j() < 1e-10);
        let stored = run
            .islands
            .iter()
            .enumerate()
            .map(|(i, a)| cfg.c_th_j_per_k[i] * (a.t_final_c - cfg.t0_c[i]))
            .sum();
        close(input, sink + stored, 1e-10);
        close(input, run.energy.energy_in_j, 1e-13);
        close(sink, run.energy.energy_dissipated_sink_j, 1e-13);
        close(stored, run.energy.energy_stored_delta_j, 1e-13);
        if name == "supercritical_runaway_onset" {
            assert_eq!(run.runaway_cause, Some(RunawayCause::Cutoff));
        } else {
            assert_eq!(run.verdict, TransientVerdict::Pass, "{name}");
            assert_eq!(count, cfg.steps);
        }
    }
}

#[test]
fn unit_load_reproduces_original_step_and_steady_point() {
    let t = stacked_3d_hybrid_4island();
    let steady = spatial_cosim::solve(&t).unwrap().point.unwrap();
    for scale in [1.0, 2.0] {
        let mut cfg = TransientConfig::new(&t, 0.002, 150);
        cfg.t0_c = vec![55.0, 50.0, 48.0, 35.0];
        cfg.c_th_j_per_k.iter_mut().for_each(|c| *c *= scale);
        let first = spatial_cosim::transient_step(&t, &cfg.t0_c, cfg.dt_s / scale)
            .unwrap()
            .point
            .unwrap();
        let run = solve_with(&t, &cfg, |step| {
            if step.time_s == cfg.dt_s {
                for (a, b) in step.islands.iter().zip(&first.islands) {
                    close(a.junction_c, b.junction_c, 1e-10);
                    close(a.links_w, b.links_w, 1e-12);
                }
                assert!(step.energy.energy_stored_delta_j < 0.0);
            }
        })
        .unwrap();
        assert_eq!(run.completed_steps, cfg.steps);
        for (a, b) in run.islands.iter().zip(&steady.islands) {
            close(a.t_final_c, b.junction_c, 1e-4);
            assert!(a.delta_t_c.is_none());
        }
    }
}

#[test]
fn larger_capacity_reduces_rise_and_settled_ripple() {
    let (t, mut cfg) = photonic_wdm_burst();
    let measure = |cfg: &TransientConfig| {
        let mut first = 0.0;
        let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
        let run = solve_with(&t, cfg, |s| {
            let temp = s.islands[1].junction_c;
            if s.time_s == cfg.dt_s {
                first = temp;
            }
            if s.time_s >= (cfg.steps - 40) as f64 * cfg.dt_s {
                lo = lo.min(temp);
                hi = hi.max(temp);
            }
        })
        .unwrap();
        let a = &run.islands[1];
        close(a.delta_t_c.unwrap(), hi - lo, 1e-12);
        assert!(a.t_max_c - a.t_min_c > hi - lo);
        (first, hi - lo)
    };
    let (rise, ripple) = measure(&cfg);
    cfg.c_th_j_per_k[1] *= 2.0;
    let (slow, smaller) = measure(&cfg);
    assert!(slow < rise && slow > 25.0);
    assert!(smaller < ripple && smaller > 0.0);
}

#[test]
fn stronger_hybrid_bond_cools_upper_tier_and_delays_cutoff() {
    let (mut stack, mut cfg) = stacked_3d_burst_ai();
    cfg.steps = 64;
    let weak = solve(&stack, &cfg).unwrap();
    stack.links[0].tsvs *= 16;
    let strong = solve(&stack, &cfg).unwrap();
    assert!(strong.islands[2].t_max_c < weak.islands[2].t_max_c);
    let (mut hot, cfg) = supercritical_runaway_onset();
    assert!(spatial_cosim::solve(&hot).unwrap().point.is_none());
    let onset = |topology: &SpatialSimTopology| {
        let mut previous = 25.0;
        let run = solve_with(topology, &cfg, |s| {
            assert!(previous < cfg.t_runaway_c);
            previous = s.islands[1].junction_c;
        })
        .unwrap();
        assert!(previous >= cfg.t_runaway_c);
        assert_eq!(run.runaway_cause, Some(RunawayCause::Cutoff));
        let time = run.t_runaway_ms().unwrap();
        close(time, run.completed_steps as f64 * 0.002, 1e-12);
        time
    };
    let baseline = onset(&hot);
    close(baseline, 6.808, 1e-12);
    hot.links[0].tsvs *= 16;
    assert!(onset(&hot) > baseline);
}

#[test]
fn cutoff_includes_crossing_but_excludes_unresolved_steps() {
    let mut t = linear_rc();
    let mut cfg = TransientConfig::new(&t, 0.0024, 10);
    cfg.t_runaway_c = 34.0;
    let run = solve(&t, &cfg).unwrap();
    assert_eq!(run.completed_steps, 2);
    assert_eq!(
        run.verdict,
        TransientVerdict::ThermalRunaway { onset_ms: 4.8 }
    );
    assert_eq!(run.islands[0].t_final_c, 34.0);
    cfg.t0_c[0] = 34.0;
    assert_eq!(solve(&t, &cfg).unwrap().t_runaway_ms(), Some(0.0));
    cfg.t0_c[0] = 25.0;
    cfg.max_iters = 1;
    let unresolved = solve(&t, &cfg).unwrap();
    assert_eq!(unresolved.runaway_cause, Some(RunawayCause::IterationLimit));
    assert_eq!(unresolved.completed_steps, 0);
    assert_eq!(unresolved.energy.energy_in_j, 0.0);
    cfg.max_iters = 20;
    t.islands[0].leak_ref_w = 10.0;
    let unstable = solve(&t, &cfg).unwrap();
    assert_eq!(unstable.runaway_cause, Some(RunawayCause::Divergence));
    assert_eq!(unstable.completed_steps, 0);
    assert_eq!(unstable.islands[0].t_final_c, 25.0);
}

#[test]
fn damping_recovers_a_hot_initial_state_near_the_fold() {
    let mut t = linear_rc();
    t.islands[0].leak_ref_w = 0.1;
    t.islands[0].t_max_c = None;
    let mut cfg = TransientConfig::new(&t, 0.01, 1);
    cfg.t0_c[0] = 131.0;
    let r = solve(&t, &cfg).unwrap();
    let temp = r.islands[0].t_final_c;
    assert_eq!(r.verdict, TransientVerdict::Pass);
    assert!((25.0..131.0).contains(&temp));
    let generated = 1.0 + 0.1 * ((temp - 25.0) / 22.0).exp2();
    close(
        generated,
        (temp - 25.0) / 12.0 + 0.02 * (temp - 131.0),
        1e-12,
    );
}

#[test]
fn planar_tail_advances_below_the_newton_tolerance() {
    let (t, mut cfg) = planar_2lal_step();
    cfg.steps = 700;
    let steady = spatial_cosim::solve(&t).unwrap().point.unwrap();
    let mut previous = cfg.t0_c.clone();
    let run = solve_with(&t, &cfg, |step| {
        assert!(step.iterations > 1);
        assert!(step.energy.error_j() < 1e-10 * step.energy.energy_in_j);
        for (last, a) in previous.iter_mut().zip(&step.islands) {
            assert!(a.junction_c > *last, "step at {} s", step.time_s);
            *last = a.junction_c;
        }
    })
    .unwrap();
    assert_eq!(run.verdict, TransientVerdict::Pass);
    assert_eq!(run.completed_steps, cfg.steps);
    assert!(run.energy.error_j() < 1e-10 * run.energy.energy_in_j);
    for (a, b) in run.islands.iter().zip(steady.islands) {
        close(a.t_final_c, b.junction_c, 2e-12);
    }
}

#[test]
fn picosecond_retention_steps_conserve_heat_and_accumulate_rise() {
    let mut t = linear_rc();
    t.islands[0].fixed_w = 1e-5;
    let cfg = TransientConfig::new(&t, 1e-11, 1000);
    assert_eq!(cfg.tol_k, 1e-12);
    let mut previous = cfg.t0_c[0];
    let run = solve_with(&t, &cfg, |step| {
        let temp = step.islands[0].junction_c;
        assert!(temp > previous && temp - previous < cfg.tol_k);
        previous = temp;
        let e = step.energy;
        close(e.energy_in_j, 1e-16, 1e-30);
        assert!(e.energy_stored_delta_j > 0.0);
        assert!(e.error_j() < 1e-10 * e.energy_in_j);
    })
    .unwrap();
    assert_eq!(run.verdict, TransientVerdict::Pass);
    assert_eq!(run.completed_steps, cfg.steps);
    let exponent = -(cfg.steps as f64) * (cfg.dt_s / 0.0024).ln_1p();
    let rise = -12.0 * 1e-5 * exponent.exp_m1();
    close(run.islands[0].t_final_c, 25.0 + rise, 4e-15);
    close(run.energy.energy_stored_delta_j, 0.0002 * rise, 1e-23);
    close(run.energy.energy_in_j, 1e-13, 1e-27);
    assert!(run.energy.error_j() < 1e-10 * run.energy.energy_in_j);
}

#[test]
fn loose_temperature_tolerance_still_requires_relative_heat_balance() {
    let mut t = linear_rc();
    t.islands[0].leak_ref_w = 0.1;
    let mut cfg = TransientConfig::new(&t, 1e-6, 4);
    cfg.tol_k = 1e-6;
    let run = solve_with(&t, &cfg, |s| {
        assert!(s.energy.error_j() < 1e-10 * s.energy.energy_in_j);
    })
    .unwrap();
    assert_eq!(run.completed_steps, cfg.steps);
    assert!(run.energy.error_j() < 1e-10 * run.energy.energy_in_j);
}

#[test]
fn picard_cools_a_hot_start_to_the_stable_implicit_root() {
    let mut t = linear_rc();
    t.islands[0].leak_ref_w = 0.1;
    t.islands[0].t_max_c = None;
    let mut cfg = TransientConfig::new(&t, 0.01, 1);
    cfg.t0_c[0] = 136.0;
    let reference = spatial_cosim::transient_step(&t, &cfg.t0_c, cfg.dt_s).unwrap();
    assert_eq!(reference.verdict, spatial_cosim::SignoffVerdict::Pass);
    let run = solve(&t, &cfg).unwrap();
    assert_eq!(run.verdict, TransientVerdict::Pass);
    assert_eq!(run.completed_steps, 1);
    assert!(run.energy.energy_stored_delta_j < 0.0);
    close(
        run.islands[0].t_final_c,
        reference.point.unwrap().islands[0].junction_c,
        1e-10,
    );
}

#[test]
fn indefinite_equilibrium_never_passes_signoff() {
    let mut t = linear_rc();
    t.islands[0].leak_ref_w = 0.5625;
    let mut cfg = TransientConfig::new(&t, 0.01, 1);
    cfg.t0_c[0] = 91.0;
    let run = solve_with(&t, &cfg, |_| panic!("unstable root accepted")).unwrap();
    assert_eq!(run.runaway_cause, Some(RunawayCause::Divergence));
    assert_eq!(run.completed_steps, 0);
}

#[test]
fn opposing_island_heat_flows_balance_before_cancellation() {
    let mut t = planar_2lal_pair();
    t.links.clear();
    for island in &mut t.islands {
        island.capacitance_f = 1e-30;
        island.leak_ref_w = 0.0;
        island.activity = 0.0;
    }
    let mut cfg = TransientConfig::new(&t, 0.001, 8);
    cfg.t0_c = vec![45.0, 5.0];
    let mut previous = cfg.t0_c.clone();
    let mut cumulative = 0.0;
    let run = solve_with(&t, &cfg, |s| {
        let mut scale = 0.0;
        for (i, a) in s.islands.iter().enumerate() {
            let stored = cfg.c_th_j_per_k[i] * (a.junction_c - previous[i]);
            assert!(if i == 0 { stored < 0.0 } else { stored > 0.0 });
            scale += stored.abs();
            previous[i] = a.junction_c;
        }
        assert!(s.energy.error_j() <= 1e-10 * scale);
        assert!(s.energy.energy_stored_delta_j.abs() <= 1e-10 * scale);
        cumulative += scale;
    })
    .unwrap();
    assert_eq!(run.completed_steps, cfg.steps);
    assert!(run.energy.error_j() <= 1e-10 * cumulative);
}

#[test]
fn clock_q_signoff_checks_initial_and_accepted_temperatures() {
    let mut t = linear_rc();
    let mut cfg = TransientConfig::new(&t, 0.01, 1);
    t.config.min_q = 1000.0;
    assert_eq!(
        solve(&t, &cfg).unwrap().verdict,
        TransientVerdict::ClockQViolation
    );
    t.config.min_q = 135.0;
    cfg.t0_c[0] = 80.0;
    let initial = solve_with(&t, &cfg, |s| assert!(s.islands[0].q > t.config.min_q)).unwrap();
    assert_eq!(initial.verdict, TransientVerdict::ClockQViolation);
    cfg.t0_c[0] = 25.0;
    t.config.min_q = 148.0;
    let endpoint = solve_with(&t, &cfg, |s| assert!(s.islands[0].q < t.config.min_q)).unwrap();
    assert_eq!(endpoint.verdict, TransientVerdict::ClockQViolation);
    t.islands[0].t_max_c = Some(30.0);
    assert_eq!(
        solve(&t, &cfg).unwrap().verdict,
        TransientVerdict::ThermalCapViolation
    );
}
