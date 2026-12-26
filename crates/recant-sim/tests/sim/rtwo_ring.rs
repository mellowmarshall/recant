//! Independent transmission-line and Möbius closure checks.

use recant_sim::rtwo_ring::*;
use std::f64::consts::{PI, TAU};

fn close(actual: f64, expected: f64) {
    assert!(
        (actual - expected).abs() <= 1e-12 * expected.abs(),
        "{actual} vs {expected}"
    );
}

#[test]
fn lossless_wave_speed_and_tap_spacing() {
    for n in [2, 4, 8] {
        let mut cfg = RtwoConfig {
            r_per_m: 0.0,
            g_per_m: 0.0,
            taps: vec![TapLoad::default(); n],
            ..Default::default()
        };
        let line = solve_rtwo(&cfg).unwrap();
        let velocity = (cfg.l_per_m * cfg.c_per_m).sqrt().recip();
        close(line.f_osc_hz, velocity / (2.0 * n as f64 * cfg.segment_m));
        assert_eq!(line.q_ring, None);
        assert_eq!(line.eta_rtwo, 1.0);
        for tap in &mut cfg.taps {
            tap.c_f = 0.25e-12;
        }
        let loaded = solve_rtwo(&cfg).unwrap();
        let w = TAU * loaded.f_osc_hz;
        let beta_l = w * cfg.segment_m / velocity;
        let impedance = (cfg.l_per_m / cfg.c_per_m).sqrt();
        let trace = beta_l.cos() - w * cfg.taps[0].c_f * impedance * beta_l.sin() / 2.0;
        assert!((trace - (PI / n as f64).cos()).abs() < 1e-12);
        assert!(loaded.f_osc_hz < line.f_osc_hz);
        for result in [line, loaded] {
            assert_eq!(result.taps.len(), 2 * n);
            for (k, t) in result.taps.iter().enumerate() {
                assert_eq!(t.phase_deg, -180.0 * k as f64 / n as f64);
                assert_eq!(t.phase_error_deg, 0.0);
                assert_eq!(t.timing_skew_s, 0.0);
                close(t.passive_magnitude, 1.0);
            }
        }
    }
}

#[test]
fn distortionless_line_has_exact_attenuation_and_recovery() {
    let mut cfg = RtwoConfig {
        taps: vec![TapLoad::default(); 4],
        ..Default::default()
    };
    cfg.g_per_m = cfg.r_per_m * cfg.c_per_m / cfg.l_per_m;
    let mode = solve_rtwo(&cfg).unwrap();
    let half_length = cfg.segment_m * 4.0;
    let alpha = half_length * (cfg.r_per_m * cfg.g_per_m).sqrt();
    close(
        mode.f_osc_hz,
        0.5 / (half_length * (cfg.l_per_m * cfg.c_per_m).sqrt()),
    );
    close(mode.alpha_half, alpha);
    close(mode.q_ring.unwrap(), PI / (2.0 * alpha));
    close(mode.eta_rtwo, (-4.0 * alpha).exp());
    for (k, t) in mode.taps[..4].iter().enumerate() {
        close(t.passive_magnitude, (-alpha * k as f64 / 4.0).exp());
        assert_eq!(t.magnitude, 1.0);
    }
}

#[test]
fn balancing_reduces_skew_and_ripple_and_improves_recovery() {
    let points = sweep_rtwo_imbalance().unwrap();
    assert_eq!(points.len(), 6);
    let reference = &points[0].metrics;
    assert_eq!(reference.max_phase_skew_deg, 0.0);
    assert_eq!(reference.max_timing_skew_ps, 0.0);
    assert_eq!(reference.amplitude_ripple_frac, 0.0);
    assert_eq!(reference.freq_pull_frac, 0.0);
    for pair in points.windows(2) {
        let (a, b) = (&pair[0].metrics, &pair[1].metrics);
        assert!(b.max_phase_skew_deg > a.max_phase_skew_deg);
        assert!(b.amplitude_ripple_frac > a.amplitude_ripple_frac);
        assert!(b.eta_rtwo < a.eta_rtwo && b.eta_rtwo > 0.0);
        assert!(b.freq_pull_frac > a.freq_pull_frac);
        close(b.nominal_f_hz, reference.f_osc_hz);
        close(
            b.freq_pull_frac,
            (b.f_osc_hz - b.nominal_f_hz) / b.nominal_f_hz,
        );
        close(b.eta_rtwo, (-TAU / b.q_ring.unwrap()).exp());
        close(
            b.max_timing_skew_ps,
            1e12 * b.max_phase_skew_deg / (360.0 * b.f_osc_hz),
        );
        let mut magnitudes = Vec::new();
        for (k, t) in b.taps[..4].iter().enumerate() {
            let opposite = b.taps[k + 4];
            assert_eq!(opposite.magnitude, t.magnitude);
            assert_eq!(opposite.phase_deg, t.phase_deg - 180.0);
            close(t.timing_skew_s, t.phase_error_deg / (360.0 * b.f_osc_hz));
            assert!((t.phase_deg + k as f64 * 45.0 - t.phase_error_deg).abs() < 1e-12);
            magnitudes.push(t.magnitude);
        }
        magnitudes.sort_by(f64::total_cmp);
        close(
            b.amplitude_ripple_frac,
            4.0 * (magnitudes[3] - magnitudes[0]) / magnitudes.iter().sum::<f64>(),
        );
    }
}

#[test]
fn reject_invalid_damped_or_non_traveling_rings() {
    for r_per_m in [-1.0, f64::NAN, f64::INFINITY, 1e9] {
        assert!(
            solve_rtwo(&RtwoConfig {
                r_per_m,
                ..Default::default()
            })
            .is_err()
        );
    }
    let mut cfg = RtwoConfig::default();
    cfg.taps[0].g_s = -0.1;
    assert!(solve_rtwo(&cfg).is_err());
    cfg.taps[0].g_s = f64::NAN;
    assert!(solve_rtwo(&cfg).is_err());
    cfg.r_per_m = 0.0;
    cfg.g_per_m = 0.0;
    cfg.taps.fill(TapLoad::default());
    cfg.taps[0].c_f = 0.1e-12;
    assert!(solve_rtwo(&cfg).is_err());
    cfg.taps.pop();
    assert!(cfg.validate().is_err());
    cfg.taps.pop();
    cfg.segment_m = 0.0;
    assert!(cfg.validate().is_err());
}

#[test]
fn asymmetric_taps_satisfy_each_nodes_current_balance() {
    use recant_sim::photonic::Complex;

    let mut cfg = RtwoConfig::default();
    cfg.g_per_m = cfg.r_per_m * cfg.c_per_m / cfg.l_per_m;
    cfg.taps[0].c_f *= 1.17;
    cfg.taps[1].g_s *= 17.0;
    cfg.taps[3].c_f *= 0.83;
    let mode = solve_rtwo(&cfg).unwrap();
    let w = TAU * mode.f_osc_hz;
    let loss = cfg.segment_m * (cfg.r_per_m * cfg.g_per_m).sqrt();
    let angle = w * cfg.segment_m * (cfg.l_per_m * cfg.c_per_m).sqrt();
    let z = (cfg.l_per_m / cfg.c_per_m).sqrt();
    let forward = Complex::from_polar(loss.exp(), angle);
    let backward = Complex::from_polar((-loss).exp(), -angle);
    let b = (forward - backward).scale(z / 2.0);
    let voltage = |k: usize| {
        let tap = mode.taps[k];
        Complex::from_polar(tap.passive_magnitude, tap.phase_deg.to_radians())
    };
    let lambda = -(-mode.alpha_half).exp();
    for (k, tap) in cfg.taps.iter().enumerate() {
        let prev = if k == 0 {
            voltage(3).scale(1.0 / lambda)
        } else {
            voltage(k - 1)
        };
        let next = if k == 3 {
            voltage(0).scale(lambda)
        } else {
            voltage(k + 1)
        };
        let admittance = Complex::new(tap.g_s, w * tap.c_f);
        let residual = prev + next - (forward + backward + b * admittance) * voltage(k);
        assert!(residual.norm() < 1e-12, "tap {k}, residual {residual:?}");
    }
}

#[test]
fn diffusive_line_with_pi_of_driven_phase_is_not_an_oscillator() {
    let mut cfg = RtwoConfig {
        taps: vec![TapLoad::default(); 4],
        g_per_m: 0.0,
        ..Default::default()
    };
    let omega = PI / (4.0 * cfg.segment_m * (cfg.l_per_m * cfg.c_per_m).sqrt());
    cfg.r_per_m = 1.99 * omega * cfg.l_per_m;
    assert!(solve_rtwo(&cfg).is_ok());
    cfg.r_per_m = 2.01 * omega * cfg.l_per_m;
    assert!(solve_rtwo(&cfg).is_err());
    cfg.r_per_m = 0.0;
    cfg.g_per_m = 2.01 * omega * cfg.c_per_m;
    assert!(solve_rtwo(&cfg).is_err());
}

#[test]
fn repeated_load_pattern_selects_the_forward_lossless_cell() {
    for n in [4, 8] {
        let mut cfg = RtwoConfig {
            taps: vec![TapLoad::default(); n],
            g_per_m: 0.0,
            r_per_m: 0.0,
            ..Default::default()
        };
        for t in cfg.taps.iter_mut().step_by(2) {
            t.c_f = 0.2e-12;
        }
        let m = solve_rtwo(&cfg).unwrap();
        assert_eq!(m.q_ring, None);
        assert!(m.amplitude_ripple_frac > 0.0);
        for k in 2..n {
            close(m.taps[k].magnitude, m.taps[k - 2].magnitude);
            close(
                m.taps[k].phase_deg,
                m.taps[k - 2].phase_deg - 360.0 / n as f64,
            );
        }
    }
}
