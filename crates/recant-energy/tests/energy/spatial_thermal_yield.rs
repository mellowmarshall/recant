use recant_energy::spatial_thermal_yield::{
    Draw, Outcome, YieldConfig, analyze_yield, evaluate, render_json, render_markdown,
    sobol::{Sensitivity, estimate, pairs},
    space::{Corner, Space},
    spatial_thermal_yield_suite, stressed_3d_near_bifurcation,
};
use recant_sim::spatial_cosim::{
    SignoffVerdict, SpatialSimTopology, Violation,
    benchmarks::{photonic_wdm_spine, planar_2lal_pair, stacked_3d_hybrid_4island},
    solve,
};

mod statistics;

fn plan(samples: usize) -> YieldConfig {
    YieldConfig {
        samples,
        ..Default::default()
    }
}

fn close(x: f64, y: f64) {
    assert!((x - y).abs() < 1e-12, "{x} vs {y}");
}

#[test]
fn physical_axes_reach_the_solver_without_changing_traffic() {
    let base = stacked_3d_hybrid_4island();
    assert_eq!(Corner::default().perturb(&base).unwrap(), base);
    let c = Space::default().hi;
    let hot = c.perturb(&base).unwrap();
    assert_eq!(hot.config.ambient_c, 65.0);
    assert_eq!(hot.config.t_ref_c, 25.0);
    for (a, b) in base.islands.iter().zip(&hot.islands) {
        assert_eq!(a.leak_ref_w * 2.5, b.leak_ref_w);
        assert_eq!(a.capacitance_f * 1.25, b.capacitance_f);
        assert_eq!(a.frequency_hz, b.frequency_hz);
        close(b.fixed_w - a.fixed_w, if a.id == 40 { 0.028 } else { 0.0 });
    }
    for (a, b) in base.links.iter().zip(&hot.links) {
        assert_eq!(a.bit_rate(), b.bit_rate());
    }
    assert_eq!((hot.links[0].tsvs, hot.links[0].cu_bumps), (42, 83));
    let wdm = &hot.links[3];
    assert_eq!((wdm.length_um, wdm.bends, wdm.crossings), (3375.0, 8, 5));
    let point = solve(&hot).unwrap().point.unwrap();
    let obs = evaluate(&base, c).unwrap().solved.unwrap();
    assert_eq!(point.power_w(), obs.coupled_w);
    assert_eq!(
        point.islands.iter().map(|p| p.junction_c).reduce(f64::max),
        Some(obs.peak_c)
    );
}

#[test]
fn isothermal_reference_matches_single_island_ledger() {
    let mut base = planar_2lal_pair();
    base.links.clear();
    base.islands.truncate(1);
    let c = Corner {
        t_amb_c: 47.0,
        leakage_scale: 1.5,
        ..Default::default()
    };
    let draw = evaluate(&base, c).unwrap();
    let copper = 1.0 + 0.00393 * 22.0;
    let q = recant_sim::delivery::loaded_q(150.0 / copper, 1e9, 0.00025 * copper, 1e-9);
    let expected = 0.64 * (1.0 - (-std::f64::consts::TAU / q).exp() + 0.25) + 0.02 * 1.5 * 2.0;
    close(draw.decoupled_w, expected);
    assert!(draw.solved.unwrap().coupled_w > expected);
    close(
        draw.amplification().unwrap(),
        draw.solved.unwrap().coupled_w / expected,
    );
}

#[test]
fn hotter_or_leakier_corners_raise_temperature_and_reduce_yield() {
    let base = stressed_3d_near_bifurcation();
    for axis in [0, 1] {
        let vary = |end: Corner| {
            let mut config = plan(16);
            let mut lo = config.space.lo.values();
            let mut hi = config.space.hi.values();
            lo[axis] = end.values()[axis];
            hi[axis] = lo[axis];
            config.space = Space {
                lo: Corner::from_values(lo),
                hi: Corner::from_values(hi),
            };
            analyze_yield("stress", &base, config).unwrap()
        };
        let low = vary(Space::default().lo);
        let high = vary(Space::default().hi);
        assert!(low.rates.yield_pct > high.rates.yield_pct);
        let mut compared = 0;
        for (a, b) in low.draws.iter().zip(high.draws) {
            if b.outcome == Outcome::Pass {
                assert_eq!(a.outcome, Outcome::Pass);
            }
            if let Some(hot) = b.solved {
                assert!(hot.peak_c > a.solved.unwrap().peak_c);
                compared += 1;
            }
        }
        assert!(compared > 0);
    }
}

#[test]
fn vertical_copper_cools_each_upper_junction() {
    for base in [stacked_3d_hybrid_4island(), stressed_3d_near_bifurcation()] {
        let trial = |hybrid_via_scale| {
            let c = Corner {
                hybrid_via_scale,
                ..Default::default()
            };
            let t = c.perturb(&base).unwrap();
            let g = t.links[0].bond_conductance_w_per_k();
            (g, solve(&t).unwrap().point.unwrap())
        };
        let (low_g, hot) = trial(0.70);
        let (high_g, cool) = trial(1.30);
        assert!(high_g > low_g);
        for i in [2, 3] {
            assert_eq!(base.islands[i].tier, 1);
            assert!(cool.islands[i].junction_c < hot.islands[i].junction_c);
        }
    }
}

#[test]
fn optical_loss_increases_pump_heat_and_consumes_margin() {
    for base in [photonic_wdm_spine(), stressed_3d_near_bifurcation()] {
        let trial = |optical_loss_scale| {
            let c = Corner {
                optical_loss_scale,
                ..Default::default()
            };
            evaluate(&base, c).unwrap().solved.unwrap()
        };
        let (low, high) = (trial(0.85), trial(1.35));
        assert!(low.optical_w < high.optical_w);
        assert!(low.optical_margin_db.unwrap() > high.optical_margin_db.unwrap());
        assert!(low.coupled_w < high.coupled_w);
        assert!(low.peak_c < high.peak_c);
    }
}

#[test]
fn all_margin_types_and_concurrent_caps_are_counted_once() {
    let mut stack = stacked_3d_hybrid_4island();
    stack.config.min_snr_db = 100.0;
    stack.config.max_skew_deg = 0.01;
    stack.config.min_q = 1000.0;
    stack.links[3].length_um = 80_000.0;
    for capped in [false, true] {
        if capped {
            for island in &mut stack.islands {
                island.t_max_c = Some(20.0);
            }
        }
        let r = analyze_yield("overlap", &stack, plan(2)).unwrap().rates;
        assert_eq!(r.yield_pct, 0.0);
        assert_eq!(r.runaway_pct, 0.0);
        assert_eq!(r.thermal_cap_pct, if capped { 100.0 } else { 0.0 });
        assert_eq!(r.link_margin_pct, if capped { 0.0 } else { 100.0 });
        assert_eq!(r.any_link_margin_pct, 100.0);
        assert_eq!(r.clock_q_pct, 100.0);
        assert_eq!(r.phase_pct, 100.0);
        assert_eq!(r.serdes_ber_pct, 100.0);
        assert_eq!(r.optical_budget_pct, 100.0);
    }
}

#[test]
fn reject_bad_axes_draws_and_topologies_before_sampling() {
    let base = planar_2lal_pair();
    for samples in [0, 65_537, usize::MAX] {
        assert!(analyze_yield("bad", &base, plan(samples)).is_err());
    }
    for i in 0..5 {
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 0.0, -1.0] {
            let mut values = Corner::default().values();
            values[i] = bad;
            let c = Corner::from_values(values);
            assert!(evaluate(&base, c).is_err());
            for hi in [true, false] {
                let mut config = plan(1);
                if hi {
                    config.space.hi = c;
                } else {
                    config.space.lo = c;
                }
                assert!(analyze_yield("bad", &base, config).is_err());
            }
        }
        let mut lo = Corner::default().values();
        lo[i] = Space::default().hi.values()[i];
        let inverted = Space {
            lo: Corner::from_values(lo),
            hi: Corner::default(),
        };
        assert!(inverted.validate().is_err());
        for bad in [-0.1, 1.1, f64::NAN] {
            let mut u = [0.5; 5];
            u[i] = bad;
            assert!(Space::default().draw(u).is_err());
        }
    }
    let mut ungrounded = stacked_3d_hybrid_4island();
    ungrounded.islands[3].tier = 4;
    let mut bad_ambient = base.clone();
    bad_ambient.config.ambient_c = f64::NAN;
    for invalid in [SpatialSimTopology::default(), ungrounded, bad_ambient] {
        assert!(analyze_yield("bad", &invalid, plan(1)).is_err());
        assert!(evaluate(&invalid, Corner::default()).is_err());
        assert!(Corner::default().perturb(&invalid).is_err());
    }
    let mut overflow = stacked_3d_hybrid_4island();
    overflow.links[0].tsvs = u32::MAX;
    assert!(Space::default().hi.perturb(&overflow).is_err());
}
