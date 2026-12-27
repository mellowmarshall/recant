#![doc = "Edition 2028 spatial PVT end-to-end signoff checks."]

use recant_energy::adiabatic::Calibration;
use recant_energy::dvfs::STAGE2_ANCHOR_TEMP_K;
use recant_energy::spatial_pvt::{
    Driver, Fabric, MAX_CORNERS, MAX_SAMPLES, MAX_SCENARIOS,
    ProcessCorner::{Ff, Ss, Tt},
    PvtConfig, PvtError, PvtPoint,
    PvtSignoffVerdict::{Fail, Pass, Warn},
    Report, Statistics, Variation, canonical_suite, evaluate_corner, evaluate_corners, render_json,
    render_markdown, run_monte_carlo, run_suite,
};
use recant_energy::spatial_reliability::cryo::regime;
use recant_energy::spatial_yield::sobol;
use recant_sim::presets_tgate::WIRE_MEDIAN_OHM;

fn near(actual: f64, expected: f64) {
    assert!(
        (actual - expected).abs() <= 1e-11 * expected.abs(),
        "{actual} vs {expected}"
    );
}

fn loose(fabric: Fabric) -> PvtConfig {
    let mut c = PvtConfig::for_fabric(fabric);
    c.margins.energy_fj_per_bit = 1e4;
    c.margins.delay_ps = 1e4;
    c.margins.leakage_mw = 1.0;
    c.margins.temp_k = 420.0;
    c
}

#[test]
fn all_108_corners_obey_process_supply_and_temperature_ordering() {
    let report = canonical_suite().unwrap();
    assert_eq!(report.len(), 4);
    for f in Fabric::ALL {
        let s = &report[f.key()];
        let rows = &s.grid.corners;
        assert_eq!(s.config.fabric, f);
        assert_eq!(rows.len(), 27);
        for (i, r) in rows.iter().enumerate() {
            let p = r.point;
            assert_eq!(p.process, [Ss, Tt, Ff][i / 9]);
            assert_eq!(p.vdd_scale, [0.9, 1.0, 1.1][i / 3 % 3]);
            assert_eq!(p.temp_k, [77.0, 300.0, 358.0][i % 3]);
            assert_eq!(r.thermal_margin_k, 398.0 - p.temp_k);
            assert!((0.0..1.0).contains(&r.eta_recovery));
            assert_eq!(
                r.eta_recovery > 0.0,
                matches!(f, Fabric::Wire | Fabric::HybridBond)
            );
            assert_eq!(r.optical_fj_per_bit > 0.0, f == Fabric::Wdm);
            near(
                r.energy_fj_per_bit,
                r.switching_fj_per_bit * (1.0 - r.eta_recovery)
                    + r.optical_fj_per_bit
                    + r.leakage_mw * r.delay_ps,
            );
            if i >= 9 {
                let slower = rows[i - 9];
                assert!(slower.delay_ps > r.delay_ps);
                assert!(slower.metal_r_scale > r.metal_r_scale);
                assert!(slower.leakage_mw < r.leakage_mw);
                assert!(slower.switching_fj_per_bit < r.switching_fj_per_bit);
            }
            if i / 3 % 3 > 0 {
                let lower = rows[i - 3];
                near(
                    r.switching_fj_per_bit / lower.switching_fj_per_bit,
                    (p.vdd_scale / lower.point.vdd_scale).powi(2),
                );
                assert!(lower.energy_fj_per_bit < r.energy_fj_per_bit);
                assert!(lower.delay_ps > r.delay_ps);
                assert!(lower.leakage_mw < r.leakage_mw);
                if r.eta_recovery > 0.0 {
                    assert!(lower.eta_recovery < r.eta_recovery);
                }
            }
            if i % 3 > 0 {
                let colder = rows[i - 1];
                assert!(colder.leakage_mw < r.leakage_mw);
                assert!(colder.metal_r_scale < r.metal_r_scale);
                assert!(colder.delay_ps < r.delay_ps);
            }
        }
    }
}

#[test]
fn live_spatial_prices_and_reliability_regimes_anchor_the_ledger() {
    let p = PvtPoint {
        temp_k: STAGE2_ANCHOR_TEMP_K,
        ..PvtPoint::default()
    };
    for (f, switch, delay) in [
        (Fabric::Wire, 10.0, 20.0),
        (Fabric::HybridBond, 11.0, 15.0),
        (Fabric::SerDes, 501.0, 526.0),
        (Fabric::Wdm, 80.0, 245.0),
    ] {
        let c = loose(f);
        let r = evaluate_corner(&c, p).unwrap();
        near(r.switching_fj_per_bit, switch);
        near(r.delay_ps, delay);
        near(r.leakage_mw, 2e3 * Calibration::asap7().leakage_w);
        if matches!(f, Fabric::Wire | Fabric::HybridBond) {
            near(
                r.eta_recovery,
                1.0 - 2.0 * delay / 1e4 - std::f64::consts::PI / 480.0,
            );
        }
        for temp_k in [77.0, 300.0, 358.0] {
            let reference = regime(temp_k).unwrap();
            let at = evaluate_corner(&c, PvtPoint { temp_k, ..p }).unwrap();
            near(at.metal_r_scale, reference.copper_ohm / WIRE_MEDIAN_OHM);
            near(at.leakage_mw, 2e3 * reference.leakage_w);
            if f == Fabric::Wdm {
                near(r.optical_fj_per_bit, 40.0);
                near(
                    at.optical_fj_per_bit,
                    40.0 + 0.002 * (temp_k - p.temp_k).abs() * 145.0 / 32.0,
                );
            }
        }
    }
}

#[test]
fn extrema_replay_and_ties_keep_the_first_witness() {
    for s in canonical_suite().unwrap().values() {
        let g = &s.grid;
        let rows = &g.corners;
        let mut fastest = f64::INFINITY;
        for r in rows {
            assert!(rows[g.worst_energy].energy_fj_per_bit >= r.energy_fj_per_bit);
            assert!(rows[g.worst_delay].delay_ps >= r.delay_ps);
            assert!(rows[g.worst_leakage].leakage_mw >= r.leakage_mw);
            assert!(rows[g.worst_recovery].eta_recovery <= r.eta_recovery);
            assert!(rows[g.worst_thermal].thermal_margin_k <= r.thermal_margin_k);
            fastest = fastest.min(r.delay_ps);
        }
        assert_eq!(g.worst_thermal, 2);
        assert_eq!(g.delay_skew_ps, rows[g.worst_delay].delay_ps - fastest);
        assert_eq!(g.verdict, rows.iter().map(|r| r.verdict).max().unwrap());
        assert_eq!(g.verdict, Fail);
    }
}

fn check_stats(d: Statistics) {
    assert!(d.min <= d.p50 && d.p50 <= d.p95 && d.p95 <= d.p99 && d.p99 <= d.max);
    assert!((d.min..=d.max).contains(&d.mean));
    assert!(d.std_dev.is_finite() && d.std_dev >= 0.0);
    assert_eq!(d.lower_3sigma, d.mean - 3.0 * d.std_dev);
    assert_eq!(d.upper_3sigma, d.mean + 3.0 * d.std_dev);
    assert!(d.upper_3sigma.is_finite() && d.lower_3sigma.is_finite());
}

#[test]
fn full_sweep_statistics_cover_failed_draws_and_rank_all_axes() {
    for s in canonical_suite().unwrap().values() {
        let m = &s.monte_carlo;
        assert_eq!(m.total, 256);
        assert_eq!(m.yield_rate, m.passed as f64 / 256.0);
        assert!((0.0..=1.0).contains(&m.yield_rate));
        for d in [
            m.energy_fj_per_bit,
            m.delay_ps,
            m.leakage_mw,
            m.eta_recovery,
        ] {
            check_stats(d);
        }
        assert!(m.sensitivity.iter().all(|x| (0.0..=1.0).contains(x)));
        let highest = m.sensitivity.into_iter().reduce(f64::max).unwrap();
        let i = m.sensitivity.iter().position(|&x| x == highest).unwrap();
        assert_eq!(m.dominant, Some(Driver::ALL[i]));
    }
}

#[test]
fn independent_voltage_replay_checks_every_quantile_and_population_moment() {
    let mut c = loose(Fabric::SerDes);
    c.samples = 32;
    c.variation = Variation {
        vdd_sigma: 0.05,
        ..Variation::default()
    };
    let points: Vec<_> = sobol::pairs()
        .take(c.samples)
        .map(|(a, _)| PvtPoint {
            vdd_scale: 1.0 + 0.05 * 3.0_f64.sqrt() * (2.0 * a[1] - 1.0),
            ..c.nominal
        })
        .collect();
    let rows = evaluate_corners(&c, &points).unwrap();
    let mut values: Vec<_> = rows.corners.iter().map(|r| r.energy_fj_per_bit).collect();
    values.sort_by(f64::total_cmp);
    let d = run_monte_carlo(&c).unwrap().energy_fj_per_bit;
    let mean = values.iter().sum::<f64>() / 32.0;
    let variance = values.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / 32.0;
    near(d.mean, mean);
    near(d.std_dev, variance.sqrt());
    near(d.min, values[0]);
    near(d.p50, values[15].midpoint(values[16]));
    near(d.p95, 0.55 * values[29] + 0.45 * values[30]);
    near(d.p99, 0.31 * values[30] + 0.69 * values[31]);
    near(d.max, values[31]);
}

#[test]
fn zero_sigma_is_exact_even_at_cryogenic_and_hot_limits() {
    for f in Fabric::ALL {
        for (process, temp_k, vdd_scale) in [(Ss, 4.0, 0.8), (Tt, 300.0, 1.0), (Ff, 420.0, 1.2)] {
            let mut c = loose(f);
            c.nominal = PvtPoint {
                process,
                temp_k,
                vdd_scale,
            };
            c.variation = Variation::default();
            c.samples = 37;
            let r = evaluate_corner(&c, c.nominal).unwrap();
            assert!(r.leakage_mw > 0.0 && r.leakage_mw.is_finite());
            let m = run_monte_carlo(&c).unwrap();
            assert_eq!(m.dominant, None);
            assert_eq!(m.sensitivity, [0.0; 4]);
            for (d, x) in [
                (m.energy_fj_per_bit, r.energy_fj_per_bit),
                (m.delay_ps, r.delay_ps),
                (m.leakage_mw, r.leakage_mw),
                (m.eta_recovery, r.eta_recovery),
            ] {
                check_stats(d);
                assert_eq!([d.min, d.p50, d.mean, d.max], [x; 4]);
                assert_eq!(d.std_dev, 0.0);
            }
        }
    }
}

#[test]
fn changing_one_driver_at_a_time_identifies_each_dominant_axis() {
    for (i, driver) in Driver::ALL.into_iter().enumerate() {
        let mut c = loose(Fabric::Wire);
        c.margins.delay_ps = 16.0;
        c.variation = Variation::default();
        match driver {
            Driver::Process => c.variation.process_sigma = 0.8,
            Driver::Voltage => c.variation.vdd_sigma = 0.04,
            Driver::Temperature => c.variation.temp_sigma = 8.0,
            Driver::InterconnectRc => c.variation.rc_sigma = 0.03,
        }
        let m = run_monte_carlo(&c).unwrap();
        assert_eq!(m.dominant, Some(driver));
        let mut expected = [0.0; 4];
        expected[i] = 1.0;
        assert_eq!(m.sensitivity, expected);
    }
}

#[test]
fn energy_and_delay_each_move_yield_through_both_verdict_boundaries() {
    for f in Fabric::ALL {
        for energy in [true, false] {
            let mut c = loose(f);
            let m = run_monte_carlo(&c).unwrap();
            let d = if energy {
                m.energy_fj_per_bit
            } else {
                m.delay_ps
            };
            for (limit, rate, verdict) in [
                (d.max, 1.0, Pass),
                (d.p50, 0.5, Warn),
                (d.min * 0.99, 0.0, Fail),
            ] {
                if energy {
                    c.margins.energy_fj_per_bit = limit;
                } else {
                    c.margins.delay_ps = limit;
                }
                c.margins.min_yield = 0.5;
                let sweep = run_monte_carlo(&c).unwrap();
                assert_eq!((sweep.yield_rate, sweep.verdict), (rate, verdict));
                if rate == 0.5 {
                    c.margins.min_yield = 0.51;
                    assert_eq!(run_monte_carlo(&c).unwrap().verdict, Fail);
                }
            }
        }
    }
}

#[test]
fn all_hard_limits_are_inclusive_with_warning_headroom() {
    let p = PvtPoint::default();
    let c = loose(Fabric::Wire);
    let r = evaluate_corner(&c, p).unwrap();
    assert_eq!(r.verdict, Pass);
    for i in 0..4 {
        let mut trial = c;
        let value = [r.energy_fj_per_bit, r.delay_ps, r.leakage_mw, p.temp_k][i];
        for (scale, expected) in [(1.06, Pass), (1.04, Warn), (1.0, Warn), (0.99, Fail)] {
            let m = &mut trial.margins;
            let budget = match i {
                0 => &mut m.energy_fj_per_bit,
                1 => &mut m.delay_ps,
                2 => &mut m.leakage_mw,
                _ => &mut m.temp_k,
            };
            *budget = scale * value;
            assert_eq!(evaluate_corner(&trial, p).unwrap().verdict, expected);
        }
    }
}

#[test]
fn invalid_corners_budgets_or_variation_fail_closed() {
    let c = loose(Fabric::Wire);
    let p = c.nominal;
    for x in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 0.0, -1.0] {
        assert!(evaluate_corner(&c, PvtPoint { temp_k: x, ..p }).is_err());
        assert!(evaluate_corner(&c, PvtPoint { vdd_scale: x, ..p }).is_err());
        for i in 0..5 {
            let mut trial = c;
            let m = &mut trial.margins;
            match i {
                0 => m.energy_fj_per_bit = x,
                1 => m.delay_ps = x,
                2 => m.leakage_mw = x,
                3 => m.temp_k = x,
                _ => m.min_yield = x,
            }
            assert!(run_monte_carlo(&trial).is_err());
        }
    }
    for vdd_scale in [0.7999, 1.2001] {
        assert!(evaluate_corners(&c, &[p, PvtPoint { vdd_scale, ..p }]).is_err());
    }
    for temp_k in [3.99, 420.01] {
        assert!(evaluate_corner(&c, PvtPoint { temp_k, ..p }).is_err());
    }
    for x in [-0.01, f64::NAN, f64::INFINITY, 300.0] {
        for i in 0..4 {
            let mut trial = c;
            let v = &mut trial.variation;
            match i {
                0 => v.process_sigma = x,
                1 => v.vdd_sigma = x,
                2 => v.temp_sigma = x,
                _ => v.rc_sigma = x,
            }
            assert!(run_monte_carlo(&trial).is_err());
        }
    }
}

#[test]
fn work_bounds_apply_before_sampling_or_allocation() {
    let mut c = loose(Fabric::Wdm);
    let p = c.nominal;
    for n in [0, MAX_SAMPLES + 1, usize::MAX] {
        c.samples = n;
        assert_eq!(run_monte_carlo(&c), Err(PvtError::Samples(n)));
    }
    for n in [MAX_SAMPLES, 1] {
        c.samples = n;
        let mc = run_monte_carlo(&c).unwrap();
        assert_eq!(mc.total, n);
        check_stats(mc.delay_ps);
    }
    for n in [0, MAX_CORNERS + 1] {
        assert_eq!(evaluate_corners(&c, &vec![p; n]), Err(PvtError::Corners(n)));
    }
    let grid = evaluate_corners(&c, &[p; MAX_CORNERS]).unwrap();
    assert_eq!((grid.worst_energy, grid.delay_skew_ps), (0, 0.0));
    for n in [0, MAX_SCENARIOS + 1] {
        assert_eq!(
            run_suite(&vec![("case", c); n], &[p]),
            Err(PvtError::Scenarios(n))
        );
    }
    for name in ["", "  ", &"x".repeat(129)] {
        assert_eq!(run_suite(&[(name, c)], &[p]), Err(PvtError::Name));
    }
    assert_eq!(run_suite(&[("x", c); 2], &[p]), Err(PvtError::Name));
}

#[test]
fn json_and_markdown_are_deterministic_and_disclose_all_corners() {
    let (a, b) = (canonical_suite().unwrap(), canonical_suite().unwrap());
    let json = render_json(&a).unwrap();
    let md = render_markdown(&a).unwrap();
    assert_eq!(json, render_json(&b).unwrap());
    assert_eq!(md, render_markdown(&b).unwrap());
    for output in [&json, &md] {
        assert!(output.contains("[I] UNCALIBRATED"));
        assert!(output.contains("77 K and 4 K"));
        for f in ["wire", "hybrid_bond", "serdes", "wdm"] {
            assert!(output.contains(f));
        }
    }
    assert!(json.contains(r#""schema":"recant.energy.spatial_pvt.v1""#));
    assert!(json.contains(r#""calibrated":false"#));
    assert_eq!(json.matches(r#""cryo_extrapolation":true"#).count(), 36);
    assert_eq!(json.matches(r#""thermal_margin_k":"#).count(), 108);
    assert_eq!(json.matches(r#""total":256"#).count(), 4);
    for label in ["SS", "TT", "FF"] {
        assert_eq!(md.matches(&format!(" | {label} | ")).count(), 36);
    }
    for s in a.values() {
        let m = &s.monte_carlo;
        assert!(md.contains(&format!("{}/256 passes ({})", m.passed, m.yield_rate)));
        assert!(json.contains(&format!(
            r#""passed":{},"total":256,"yield_rate":{}"#,
            m.passed, m.yield_rate
        )));
    }
}

#[test]
fn free_text_cannot_inject_report_rows_or_fields() {
    let c = loose(Fabric::Wire);
    let p = PvtPoint {
        temp_k: 4.0,
        ..c.nominal
    };
    let report = run_suite(&[("v|\"\\\n<q>", c)], &[p]).unwrap();
    let json = render_json(&report).unwrap();
    assert!(json.contains(r#""name":"v|\"\\\u000a<q>""#));
    assert!(json.contains(r#""temp_k":4,"cryo_extrapolation":true"#));
    assert!(
        render_markdown(&report)
            .unwrap()
            .contains(r#"v&#124;"&#92;\u000a&#60;q&#62;"#)
    );
}

#[test]
fn both_formats_refuse_malformed_or_nonfinite_signoff() {
    let rejects = |r: &Report| {
        assert!(render_json(r).is_err());
        assert!(render_markdown(r).is_err());
    };
    rejects(&Report::new());
    let c = loose(Fabric::Wire);
    let r = run_suite(&[("x", c)], &[c.nominal]).unwrap();
    for i in 0..11 {
        let mut bad = r.clone();
        let s = bad.get_mut("x").unwrap();
        let m = &mut s.monte_carlo;
        match i {
            0 => s.grid.corners[0].energy_fj_per_bit = f64::NAN,
            1 => s.grid.worst_delay = 99,
            2 => m.energy_fj_per_bit.p95 = f64::INFINITY,
            3 => m.leakage_mw.mean = f64::NAN,
            4 => m.total += 1,
            5 => m.yield_rate = 0.0,
            6 => {
                m.sensitivity = [f64::NAN; 4];
                m.dominant = None;
            }
            7 => m.verdict = Fail,
            8 => m.delay_ps.p50 = m.delay_ps.max + 1.0,
            9 => m.eta_recovery.std_dev = -1.0,
            _ => m.passed -= 1,
        }
        rejects(&bad);
    }
}
