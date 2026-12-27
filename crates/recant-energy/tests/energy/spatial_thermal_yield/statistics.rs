use super::*;

#[test]
fn shifted_net_and_correlated_innovations() {
    let mut seen = [[false; 256]; 10];
    for (a, b) in pairs().take(256) {
        assert!(a.iter().zip(b).all(|(&x, y)| x != y));
        for (i, x) in a.into_iter().chain(b).enumerate() {
            assert!((0.0..1.0).contains(&x) && x != 0.0 && x != 0.5);
            let slot = &mut seen[i][(x * 256.0) as usize];
            assert!(!*slot);
            *slot = true;
        }
    }
    let mut space = Space::default();
    let u = [0.0, 1.0, 0.5, 0.5, 1.0];
    let c = space.draw(u).unwrap();
    close(c.t_amb_c, 20.0);
    close(c.leakage_scale, 2.5);
    close(c.clock_loss_scale, 1.09);
    close(c.optical_loss_scale, 1.05);
    close(c.hybrid_via_scale, 1.3);
    space.hi.t_amb_c = space.lo.t_amb_c;
    space.hi.leakage_scale = space.lo.leakage_scale;
    let fixed = space.draw(u).unwrap();
    close(fixed.clock_loss_scale, 1.05);
    close(fixed.optical_loss_scale, 1.10);
    assert_eq!(space.draw([1.0, 0.0, 0.5, 0.5, 1.0]).unwrap(), fixed);
}

#[test]
fn analytic_first_total_and_interaction_effects() {
    let main = [1.0, 4.0, 9.0, 0.0, 0.0];
    let total = [1.0, 4.0, 9.0, 3.0, 3.0];
    let effects = estimate(32_768, |[a, b, c, d, e]| {
        1e-80 * (3.0 + a + 2.0 * b - 3.0 * c + 6.0 * (d - 0.5) * (e - 0.5))
    })
    .unwrap();
    for (i, s) in effects.iter().enumerate() {
        assert!((s.s_i - main[i] / 17.0).abs() < 0.001, "{i} {s:?}");
        assert!((s.s_ti - total[i] / 17.0).abs() < 0.001, "{i} {s:?}");
    }
    assert_eq!(estimate(1, |_| 42.0).unwrap(), [Sensitivity::default(); 5]);
    assert!(estimate(1, |_| f64::INFINITY).is_err());
    assert!(estimate(0, |_| 1.0).is_err());
}

fn quantile(mut xs: Vec<f64>, q: f64) -> f64 {
    xs.sort_by(f64::total_cmp);
    let rank = (xs.len() - 1) as f64 * q;
    (1.0 - rank.fract()) * xs[rank.floor() as usize] + rank.fract() * xs[rank.ceil() as usize]
}

#[test]
fn primary_rates_conserve_probability_and_witness_replays() {
    let config = plan(64);
    let cases = [
        ("planar_2lal_pair", planar_2lal_pair()),
        ("stacked_3d_hybrid_4island", stacked_3d_hybrid_4island()),
        ("photonic_wdm_spine", photonic_wdm_spine()),
        (
            "stressed_3d_near_bifurcation",
            stressed_3d_near_bifurcation(),
        ),
    ];
    let suite = spatial_thermal_yield_suite(config).unwrap();
    assert_eq!(suite.len(), cases.len());
    for ((name, base), report) in cases.into_iter().zip(&suite) {
        assert_eq!(report.name, name);
        assert_eq!(report.draws.len(), config.samples);
        let mut counts = [0; 4];
        for (d, (a, _)) in report.draws.iter().zip(pairs()) {
            assert_eq!(d.corner, config.space.draw(a).unwrap());
            let sim = solve(&d.corner.perturb(&base).unwrap()).unwrap();
            let (outcome, index) = match sim.verdict {
                SignoffVerdict::Pass => (Outcome::Pass, 0),
                SignoffVerdict::Fail(v) => {
                    assert_eq!(v, d.violations);
                    if v.iter().any(|x| matches!(x, Violation::ThermalRunaway(_))) {
                        (Outcome::ThermalRunaway, 1)
                    } else if v.iter().any(|x| matches!(x, Violation::Junction(_))) {
                        (Outcome::ThermalCapViolation, 2)
                    } else {
                        (Outcome::LinkMarginViolation, 3)
                    }
                }
            };
            assert_eq!(d.outcome, outcome);
            counts[index] += 1;
            assert!(d.decoupled_w > 0.0);
            assert_eq!(
                d.solved.map(|p| p.coupled_w),
                sim.point.map(|p| p.power_w())
            );
            if let Some(p) = d.solved {
                assert!(p.coupled_w >= d.decoupled_w);
                assert!(p.peak_c > d.corner.t_amb_c);
            } else {
                assert!(d.amplification().is_none());
            }
        }
        let r = report.rates;
        let primary = [
            r.yield_pct,
            r.runaway_pct,
            r.thermal_cap_pct,
            r.link_margin_pct,
        ];
        close(primary.iter().sum(), 100.0);
        assert_eq!(
            primary,
            counts.map(|n| 100.0 * f64::from(n) / config.samples as f64)
        );
        let d = report.distribution.unwrap();
        let peaks: Vec<_> = report
            .draws
            .iter()
            .filter_map(|d| Some(d.solved?.peak_c))
            .collect();
        let ratios: Vec<_> = report
            .draws
            .iter()
            .filter_map(Draw::amplification)
            .collect();
        assert_eq!(d.converged, peaks.len());
        assert!(d.p05_c <= d.p50_c && d.p50_c <= d.p95_c && d.p95_c <= d.worst_c);
        close(d.mean_c, peaks.iter().sum::<f64>() / d.converged as f64);
        close(d.p05_c, quantile(peaks.clone(), 0.05));
        close(d.p50_c, quantile(peaks.clone(), 0.5));
        close(d.p95_c, quantile(peaks.clone(), 0.95));
        close(d.worst_c, quantile(peaks, 1.0));
        let witness = evaluate(&base, d.worst_corner).unwrap();
        assert_eq!(witness.solved.unwrap().peak_c, d.worst_c);
        close(
            d.mean_amplification,
            ratios.iter().sum::<f64>() / d.converged as f64,
        );
        close(d.p95_amplification, quantile(ratios, 0.95));
        if name == "stressed_3d_near_bifurcation" {
            assert!(primary.iter().all(|&pct| pct > 0.0 && pct < 100.0));
            assert!(report.pass_indices[0].s_ti > 0.1);
            assert!(report.pass_indices[1].s_ti > 0.1);
            assert!(report.pass_indices[3].s_ti > 0.1);
        } else {
            assert_eq!(r.yield_pct, 100.0);
            assert_eq!(report.pass_indices, [Sensitivity::default(); 5]);
            assert!(report.peak_indices[0].s_ti > 0.9);
        }
    }
}

#[test]
fn mixed_rows_resolve_censored_peak_and_binary_pass() {
    let config = plan(64);
    let mut base = planar_2lal_pair();
    base.config.t_runaway_c = 60.0;
    base.islands[0].t_max_c = Some(47.0);
    let report = analyze_yield("cutoff", &base, config).unwrap();
    let replay = |u| {
        let t = config.space.draw(u).unwrap().perturb(&base).unwrap();
        solve(&t).unwrap()
    };
    let peak = estimate(config.samples, |u| {
        replay(u).point.map_or(60.0, |p| {
            p.islands
                .iter()
                .map(|i| i.junction_c)
                .reduce(f64::max)
                .unwrap()
        })
    })
    .unwrap();
    let pass = estimate(config.samples, |u| {
        f64::from(replay(u).verdict == SignoffVerdict::Pass)
    })
    .unwrap();
    let headroom = estimate(config.samples, |u| {
        replay(u)
            .point
            .map_or(0.0, |p| (47.0 - p.islands[0].junction_c).max(0.0))
    })
    .unwrap();
    assert_eq!(report.headroom_indices, headroom);
    assert_eq!(report.peak_indices, peak);
    assert_eq!(report.pass_indices, pass);
    assert!(report.rates.runaway_pct > 0.0 && report.rates.thermal_cap_pct > 0.0);
}

#[test]
fn all_runaway_and_frozen_spaces_have_defined_reports() {
    let c = Corner::default();
    let frozen = YieldConfig {
        samples: 4,
        space: Space { lo: c, hi: c },
    };
    let mut base = planar_2lal_pair();
    let stable = analyze_yield("frozen", &base, frozen).unwrap();
    assert_eq!(stable.peak_indices, [Sensitivity::default(); 5]);
    assert_eq!(stable.distribution.unwrap().worst_corner, c);
    base.config.max_iters = 1;
    let r = analyze_yield("iteration limit", &base, frozen).unwrap();
    assert_eq!(r.rates.runaway_pct, 100.0);
    assert_eq!(r.pass_indices, [Sensitivity::default(); 5]);
    assert_eq!(r.peak_indices, [Sensitivity::default(); 5]);
    assert!(r.distribution.is_none());
    let json = render_json(std::slice::from_ref(&r)).unwrap();
    assert!(json.contains(r#""distribution":null"#));
    assert_eq!(json.matches(r#""solved":null"#).count(), 4);
    assert_eq!(
        json.matches(r#""violations":["iteration_limit"]"#).count(),
        4
    );
    assert!(
        render_markdown(&[r])
            .unwrap()
            .contains("No converged draws")
    );
}

#[test]
fn tagged_reports_replay_byte_exactly() {
    let run = || spatial_thermal_yield_suite(plan(8)).unwrap();
    let a = run();
    let b = run();
    let json = render_json(&a).unwrap();
    let md = render_markdown(&a).unwrap();
    assert_eq!(json.as_bytes(), render_json(&b).unwrap().as_bytes());
    assert_eq!(md.as_bytes(), render_markdown(&b).unwrap().as_bytes());
    assert!(json.contains(r#""calibrated":false,"provenance_tag":"[I] UNCALIBRATED""#));
    assert_eq!(json.matches(r#""outcome":"#).count(), 32);
    assert_eq!(json.matches(r#""s_ti":"#).count(), 60);
    assert_eq!(json.matches(r#""s_i":"#).count(), 60);
    assert_eq!(md.matches("— [I] UNCALIBRATED\n\n|").count(), 16);
    assert!(md.contains("cutoff to runaway"));
}

#[test]
fn reject_nonfinite_reports_and_canonicalize_zero_and_labels() {
    let mut r = analyze_yield("x|<>&\n\t\\\"\0\u{2028}", &planar_2lal_pair(), plan(4)).unwrap();
    let encode = |r: &recant_energy::spatial_thermal_yield::YieldReport| {
        (
            render_json(std::slice::from_ref(r)),
            render_markdown(std::slice::from_ref(r)),
        )
    };
    let (json, md) = encode(&r);
    assert!(
        json.as_ref()
            .unwrap()
            .contains(r#""x|<>&\u000a\u0009\\\"\u0000\u2028""#)
    );
    assert!(
        md.as_ref()
            .unwrap()
            .contains(r#"x&#124;&#60;&#62;&#38;\u000a\u0009&#92;"\u0000\u2028"#)
    );
    r.pass_indices[0].s_i = -0.0;
    assert_eq!(encode(&r), (json, md));
    for i in 0..10 {
        let mut bad = r.clone();
        match i {
            0 => bad.distribution.as_mut().unwrap().mean_c = f64::INFINITY,
            1 => bad.peak_indices[1].s_ti = f64::NAN,
            2 => bad.draws[0].decoupled_w = 0.0,
            3 => bad.draws[0].solved.as_mut().unwrap().coupled_w = f64::NAN,
            4 => bad.distribution.as_mut().unwrap().p05_c = 1e6,
            5 => bad.rates.yield_pct = 99.0,
            6 => bad.cutoff_c = f64::NEG_INFINITY,
            7 => bad.draws[0].corner.clock_loss_scale = f64::NAN,
            8 => bad.headroom_indices[1].s_i = f64::INFINITY,
            _ => bad.pass_indices[0].s_i = f64::INFINITY,
        }
        let (json, md) = encode(&bad);
        assert!(json.is_err() && md.is_err(), "{i}");
    }
}
