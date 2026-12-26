//! Independent limits, numerical quadrature and phase-reference checks.

use recant_sim::photonic::Complex;
use recant_sim::rtwo_ring::{RtwoConfig, TapLoad, solve_rtwo, sweep_rtwo_imbalance};
use std::f64::consts::{PI, TAU};

fn asymmetric() -> RtwoConfig {
    let mut cfg = RtwoConfig {
        r_per_m: 1.0,
        g_per_m: 0.0,
        ..Default::default()
    };
    for tap in &mut cfg.taps {
        tap.g_s = 0.0;
    }
    cfg.taps[0].c_f *= 1.55;
    cfg.taps[1].c_f *= 0.45;
    cfg
}

#[test]
fn weak_resistance_survives_a_strong_bragg_gap() {
    let m = solve_rtwo(&asymmetric()).unwrap();
    let q = m.q_ohmic.unwrap();
    assert!((q - 30_475.647).abs() < 0.01, "{q}");
    assert!((m.q_ring.unwrap() - 12.70737).abs() < 1e-5);
    assert_eq!(q, TAU * m.f_osc_hz * m.e_stored_j / m.p_diss_w);
    assert_eq!(m.eta_ohmic, (-TAU / q).exp());
    assert!(m.eta_ohmic > 0.9997 && m.eta_rtwo < 0.62);
    let alpha_sq = m.bragg_attenuation_half.powi(2) + (PI / (2.0 * q)).powi(2);
    assert!((alpha_sq - m.alpha_half.powi(2)).abs() < 1e-16);
}

#[test]
fn uniform_line_energy_and_floquet_limits() {
    for n in [2, 4, 8] {
        let mut cfg = RtwoConfig {
            taps: vec![TapLoad::default(); n],
            ..Default::default()
        };
        cfg.g_per_m = cfg.r_per_m * cfg.c_per_m / cfg.l_per_m;
        let m = solve_rtwo(&cfg).unwrap();
        let expected = 0.5 * n as f64 * cfg.segment_m * cfg.c_per_m;
        assert!((m.e_stored_j / expected - 1.0).abs() < 1e-14);
        assert!((m.p_diss_w / (n as f64 * cfg.segment_m * cfg.g_per_m) - 1.0).abs() < 1e-14);
        assert!((m.q_ohmic.unwrap() / m.q_ring.unwrap() - 1.0).abs() < 1e-14);
        assert!((m.eta_ohmic - m.eta_rtwo).abs() < 1e-14);
        assert!(m.bragg_attenuation_half < 1e-7);
        cfg.g_per_m = 0.0;
        cfg.r_per_m = 1.0;
        let high_q = solve_rtwo(&cfg).unwrap();
        assert!((high_q.q_ohmic.unwrap() / high_q.q_ring.unwrap() - 1.0).abs() < 1e-9);
        cfg.r_per_m = 0.0;
        let line = solve_rtwo(&cfg).unwrap();
        assert!((line.e_stored_j / expected - 1.0).abs() < 1e-14);
        assert_eq!(line.p_diss_w, 0.0);
        assert_eq!(line.q_ohmic, None);
        assert_eq!(line.eta_ohmic, 1.0);
        assert_eq!(line.bragg_attenuation_half, 0.0);
    }
    let loaded = solve_rtwo(&RtwoConfig::default()).unwrap();
    assert!((loaded.q_ohmic.unwrap() - 20.199982353).abs() < 1e-9);
    assert!((loaded.q_ring.unwrap() - 20.025299003).abs() < 1e-9);
}

#[test]
fn analytic_integrals_match_independent_wave_quadrature() {
    let mut cfg = RtwoConfig::default();
    cfg.taps[1].c_f *= 1.7;
    cfg.taps[3].g_s *= 30.0;
    check_quadrature(&cfg);
    let mut heavy = heavy_tap();
    for _ in 0..heavy.taps.len() {
        check_quadrature(&heavy);
        heavy.taps.rotate_left(1);
    }
}

fn check_quadrature(cfg: &RtwoConfig) {
    let m = solve_rtwo(cfg).unwrap();
    let omega = TAU * m.f_osc_hz;
    let series = Complex::new(cfg.r_per_m, omega * cfg.l_per_m);
    let shunt = Complex::new(cfg.g_per_m, omega * cfg.c_per_m);
    let z_sq = series.norm() / shunt.norm();
    let product = series * shunt;
    let alpha = ((product.norm() + product.re) / 2.0).sqrt();
    let beta = ((product.norm() - product.re) / 2.0).sqrt();
    let wave = |x: f64| Complex::from_polar((alpha * x).exp(), beta * x);
    let voltage = |k: usize| {
        let t = m.taps[k];
        Complex::from_polar(t.passive_magnitude, t.phase_deg.to_radians())
    };
    let (mut energy, mut power) = (0.0, 0.0);
    let d = cfg.segment_m;
    let n = cfg.taps.len();
    let gain_sq = |x: f64| (2.0 * m.alpha_half * x / (n as f64 * d)).exp();
    for k in 0..n {
        let end = if k + 1 == n {
            Complex::new(-(-m.alpha_half).exp(), 0.0)
        } else {
            voltage(k + 1)
        };
        let tap = cfg.taps[(k + 1) % n];
        let end_sq = end.norm_sq() * gain_sq((k + 1) as f64 * d);
        energy += tap.c_f * end_sq / 4.0;
        power += tap.g_s * end_sq / 2.0;
        let denom = wave(d) - wave(-d);
        let a = ((end - voltage(k) * wave(-d)) * denom.conj()).scale(1.0 / denom.norm_sq());
        let b = voltage(k) - a;
        let dx = d / 4096.0;
        for j in 0..=4096 {
            let x = f64::from(j) * dx;
            let weight = match j {
                0 | 4096 => 1.0,
                _ if j % 2 == 0 => 2.0,
                _ => 4.0,
            };
            let weight = weight * gain_sq(k as f64 * d + x);
            let vv = (a * wave(x) + b * wave(-x)).norm_sq();
            let ii = (a * wave(x) - b * wave(-x)).norm_sq() / z_sq;
            energy += weight * dx / 12.0 * (cfg.c_per_m * vv + cfg.l_per_m * ii);
            power += weight * dx / 6.0 * (cfg.g_per_m * vv + cfg.r_per_m * ii);
        }
    }
    assert!((m.e_stored_j / energy - 1.0).abs() < 1e-12);
    assert!((m.p_diss_w / power - 1.0).abs() < 1e-12);
}

#[test]
fn optimal_reference_is_cyclically_invariant() {
    let mut eight = RtwoConfig::default();
    eight.taps = eight.taps.repeat(2);
    eight.taps[2].c_f *= 1.35;
    eight.taps[6].c_f *= 1.35;
    check_rotations(eight.clone());
    eight.taps[7].g_s *= 5.0;
    let mut two = RtwoConfig::default();
    two.taps.truncate(2);
    two.taps[0].c_f *= 1.1;
    for cfg in [asymmetric(), eight, two, heavy_tap()] {
        let m = solve_rtwo(&cfg).unwrap();
        assert!(m.rotation_invariant_skew_deg > 0.0);
        let errors = m.taps.iter().map(|t| t.phase_error_deg);
        let min = errors.clone().fold(f64::INFINITY, f64::min);
        let max = errors.fold(f64::NEG_INFINITY, f64::max);
        assert!((m.rotation_invariant_skew_deg - (max - min) / 2.0).abs() < 1e-11);
        assert!(
            (m.rotation_invariant_skew_ps
                - m.rotation_invariant_skew_deg * 1e12 / (360.0 * m.f_osc_hz))
                .abs()
                < 1e-11
        );
        check_rotations(cfg);
    }
}

fn check_rotations(mut cfg: RtwoConfig) {
    let m = solve_rtwo(&cfg).unwrap();
    for k in 1..=cfg.taps.len() {
        cfg.taps.rotate_left(1);
        let rotated = solve_rtwo(&cfg).unwrap();
        assert_eq!(
            rotated.q_ohmic.unwrap().to_bits(),
            m.q_ohmic.unwrap().to_bits()
        );
        assert_eq!(rotated.eta_ohmic.to_bits(), m.eta_ohmic.to_bits());
        let scale = m.taps[k].magnitude.powi(2);
        assert!((rotated.e_stored_j * scale / m.e_stored_j - 1.0).abs() < 1e-12);
        assert!((rotated.p_diss_w * scale / m.p_diss_w - 1.0).abs() < 1e-12);
        assert_eq!(
            rotated.rotation_invariant_skew_deg.to_bits(),
            m.rotation_invariant_skew_deg.to_bits()
        );
        assert_eq!(
            rotated.rotation_invariant_skew_ps.to_bits(),
            m.rotation_invariant_skew_ps.to_bits()
        );
    }
}

#[test]
fn sustained_recovery_falls_with_imbalance_at_every_launch_tap() {
    let points = sweep_rtwo_imbalance().unwrap();
    check_rotations(RtwoConfig::default());
    let mut mild = RtwoConfig::default();
    mild.taps[0].c_f *= 1.05;
    mild.taps[1].c_f *= 0.95;
    check_rotations(mild);
    for pair in points.windows(2) {
        let (a, b) = (&pair[0].metrics, &pair[1].metrics);
        assert!(a.q_ohmic.unwrap() > b.q_ohmic.unwrap());
        assert!(a.eta_ohmic > b.eta_ohmic);
        let mut cfg = RtwoConfig::default();
        cfg.taps[0].c_f *= 1.0 + pair[1].imbalance;
        cfg.taps[1].c_f *= 1.0 - pair[1].imbalance;
        assert_eq!(solve_rtwo(&cfg).unwrap(), *b);
        check_rotations(cfg.clone());
        cfg.taps.swap(0, 1);
        assert!(points[0].metrics.eta_ohmic > solve_rtwo(&cfg).unwrap().eta_ohmic);
        check_rotations(cfg);
    }
}

#[test]
fn conductive_tap_crosses_just_above_the_unloaded_line() {
    let mut cfg = RtwoConfig {
        r_per_m: 1000.0,
        g_per_m: 0.0,
        taps: vec![TapLoad::default(); 4],
        ..Default::default()
    };
    cfg.taps[0].g_s = 0.005;
    let bare = 0.5 / (4.0 * cfg.segment_m * (cfg.l_per_m * cfg.c_per_m).sqrt());
    let m = solve_rtwo(&cfg).unwrap();
    assert!((m.f_osc_hz / bare - 1.00004170).abs() < 1e-8);
    assert!((m.f_osc_hz / 1e9 - 15.62565151).abs() < 1e-8);
    check_rotations(cfg);
}

fn heavy_tap() -> RtwoConfig {
    let mut cfg = RtwoConfig::default();
    cfg.taps.fill(TapLoad::default());
    cfg.taps[0].c_f = 40.0 * cfg.c_per_m * cfg.segment_m;
    cfg
}

#[test]
fn single_heavy_tap_brackets_only_the_fundamental() {
    let cfg = heavy_tap();
    let m = solve_rtwo(&cfg).unwrap();
    let bare = 0.5 / (4.0 * cfg.segment_m * (cfg.l_per_m * cfg.c_per_m).sqrt());
    assert!(m.f_osc_hz > 2.0 * bare / 11.0_f64.sqrt());
    assert!(m.f_osc_hz < bare);
    assert!((m.f_osc_hz / 1e9 - 10.390699044).abs() < 1e-9);
    assert!((m.q_ohmic.unwrap() - 11.497974477).abs() < 1e-9);
    assert!((m.eta_ohmic - 0.578995723).abs() < 1e-9);
    assert_eq!(m.taps[4].phase_deg, -180.0);
}

#[test]
fn first_crossing_precedes_loaded_harmonics_below_the_bare_ceiling() {
    let mut cfg = RtwoConfig {
        r_per_m: 0.0,
        g_per_m: 0.0,
        taps: vec![TapLoad::default(); 8],
        ..Default::default()
    };
    for t in &mut cfg.taps {
        t.c_f = 40.0 * cfg.c_per_m * cfg.segment_m;
    }
    let m = solve_rtwo(&cfg).unwrap();
    let beta_d = TAU * m.f_osc_hz * cfg.segment_m * (cfg.l_per_m * cfg.c_per_m).sqrt();
    let half_trace = beta_d.cos() - 20.0 * beta_d * beta_d.sin();
    assert!((half_trace - (PI / 8.0).cos()).abs() < 1e-13);
    assert!(beta_d < PI / 32.0);
}
