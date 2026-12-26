//! Reconstruct the heat balance and derivative independently of iteration.

use recant_sim::co_sim_3d::*;
use recant_sim::rtwo_ring::{RtwoConfig, solve_rtwo};
use recant_sim::wdm_link::{WdmConfig, evaluate_wdm_link};
use std::f64::consts::LN_2;

fn close(actual: f64, expected: f64) {
    assert!((actual - expected).abs() < 1e-13, "{actual} vs {expected}");
}

#[test]
fn sweep_closes_power_and_junction_balance() {
    let points = sweep_3d_cosim().unwrap();
    assert_eq!(points.len(), 36);
    for (i, p) in points.iter().enumerate() {
        let c = p.config;
        assert_eq!(c.tiers, [1, 2, 4, 8][i / 9]);
        assert_eq!(c.rtwo_imbalance, [0.0, 0.05, 0.35][i / 3 % 3]);
        assert_eq!(c.ambient_k, [298.15, 338.15, 358.15][i % 3]);
        assert_eq!(p.stack.tiers, c.tiers);
        assert_eq!(p.stack.max_tier_skew_deg > 0.0, c.tiers > 1);
        assert!(p.eta_eff > 0.0 && p.eta_eff <= p.stack.eta_3d.min(p.ring.eta_ohmic));
        close(p.eta_eff, p.stack.eta_3d * p.ring.eta_ohmic);
        let mut line = RtwoConfig::default();
        line.taps[0].c_f *= 1.0 + c.rtwo_imbalance;
        line.taps[1].c_f *= 1.0 - c.rtwo_imbalance;
        assert_eq!(p.ring, solve_rtwo(&line).unwrap());
        let n = f64::from(c.tiers);
        let leakage =
            n * c.p_leak_ref_per_tier_w * 2.0_f64.powf((p.junction_k - c.t_ref_k) / c.t_double_k);
        let adiabatic = n * c.p_reactive_per_tier_w * (1.0 - p.eta_eff);
        let delta = p.junction_k - c.ambient_k;
        let link = c.wdm;
        let channels = link.num_channels as f64;
        let heater_slope =
            2.0 * channels * link.dlambda_dt_nm_per_k / link.fsr_nm * link.heater_power_per_fsr_w;
        let modulator = channels * link.bit_rate_hz * link.c_mod_f * link.v_pp.powi(2) / 4.0;
        let wdm = link.p_pump_opt_w / link.wall_plug_eff
            + heater_slope * delta
            + modulator
            + channels * link.p_rx_elec_per_ch_w;
        assert_eq!(link.delta_t_k, delta);
        assert_eq!(p.wdm, evaluate_wdm_link(&link).unwrap());
        close(p.wdm.mrr.p_heater_total_w, heater_slope * delta);
        close(p.p_wdm_w, wdm);
        close(p.p_adiab_w, adiabatic);
        close(p.p_leak_w, leakage);
        close(p.p_total_w, adiabatic + leakage + wdm);
        let gain = c.r_th_k_per_w * (leakage * LN_2 / c.t_double_k + heater_slope);
        close(p.loop_gain, gain);
        assert!((0.0..1.0).contains(&gain));
        let residual = (p.junction_k - (c.ambient_k + c.r_th_k_per_w * p.p_total_w)).abs();
        assert_eq!(p.residual_k, residual);
        assert!(residual < 1e-9 && p.junction_k < 450.0);
        assert!(residual / (1.0 - gain) < 1e-9);
        assert!((1..=256).contains(&p.iterations));
    }
}

#[test]
fn balancing_reduces_heat_and_retuning_at_fixed_load() {
    for tiers in 1..=8 {
        for r_th_k_per_w in [2.0, 8.0] {
            let cfg = CoSimConfig {
                tiers,
                r_th_k_per_w,
                ambient_k: 358.15,
                ..Default::default()
            };
            let balanced = solve_3d_cosim(&cfg).unwrap();
            let skewed = solve_3d_cosim(&CoSimConfig {
                rtwo_imbalance: 0.35,
                ..cfg
            })
            .unwrap();
            assert!(balanced.ring.eta_ohmic > skewed.ring.eta_ohmic);
            assert!(balanced.p_adiab_w < skewed.p_adiab_w);
            assert!(balanced.p_leak_w < skewed.p_leak_w);
            assert!(balanced.wdm.mrr.p_heater_total_w < skewed.wdm.mrr.p_heater_total_w);
            assert!(balanced.p_total_w < skewed.p_total_w);
            assert!(balanced.junction_k < skewed.junction_k);
        }
    }
}

#[test]
fn heater_only_loop_matches_closed_form_and_rejects_unity_gain() {
    let mut cfg = CoSimConfig {
        tiers: 1,
        p_leak_ref_per_tier_w: 0.0,
        p_reactive_per_tier_w: 0.0,
        r_th_k_per_w: 0.0,
        wdm: WdmConfig {
            fsr_nm: 16.0,
            dlambda_dt_nm_per_k: 0.125,
            heater_power_per_fsr_w: 0.25,
            ..Default::default()
        },
        ..Default::default()
    };
    let cold = solve_3d_cosim(&cfg).unwrap();
    assert_eq!(cold.junction_k, cfg.ambient_k);
    assert_eq!(cold.wdm.mrr.p_heater_total_w, 0.0);
    cfg.r_th_k_per_w = 15.5;
    let near = solve_3d_cosim(&cfg).unwrap();
    let gain = cfg.r_th_k_per_w / 16.0;
    assert_eq!(near.loop_gain, gain);
    let expected = cfg.ambient_k + cfg.r_th_k_per_w * cold.p_total_w / (1.0 - gain);
    assert!((near.junction_k - expected).abs() < 1e-10);
    cfg.r_th_k_per_w = 16.0;
    assert_eq!(
        solve_3d_cosim(&cfg),
        Err(CoSimError::ThermalRunaway {
            last_temp_k: cfg.ambient_k,
            loop_gain: 1.0,
        })
    );
}

#[test]
fn near_unity_gain_cannot_hide_a_junction_above_the_limit() {
    let cfg = CoSimConfig {
        ambient_k: 300.0,
        r_th_k_per_w: 10.0,
        p_reactive_per_tier_w: 0.0,
        p_leak_ref_per_tier_w: 0.0,
        wdm: WdmConfig {
            num_channels: 1,
            bit_rate_hz: 1.0,
            fsr_nm: 16.0,
            dlambda_dt_nm_per_k: 1.0,
            heater_power_per_fsr_w: 0.8 * (1.0 - 1e-12),
            p_pump_opt_w: 12e-12,
            p_rx_elec_per_ch_w: 1e-12,
            c_mod_f: 4e-12,
            v_pp: 1.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let cold = solve_3d_cosim(&CoSimConfig {
        r_th_k_per_w: 0.0,
        ..cfg
    })
    .unwrap();
    let rise = cfg.r_th_k_per_w * cold.p_total_w;
    assert!((rise - 5e-10).abs() < 1e-24 && rise < THERMAL_TOL_K);
    let gain = cfg.r_th_k_per_w * cfg.wdm.heater_power_per_fsr_w / 8.0;
    assert!(gain < 1.0 && cfg.ambient_k + rise / (1.0 - gain) > T_MAX_K);
    let Err(CoSimError::ThermalRunaway {
        last_temp_k,
        loop_gain,
    }) = solve_3d_cosim(&cfg)
    else {
        panic!("the heater equilibrium exceeds the junction limit");
    };
    assert_eq!(last_temp_k, T_MAX_K);
    assert_eq!(loop_gain, gain);
}

#[test]
fn eight_tier_fold_rejects_positive_minimum_below_residual_tolerance() {
    let critical = 9.665278808066166;
    let mut cfg = CoSimConfig {
        tiers: 8,
        ambient_k: 358.15,
        r_th_k_per_w: critical - 1e-6,
        ..Default::default()
    };
    let stable = solve_3d_cosim(&cfg).unwrap();
    cfg.r_th_k_per_w = critical + 5e-11;
    let r = cfg.r_th_k_per_w;
    let slope = LN_2 / cfg.t_double_k;
    let link = cfg.wdm;
    let heater_slope =
        2.0 * link.num_channels as f64 * link.heater_power_per_fsr_w * link.dlambda_dt_nm_per_k
            / link.fsr_nm;
    let fixed_wdm = stable.p_wdm_w - stable.wdm.mrr.p_heater_total_w;
    let leak = (1.0 / r - heater_slope) / slope;
    let t_min = cfg.t_ref_k + (leak / (8.0 * cfg.p_leak_ref_per_tier_w)).ln() / slope;
    let rise = t_min - cfg.ambient_k;
    let minimum = r * (stable.p_adiab_w + leak + fixed_wdm + heater_slope * rise) - rise;
    assert!(minimum > 0.0 && minimum < THERMAL_TOL_K);
    assert!(matches!(
        solve_3d_cosim(&cfg),
        Err(CoSimError::ThermalRunaway { .. })
    ));
    assert!((stable.junction_k - 415.559046877).abs() < THERMAL_TOL_K);
    assert!(stable.residual_k / (1.0 - stable.loop_gain) < THERMAL_TOL_K);
}

#[test]
fn increasing_resistance_loses_the_cool_equilibrium() {
    let mut cfg = CoSimConfig {
        tiers: 8,
        ambient_k: 358.15,
        r_th_k_per_w: 9.0,
        ..Default::default()
    };
    let stable = solve_3d_cosim(&cfg).unwrap();
    assert!((stable.junction_k - 400.27668559).abs() < 1e-8);
    assert!((0.5..1.0).contains(&stable.loop_gain));
    cfg.r_th_k_per_w = 10.0;
    let Err(CoSimError::ThermalRunaway {
        last_temp_k,
        loop_gain,
    }) = solve_3d_cosim(&cfg)
    else {
        panic!("positive leakage feedback should destabilize this stack");
    };
    assert!(last_temp_k > cfg.ambient_k && last_temp_k <= T_MAX_K);
    assert!(loop_gain >= 1.0 && loop_gain.is_finite());
}

#[test]
fn runaway_and_temperature_limits_fail_with_finite_diagnostics() {
    let base = CoSimConfig {
        tiers: 8,
        ambient_k: 358.15,
        ..Default::default()
    };
    for cfg in [
        CoSimConfig {
            r_th_k_per_w: 100.0,
            ..base
        },
        CoSimConfig {
            r_th_k_per_w: f64::MAX,
            ..base
        },
        CoSimConfig {
            t_double_k: 0.001,
            ..base
        },
        CoSimConfig {
            ambient_k: 449.0,
            p_leak_ref_per_tier_w: 0.0,
            ..base
        },
    ] {
        let Err(CoSimError::ThermalRunaway {
            last_temp_k,
            loop_gain,
        }) = solve_3d_cosim(&cfg)
        else {
            panic!("expected thermal runaway");
        };
        assert!(last_temp_k.is_finite() && loop_gain.is_finite());
        assert!(last_temp_k >= cfg.ambient_k);
        if cfg.p_leak_ref_per_tier_w > 0.0 {
            assert!(loop_gain >= 1.0);
        } else {
            assert!(loop_gain < 1.0);
        }
    }
}

#[test]
fn rejects_invalid_stack_thermal_and_optical_parameters() {
    let base = CoSimConfig::default();
    for cfg in [
        CoSimConfig { tiers: 0, ..base },
        CoSimConfig { tiers: 9, ..base },
        CoSimConfig {
            t_double_k: 0.0,
            ..base
        },
        CoSimConfig {
            ambient_k: f64::NAN,
            ..base
        },
        CoSimConfig {
            rtwo_imbalance: 1.01,
            ..base
        },
        CoSimConfig {
            r_th_k_per_w: -1.0,
            ..base
        },
        CoSimConfig {
            p_reactive_per_tier_w: f64::INFINITY,
            ..base
        },
        CoSimConfig {
            p_leak_ref_per_tier_w: -1.0,
            ..base
        },
        CoSimConfig {
            wdm: WdmConfig {
                num_channels: 0,
                ..base.wdm
            },
            ..base
        },
    ] {
        assert!(matches!(
            solve_3d_cosim(&cfg),
            Err(CoSimError::InvalidInput(_))
        ));
    }
}
