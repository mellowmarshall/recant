//! Integration tests for Clements MZI optical power, loss, fidelity, SNR, and sweeps.

use recant_sim::optical_budget::{
    MAX_SYMBOL_RATE_HZ, MAX_TOTAL_LOSS_DB, ModulatorTech, OpticalBudgetConfig, OpticalBudgetError,
    clements_mzi_count, evaluate_optical_budget, sweep_modulator_tech, sweep_optical_depth,
    sweep_symbol_rate, sweep_thermal_drift, verify_mesh_state_fidelity,
};
use recant_sim::photonic::MziNoiseModel;
use recant_sim::photonic_mesh::{MAX_PHOTONIC_MODES, MAX_PHOTONIC_STAGES};

#[test]
fn clements_mzi_count_matches_exact_combinatorics() {
    for n in [2_usize, 3, 4, 8, 16, 32, 64] {
        assert_eq!(clements_mzi_count(n, n).unwrap(), n * (n - 1) / 2);
    }
    assert_eq!(clements_mzi_count(8, 1).unwrap(), 4);
    assert_eq!(clements_mzi_count(8, 2).unwrap(), 7);
    assert_eq!(
        clements_mzi_count(1, 1),
        Err(OpticalBudgetError::InvalidModeCount)
    );
    assert_eq!(
        clements_mzi_count(MAX_PHOTONIC_MODES + 1, 4),
        Err(OpticalBudgetError::InvalidModeCount)
    );
    assert_eq!(
        clements_mzi_count(4, 0),
        Err(OpticalBudgetError::InvalidDepth)
    );
    assert_eq!(
        clements_mzi_count(4, MAX_PHOTONIC_STAGES + 1),
        Err(OpticalBudgetError::InvalidDepth)
    );
}

#[test]
fn insertion_loss_and_depth_monotonically_increase_laser_power() {
    let base = OpticalBudgetConfig::clements_unitary(ModulatorTech::ThermoOpticSi, 8, 10.0e9);
    let mut prev_laser = 0.0;
    let mut prev_loss = -1.0;
    for loss_db in [0.05, 0.15, 0.30, 0.60, 1.20] {
        let mut cfg = base;
        cfg.noise.mzi_insertion_loss_db = loss_db;
        let m = evaluate_optical_budget(&cfg).expect("valid budget");
        assert!(m.total_loss_db > prev_loss);
        assert!(m.p_laser_wallplug_w > prev_laser);
        assert!(m.p_total_w.is_finite() && m.e_op_j.is_finite() && m.snr_db.is_finite());
        prev_loss = m.total_loss_db;
        prev_laser = m.p_laser_wallplug_w;
    }

    let depth_pts = sweep_optical_depth(&base, &[2, 4, 8, 16, 32]).expect("depth sweep");
    assert_eq!(depth_pts.len(), 5);
    for w in depth_pts.windows(2) {
        assert!(w[1].metrics.total_loss_db > w[0].metrics.total_loss_db);
        assert!(w[1].metrics.p_laser_wallplug_w > w[0].metrics.p_laser_wallplug_w);
        assert!(w[1].metrics.tof_latency_s > w[0].metrics.tof_latency_s);
        assert!(w[1].metrics.unitary_fidelity < w[0].metrics.unitary_fidelity);
    }
}

#[test]
fn symbol_rate_modulator_tech_and_thermal_drift_sweeps_obey_physics() {
    let base = OpticalBudgetConfig::clements_unitary(ModulatorTech::ThermoOpticSi, 8, 10.0e9);
    let rate_pts = sweep_symbol_rate(&base, &[1.0e8, 1.0e9, 10.0e9, 50.0e9]).expect("rate sweep");
    for w in rate_pts.windows(2) {
        assert!(w[1].metrics.throughput_ops_per_s > w[0].metrics.throughput_ops_per_s);
        assert!(w[1].metrics.e_op_j < w[0].metrics.e_op_j);
        assert!(w[1].metrics.latency_s < w[0].metrics.latency_s);
    }

    let techs = sweep_modulator_tech(
        &base,
        &[
            ModulatorTech::ThermoOpticSi,
            ModulatorTech::ElectroOpticLiNbO3,
        ],
    )
    .expect("tech sweep");
    assert_eq!(techs.len(), 2);
    let si = techs[0];
    let ln = techs[1];
    assert!(ln.p_tuning_w < si.p_tuning_w);
    assert!(ln.total_loss_db < si.total_loss_db);
    assert!(ln.e_op_j < si.e_op_j);
    assert!(ln.area_proxy_mm2 > si.area_proxy_mm2);

    let drift_si = sweep_thermal_drift(&base, &[0.0, 1.0, 3.0, 8.0]).expect("si drift");
    let drift_ln = sweep_thermal_drift(
        &base.with_tech(ModulatorTech::ElectroOpticLiNbO3),
        &[0.0, 1.0, 3.0, 8.0],
    )
    .expect("ln drift");
    for w in drift_si.windows(2) {
        assert!(w[1].metrics.unitary_fidelity < w[0].metrics.unitary_fidelity);
        assert!(w[1].metrics.snr_db < w[0].metrics.snr_db);
    }
    assert!(
        drift_ln.last().unwrap().metrics.unitary_fidelity
            > drift_si.last().unwrap().metrics.unitary_fidelity
    );
}

#[test]
fn ideal_lossless_budget_has_unit_fidelity_and_finite_shot_noise_snr() {
    let mut cfg =
        OpticalBudgetConfig::clements_unitary(ModulatorTech::ElectroOpticLiNbO3, 4, 1.0e9);
    cfg.noise = MziNoiseModel::ideal();
    cfg.phase_noise_rms_rad = 0.0;
    cfg.edge_coupler_loss_db = 0.0;
    cfg.waveguide_loss_db_per_cm = 0.0;
    cfg.p_heater_per_mzi_w = 0.0;
    cfg.transceiver_energy_per_mode_j = 0.0;

    let m = evaluate_optical_budget(&cfg).expect("ideal budget");
    assert_eq!(m.total_loss_db, 0.0);
    assert_eq!(m.gate_fidelity_2x2, 1.0);
    assert_eq!(m.unitary_fidelity, 1.0);
    assert!(m.snr_db.is_finite() && m.snr_db > 40.0);
    assert!((m.p_laser_optical_w - m.p_rx_total_w).abs() < 1.0e-18);

    let mesh_fid = verify_mesh_state_fidelity(&cfg).expect("mesh fidelity");
    assert!((mesh_fid - 1.0).abs() < 1.0e-12);
}

#[test]
fn invalid_non_finite_negative_and_overflow_inputs_return_typed_errors() {
    let base = OpticalBudgetConfig::clements_unitary(ModulatorTech::ThermoOpticSi, 8, 10.0e9);

    let mut bad_nan = base;
    bad_nan.f_sym_hz = f64::NAN;
    assert_eq!(
        evaluate_optical_budget(&bad_nan),
        Err(OpticalBudgetError::NonFiniteInput)
    );

    let mut bad_inf = base;
    bad_inf.p_rx_min_w = f64::INFINITY;
    assert_eq!(
        evaluate_optical_budget(&bad_inf),
        Err(OpticalBudgetError::NonFiniteInput)
    );

    let mut bad_neg_rate = base;
    bad_neg_rate.f_sym_hz = -1.0;
    assert_eq!(
        evaluate_optical_budget(&bad_neg_rate),
        Err(OpticalBudgetError::NonPositiveParameter)
    );

    let mut bad_rate_max = base;
    bad_rate_max.f_sym_hz = MAX_SYMBOL_RATE_HZ * 2.0;
    assert_eq!(
        evaluate_optical_budget(&bad_rate_max),
        Err(OpticalBudgetError::SymbolRateOutOfRange)
    );

    let mut bad_wpe = base;
    bad_wpe.laser_wpe = 1.5;
    assert_eq!(
        evaluate_optical_budget(&bad_wpe),
        Err(OpticalBudgetError::InvalidWallPlugEfficiency)
    );

    let mut bad_wpe_zero = base;
    bad_wpe_zero.laser_wpe = 0.0;
    assert_eq!(
        evaluate_optical_budget(&bad_wpe_zero),
        Err(OpticalBudgetError::InvalidWallPlugEfficiency)
    );

    let mut bad_neg_heater = base;
    bad_neg_heater.p_heater_per_mzi_w = -1.0e-3;
    assert_eq!(
        evaluate_optical_budget(&bad_neg_heater),
        Err(OpticalBudgetError::NegativeParameter)
    );

    let mut huge_loss = base;
    huge_loss.edge_coupler_loss_db = MAX_TOTAL_LOSS_DB;
    assert_eq!(
        evaluate_optical_budget(&huge_loss),
        Err(OpticalBudgetError::LossBudgetOverflow)
    );

    let mut huge_heater = base;
    huge_heater.p_heater_per_mzi_w = f64::MAX;
    assert_eq!(
        evaluate_optical_budget(&huge_heater),
        Err(OpticalBudgetError::NumericOverflow)
    );

    let mut huge_rx = base;
    huge_rx.p_rx_min_w = f64::MAX;
    assert_eq!(
        evaluate_optical_budget(&huge_rx),
        Err(OpticalBudgetError::NumericOverflow)
    );

    assert_eq!(
        sweep_optical_depth(&base, &[]),
        Err(OpticalBudgetError::EmptySweep)
    );
    assert_eq!(
        sweep_symbol_rate(&base, &[]),
        Err(OpticalBudgetError::EmptySweep)
    );
    assert_eq!(
        sweep_modulator_tech(&base, &[]),
        Err(OpticalBudgetError::EmptySweep)
    );
    assert_eq!(
        sweep_thermal_drift(&base, &[]),
        Err(OpticalBudgetError::EmptySweep)
    );
}
