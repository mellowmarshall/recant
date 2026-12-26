#![doc = "Integration tests verifying adiabatic 2LAL/S2LAL resonant-clock phase-skew, load-capacitance, and frequency sweeps."]

use std::f64::consts::PI;

use recant_sim::delivery::loaded_q;
use recant_sim::ramp::{XI_SINE, resistive_loss_per_cycle_j};
use recant_sim::tank::{
    ClockWaveform, MAX_SWEEP_POINTS, ResonantClockConfig, ResonantSweepError, adler_lock_range_hz,
    evaluate_resonant_point, lc_frequency_hz, max_capacitance_variation, sweep_frequency,
    sweep_frequency_retuned, sweep_load_capacitance_mismatch, sweep_perturbation_grid,
    sweep_phase_skew, tank_loss_per_cycle_j,
};
use recant_sim::waveform::FLAT_TOP_SLOPE_RATIO;

fn assert_rel_close(actual: f64, expected: f64, rel: f64) {
    let err = ((actual - expected) / expected).abs();
    assert!(
        err <= rel,
        "actual {actual} expected {expected} (rel err {err} > {rel})"
    );
}

#[test]
fn nominal_point_matches_recant_sim_tank_ramp_and_waveform_formulas() {
    let cfg = ResonantClockConfig::s2lal_asap7_nominal(100.0e6);
    let pt = evaluate_resonant_point(&cfg, cfg.nominal_frequency_hz, 0.0, 0.0, false)
        .expect("nominal point");
    let l = cfg.nominal_tank_inductance_h().expect("inductance");
    let c_tot = cfg.tank_cap_f + cfg.nominal_load_f;
    assert_rel_close(lc_frequency_hz(l, c_tot), cfg.nominal_frequency_hz, 1.0e-12);
    assert_rel_close(pt.resonant_frequency_hz, cfg.nominal_frequency_hz, 1.0e-12);
    assert!(pt.detuning_frac.abs() < 1.0e-14);
    assert!(pt.within_adler_lock);
    assert_eq!(pt.skew_switching_loss_j, 0.0);
    assert_eq!(pt.detuning_loss_j, 0.0);
    assert_eq!(pt.non_adiabatic_loss_j, 0.0);
    assert_eq!(pt.recovery_degradation, 0.0);

    let want_q = loaded_q(
        cfg.q_tank,
        cfg.nominal_frequency_hz,
        cfg.path_ohm,
        cfg.nominal_load_f,
    );
    assert_rel_close(pt.loaded_q, want_q, 1.0e-12);
    assert_rel_close(
        pt.adler_lock_range_hz,
        adler_lock_range_hz(cfg.nominal_frequency_hz, want_q, cfg.injection_ratio),
        1.0e-12,
    );
    let want_chan = resistive_loss_per_cycle_j(
        XI_SINE,
        cfg.channel_ohm,
        cfg.nominal_load_f,
        0.5 / cfg.nominal_frequency_hz,
        cfg.vdd_v,
    );
    let want_tank = tank_loss_per_cycle_j(c_tot, cfg.vdd_v, want_q);
    assert_rel_close(pt.adiabatic_channel_loss_j, want_chan, 1.0e-12);
    assert_rel_close(pt.tank_loss_j, want_tank, 1.0e-12);
    assert!(pt.charge_recovery_efficiency > 0.95 && pt.within_recovery_margin);

    let flat_cfg = ResonantClockConfig {
        waveform: ClockWaveform::FlatTop,
        ..cfg
    };
    let flat_nom =
        evaluate_resonant_point(&flat_cfg, flat_cfg.nominal_frequency_hz, 0.0, 0.0, false)
            .expect("flat top nominal");
    assert_rel_close(
        flat_nom.adiabatic_channel_loss_j / pt.adiabatic_channel_loss_j,
        FLAT_TOP_SLOPE_RATIO,
        1.0e-12,
    );
    assert_rel_close(
        flat_nom.tank_loss_j / pt.tank_loss_j,
        FLAT_TOP_SLOPE_RATIO,
        1.0e-12,
    );

    let skew_10_deg = 10.0_f64.to_radians();
    let sine_skew =
        evaluate_resonant_point(&cfg, cfg.nominal_frequency_hz, skew_10_deg, 0.0, false)
            .expect("sine skew");
    let flat_skew = evaluate_resonant_point(
        &flat_cfg,
        flat_cfg.nominal_frequency_hz,
        skew_10_deg,
        0.0,
        false,
    )
    .expect("flat skew");
    assert!(flat_skew.skew_switching_loss_j < sine_skew.skew_switching_loss_j);

    for wf in [ClockWaveform::Sine, ClockWaveform::FlatTop] {
        let wcfg = ResonantClockConfig {
            waveform: wf,
            ..cfg
        };
        let inverted = evaluate_resonant_point(&wcfg, wcfg.nominal_frequency_hz, PI, 0.0, false)
            .expect("anti-phase skew");
        assert_rel_close(
            inverted.skew_switching_loss_j,
            inverted.cmos_ref_energy_j,
            1.0e-12,
        );
        assert_eq!(inverted.charge_recovery_efficiency, 0.0);
    }
}

#[test]
fn phase_skew_sweep_degrades_recovery_strictly_monotonically_for_both_waveforms() {
    let skews = [0.0, 0.05, 0.15, 0.30, 0.50, 0.80, 1.20, 1.80, PI];
    for wf in [ClockWaveform::Sine, ClockWaveform::FlatTop] {
        let cfg = ResonantClockConfig {
            waveform: wf,
            ..ResonantClockConfig::s2lal_asap7_nominal(100.0e6)
        };
        let rep = sweep_phase_skew(&cfg, cfg.nominal_frequency_hz, &skews, 0.0)
            .expect("phase skew sweep");
        assert_eq!(rep.points.len(), skews.len());
        for p in &rep.points {
            let droop = match wf {
                ClockWaveform::Sine => 1.0 - p.phase_skew_rad.cos(),
                ClockWaveform::FlatTop => {
                    9.0 / 8.0
                        * (8.0 / 9.0 - p.phase_skew_rad.cos()
                            + (3.0 * p.phase_skew_rad).cos() / 9.0)
                }
            };
            let want_skew_j = p.load_f * (0.5 * cfg.vdd_v * droop).powi(2);
            assert!(
                (p.skew_switching_loss_j - want_skew_j).abs() <= 1.0e-26 + 1.0e-13 * want_skew_j
            );
        }
        for w in rep.points.windows(2) {
            assert!(w[1].skew_switching_loss_j > w[0].skew_switching_loss_j);
            assert!(w[1].non_adiabatic_loss_j > w[0].non_adiabatic_loss_j);
            assert!(w[1].total_loss_j > w[0].total_loss_j);
            if w[0].charge_recovery_efficiency > 0.0 {
                assert!(w[1].charge_recovery_efficiency < w[0].charge_recovery_efficiency);
                assert!(w[1].recovery_degradation > w[0].recovery_degradation);
                assert!(w[1].recovery_margin < w[0].recovery_margin);
            }
        }
        let pos = evaluate_resonant_point(&cfg, cfg.nominal_frequency_hz, 0.4, 0.0, false)
            .expect("pos skew");
        let neg = evaluate_resonant_point(&cfg, cfg.nominal_frequency_hz, -0.4, 0.0, false)
            .expect("neg skew");
        assert_eq!(pos.skew_switching_loss_j, neg.skew_switching_loss_j);
        assert_eq!(
            pos.charge_recovery_efficiency,
            neg.charge_recovery_efficiency
        );
    }
}

#[test]
fn load_capacitance_mismatch_monotonicity_and_adler_lock_boundary() {
    let cfg = ResonantClockConfig::s2lal_asap7_nominal(100.0e6);
    let pos_mismatches = [0.0, 0.005, 0.02, 0.05, 0.12, 0.25, 0.50];
    let pos_rep =
        sweep_load_capacitance_mismatch(&cfg, cfg.nominal_frequency_hz, 0.0, &pos_mismatches)
            .expect("positive load mismatch sweep");
    for w in pos_rep.points.windows(2) {
        assert!(w[1].resonant_frequency_hz < w[0].resonant_frequency_hz);
        assert!(w[1].detuning_loss_j > w[0].detuning_loss_j);
        assert!(w[1].non_adiabatic_loss_j > w[0].non_adiabatic_loss_j);
        assert!(w[1].charge_recovery_efficiency < w[0].charge_recovery_efficiency);
        assert!(w[1].recovery_degradation > w[0].recovery_degradation);
        assert!(w[1].recovery_margin < w[0].recovery_margin);
    }

    let neg_mismatches = [0.0, -0.02, -0.05, -0.12, -0.25, -0.45];
    let neg_rep =
        sweep_load_capacitance_mismatch(&cfg, cfg.nominal_frequency_hz, 0.0, &neg_mismatches)
            .expect("negative load mismatch sweep");
    for w in neg_rep.points.windows(2) {
        assert!(w[1].resonant_frequency_hz > w[0].resonant_frequency_hz);
        assert!(w[1].detuning_loss_j > w[0].detuning_loss_j);
        assert!(w[1].non_adiabatic_loss_j > w[0].non_adiabatic_loss_j);
        assert!(w[1].charge_recovery_efficiency < w[0].charge_recovery_efficiency);
        assert!(w[1].recovery_degradation > w[0].recovery_degradation);
    }

    let bare_cfg = ResonantClockConfig {
        tank_cap_f: 0.0,
        path_ohm: 0.0,
        q_tank: 100.0,
        injection_ratio: 0.2,
        ..cfg
    };
    let max_dc = max_capacitance_variation(100.0, 0.2);
    assert_rel_close(max_dc, 0.002, 1.0e-12);
    let inside =
        evaluate_resonant_point(&bare_cfg, bare_cfg.nominal_frequency_hz, 0.0, 0.001, false)
            .expect("inside lock");
    let outside =
        evaluate_resonant_point(&bare_cfg, bare_cfg.nominal_frequency_hz, 0.0, 0.005, false)
            .expect("outside lock");
    assert!(inside.within_adler_lock);
    assert!(!outside.within_adler_lock);
}

#[test]
fn frequency_sweeps_and_cartesian_perturbation_grid_aggregates() {
    let cfg = ResonantClockConfig::s2lal_asap7_nominal(100.0e6);
    let freqs = [10.0e6, 50.0e6, 100.0e6, 250.0e6, 500.0e6, 1.0e9];
    let retuned = sweep_frequency_retuned(&cfg, &freqs, 0.0, 0.0).expect("retuned sweep");
    assert_rel_close(
        retuned.points[2].adiabatic_channel_loss_j / retuned.points[0].adiabatic_channel_loss_j,
        10.0,
        1.0e-12,
    );
    for w in retuned.points.windows(2) {
        assert!(w[1].loaded_q < w[0].loaded_q);
        assert!(w[1].adiabatic_channel_loss_j > w[0].adiabatic_channel_loss_j);
        assert!(w[1].charge_recovery_efficiency < w[0].charge_recovery_efficiency);
        assert!(w[1].recovery_margin < w[0].recovery_margin);
    }

    let retuned_skewed =
        sweep_frequency_retuned(&cfg, &freqs, 0.35, 0.08).expect("perturbed retuned sweep");
    for (clean, pert) in retuned.points.iter().zip(&retuned_skewed.points) {
        assert!(pert.non_adiabatic_loss_j > clean.non_adiabatic_loss_j);
        assert!(pert.charge_recovery_efficiency < clean.charge_recovery_efficiency);
    }

    let fixed_up = sweep_frequency(
        &cfg,
        &[100.0e6, 105.0e6, 115.0e6, 130.0e6, 160.0e6],
        0.0,
        0.0,
    )
    .expect("fixed tank upward sweep");
    for w in fixed_up.points.windows(2) {
        assert!(w[1].detuning_loss_j > w[0].detuning_loss_j);
        assert!(w[1].charge_recovery_efficiency < w[0].charge_recovery_efficiency);
    }
    assert!(fixed_up.lock_violations >= 4);

    let fixed_down = sweep_frequency(&cfg, &[100.0e6, 95.0e6, 85.0e6, 70.0e6], 0.0, 0.0)
        .expect("fixed tank downward sweep");
    for w in fixed_down.points.windows(2) {
        assert!(w[1].detuning_loss_j > w[0].detuning_loss_j);
        assert!(w[1].charge_recovery_efficiency < w[0].charge_recovery_efficiency);
    }

    let grid = sweep_perturbation_grid(
        &cfg,
        &[50.0e6, 100.0e6, 200.0e6],
        &[0.0, 0.25, 0.6],
        &[-0.10, 0.0, 0.15],
        true,
    )
    .expect("3x3x3 grid");
    assert_eq!(grid.points.len(), 27);
    let min_eta = grid
        .points
        .iter()
        .map(|p| p.charge_recovery_efficiency)
        .fold(f64::INFINITY, f64::min);
    let max_non_ad = grid
        .points
        .iter()
        .map(|p| p.non_adiabatic_loss_j)
        .fold(0.0_f64, f64::max);
    let lock_v = grid.points.iter().filter(|p| !p.within_adler_lock).count();
    let margin_v = grid
        .points
        .iter()
        .filter(|p| !p.within_recovery_margin)
        .count();
    assert_eq!(grid.min_recovery_efficiency, min_eta);
    assert_eq!(grid.max_non_adiabatic_loss_j, max_non_ad);
    assert_eq!(grid.lock_violations, lock_v);
    assert_eq!(grid.margin_violations, margin_v);
    assert_rel_close(
        grid.worst_recovery_margin,
        min_eta - cfg.min_recovery_efficiency,
        1.0e-12,
    );
}

#[test]
fn resonant_sweep_nan_and_invalid_inputs_fail_closed() {
    let cfg = ResonantClockConfig::s2lal_asap7_nominal(100.0e6);
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert_eq!(
            evaluate_resonant_point(&cfg, bad, 0.0, 0.0, false),
            Err(ResonantSweepError::NonFiniteInput)
        );
        assert_eq!(
            evaluate_resonant_point(&cfg, 100.0e6, bad, 0.0, false),
            Err(ResonantSweepError::NonFiniteInput)
        );
        assert_eq!(
            evaluate_resonant_point(&cfg, 100.0e6, 0.0, bad, false),
            Err(ResonantSweepError::NonFiniteInput)
        );
        assert_eq!(
            ResonantClockConfig { q_tank: bad, ..cfg }.validate(),
            Err(ResonantSweepError::NonFiniteInput)
        );
    }

    assert_eq!(
        ResonantClockConfig {
            nominal_frequency_hz: 0.0,
            ..cfg
        }
        .validate(),
        Err(ResonantSweepError::NonPositiveParameter)
    );
    assert_eq!(
        ResonantClockConfig { vdd_v: -0.5, ..cfg }.validate(),
        Err(ResonantSweepError::NonPositiveParameter)
    );
    assert_eq!(
        ResonantClockConfig {
            nominal_load_f: 0.0,
            ..cfg
        }
        .validate(),
        Err(ResonantSweepError::NonPositiveParameter)
    );
    assert_eq!(
        ResonantClockConfig {
            path_ohm: -0.01,
            ..cfg
        }
        .validate(),
        Err(ResonantSweepError::NegativeParameter)
    );
    assert_eq!(
        ResonantClockConfig {
            min_recovery_efficiency: 1.05,
            ..cfg
        }
        .validate(),
        Err(ResonantSweepError::InvalidMarginTarget)
    );
    assert_eq!(
        evaluate_resonant_point(&cfg, 0.0, 0.0, 0.0, false),
        Err(ResonantSweepError::NonPositiveParameter)
    );
    assert_eq!(
        evaluate_resonant_point(&cfg, 100.0e6, PI + 0.01, 0.0, false),
        Err(ResonantSweepError::InvalidPhaseSkew)
    );
    assert_eq!(
        evaluate_resonant_point(&cfg, 100.0e6, 0.0, -1.0, false),
        Err(ResonantSweepError::InvalidLoadMismatch)
    );
    assert_eq!(
        sweep_frequency(&cfg, &[], 0.0, 0.0),
        Err(ResonantSweepError::EmptySweep)
    );
    assert_eq!(
        sweep_phase_skew(&cfg, 100.0e6, &[], 0.0),
        Err(ResonantSweepError::EmptySweep)
    );
    assert_eq!(
        sweep_load_capacitance_mismatch(&cfg, 100.0e6, 0.0, &[]),
        Err(ResonantSweepError::EmptySweep)
    );
    let big = vec![100.0e6; MAX_SWEEP_POINTS + 1];
    assert_eq!(
        sweep_frequency(&cfg, &big, 0.0, 0.0),
        Err(ResonantSweepError::SweepTooLarge)
    );
}
