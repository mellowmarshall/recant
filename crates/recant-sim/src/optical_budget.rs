//! End-to-end Clements MZI optical power, insertion loss, fidelity, SNR, and sweeps.
//!
//! All quantities use SI base units (`J`, `W`, `s`, `Hz`, `dB`, `rad`, `K`).
//! Every preset constant in this module is an uncalibrated analytical estimate (`[I]`)
//! rather than measured silicon hardware.

mod types;

use std::f64::consts::PI;

use crate::photonic::{
    Complex, MziGate, MziMatrix2x2, MziNoiseModel, quantize_phase_rad, thermal_phase_drift_rad,
};
use crate::photonic_mesh::{
    MAX_MATRIX_MODES, MAX_PHOTONIC_MODES, MAX_PHOTONIC_STAGES, PhotonicMesh,
};
use crate::tank_sweep::MAX_SWEEP_POINTS;

pub use types::{
    MAX_SYMBOL_RATE_HZ, MAX_TOTAL_LOSS_DB, ModulatorTech, OpticalBudgetConfig, OpticalBudgetError,
    OpticalBudgetMetrics, OpticalBudgetPoint, PHOTON_ENERGY_1550NM_J, SPEED_OF_LIGHT_M_PER_S,
};

/// Exact number of programmable 2x2 MZIs in a Clements alternating mesh of `num_modes` and `optical_depth`.
///
/// When `optical_depth == num_modes`, this equals `num_modes * (num_modes - 1) / 2`.
pub fn clements_mzi_count(
    num_modes: usize,
    optical_depth: usize,
) -> Result<usize, OpticalBudgetError> {
    if !(2..=MAX_PHOTONIC_MODES).contains(&num_modes) {
        return Err(OpticalBudgetError::InvalidModeCount);
    }
    if !(1..=MAX_PHOTONIC_STAGES).contains(&optical_depth) {
        return Err(OpticalBudgetError::InvalidDepth);
    }
    let even_layers = optical_depth.div_ceil(2);
    let odd_layers = optical_depth / 2;
    let even_mzis = even_layers
        .checked_mul(num_modes / 2)
        .ok_or(OpticalBudgetError::IntegerOverflow)?;
    let odd_mzis = odd_layers
        .checked_mul((num_modes - 1) / 2)
        .ok_or(OpticalBudgetError::IntegerOverflow)?;
    even_mzis
        .checked_add(odd_mzis)
        .ok_or(OpticalBudgetError::IntegerOverflow)
}

fn single_gate_hilbert_schmidt_fidelity(noise: &MziNoiseModel) -> Result<f64, OpticalBudgetError> {
    let lossless_noise = MziNoiseModel {
        mzi_insertion_loss_db: 0.0,
        crossing_loss_db: 0.0,
        idle_waveguide_loss_db: 0.0,
        ..*noise
    };
    let gate = MziGate::splitter(0, 1);
    let ideal = MziMatrix2x2::from_gate(&gate, &MziNoiseModel::ideal())?;
    let noisy = MziMatrix2x2::from_gate(&gate, &lossless_noise)?;
    let mut trace = Complex::zero();
    for r in 0..2 {
        for c in 0..2 {
            trace = trace + ideal.entries[r][c].conj() * noisy.entries[r][c];
        }
    }
    let f = (trace.norm_sq() / 4.0).clamp(0.0, 1.0);
    if !f.is_finite() {
        return Err(OpticalBudgetError::NonFiniteInput);
    }
    Ok(f)
}

/// Evaluate the end-to-end Clements MZI optical power, loss, latency, fidelity, and SNR budget.
pub fn evaluate_optical_budget(
    cfg: &OpticalBudgetConfig,
) -> Result<OpticalBudgetMetrics, OpticalBudgetError> {
    cfg.validate()?;
    let mzi_count = clements_mzi_count(cfg.num_modes, cfg.optical_depth)?;
    let depth_f = cfg.optical_depth as f64;
    let modes_f = cfg.num_modes as f64;
    let mzi_f = mzi_count as f64;

    let mesh_loss_db = depth_f * cfg.noise.mzi_insertion_loss_db;
    let optical_path_cm = depth_f * cfg.stage_pitch_cm;
    let coupler_waveguide_loss_db =
        2.0 * cfg.edge_coupler_loss_db + cfg.waveguide_loss_db_per_cm * optical_path_cm;
    let crossing_loss_db = (cfg.crossings_per_path as f64) * cfg.noise.crossing_loss_db;
    let total_loss_db = mesh_loss_db + coupler_waveguide_loss_db + crossing_loss_db;
    if !total_loss_db.is_finite() || total_loss_db > MAX_TOTAL_LOSS_DB {
        return Err(OpticalBudgetError::LossBudgetOverflow);
    }

    let linear_loss = 10.0_f64.powf(total_loss_db / 10.0);
    if !linear_loss.is_finite() {
        return Err(OpticalBudgetError::LossBudgetOverflow);
    }
    let p_rx_total_w = cfg.p_rx_min_w * modes_f;
    let p_laser_optical_w = p_rx_total_w * linear_loss;
    let p_laser_wallplug_w = p_laser_optical_w / cfg.laser_wpe;
    let p_tuning_w = cfg.p_heater_per_mzi_w * mzi_f;
    let p_transceiver_w = cfg.transceiver_energy_per_mode_j * modes_f * cfg.f_sym_hz;
    let p_total_w = p_laser_wallplug_w + p_tuning_w + p_transceiver_w;
    let throughput_ops_per_s = cfg.f_sym_hz * mzi_f;
    let e_op_j = p_total_w / throughput_ops_per_s;

    let optical_path_m = optical_path_cm * 1.0e-2;
    let tof_latency_s = (cfg.group_index * optical_path_m) / SPEED_OF_LIGHT_M_PER_S;
    let latency_s = tof_latency_s + (1.0 / cfg.f_sym_hz) + cfg.eo_oe_latency_s;

    let gate_fidelity_2x2 = single_gate_hilbert_schmidt_fidelity(&cfg.noise)?;
    let thermal_drift_rad =
        thermal_phase_drift_rad(cfg.noise.d_phi_d_t_rad_per_k, cfg.noise.delta_temp_k)?;
    let dac_rms_rad = match cfg.noise.phase_dac_bits {
        None => 0.0,
        Some(bits) => {
            let q = quantize_phase_rad(0.0, Some(bits))?;
            let step = (2.0 * PI) / ((1_u64 << bits) as f64);
            q.abs() + step / 12.0_f64.sqrt()
        }
    };
    let phase_err_sq = cfg.noise.delta_theta_rad.powi(2)
        + cfg.noise.delta_phi_rad.powi(2)
        + thermal_drift_rad.powi(2)
        + cfg.phase_noise_rms_rad.powi(2)
        + dac_rms_rad.powi(2);
    let coupler_err_sq =
        (cfg.noise.coupler_in_split - 0.5).powi(2) + (cfg.noise.coupler_out_split - 0.5).powi(2);
    let per_stage_infidelity = 0.5 * phase_err_sq + 2.0 * coupler_err_sq;
    let unitary_fidelity = (-depth_f * per_stage_infidelity).exp().clamp(0.0, 1.0);

    let p_shot_w = PHOTON_ENERGY_1550NM_J * cfg.f_sym_hz;
    let p_sig_w = cfg.p_rx_min_w * unitary_fidelity;
    let p_noise_w =
        cfg.p_rx_min_w * ((1.0 - unitary_fidelity) + cfg.noise.detector_noise_floor) + p_shot_w;
    let snr_lin = (p_sig_w / p_noise_w).max(1.0e-30);
    let snr_db = 10.0 * snr_lin.log10();
    let area_proxy_mm2 = mzi_f * cfg.area_per_mzi_mm2;

    let outputs = [
        mesh_loss_db,
        coupler_waveguide_loss_db,
        crossing_loss_db,
        total_loss_db,
        p_rx_total_w,
        p_laser_optical_w,
        p_laser_wallplug_w,
        p_tuning_w,
        p_transceiver_w,
        p_total_w,
        throughput_ops_per_s,
        e_op_j,
        tof_latency_s,
        latency_s,
        gate_fidelity_2x2,
        unitary_fidelity,
        snr_db,
        area_proxy_mm2,
    ];
    if outputs.iter().any(|v| !v.is_finite()) {
        return Err(OpticalBudgetError::NumericOverflow);
    }

    Ok(OpticalBudgetMetrics {
        num_modes: cfg.num_modes,
        optical_depth: cfg.optical_depth,
        mzi_count,
        tech: cfg.tech,
        mesh_loss_db,
        coupler_waveguide_loss_db,
        crossing_loss_db,
        total_loss_db,
        p_rx_total_w,
        p_laser_optical_w,
        p_laser_wallplug_w,
        p_tuning_w,
        p_transceiver_w,
        p_total_w,
        f_sym_hz: cfg.f_sym_hz,
        throughput_ops_per_s,
        e_op_j,
        tof_latency_s,
        latency_s,
        gate_fidelity_2x2,
        unitary_fidelity,
        snr_db,
        area_proxy_mm2,
    })
}

/// Cross-check dual-rail state fidelity directly through [`PhotonicMesh::clements_dual_rail`].
pub fn verify_mesh_state_fidelity(cfg: &OpticalBudgetConfig) -> Result<f64, OpticalBudgetError> {
    cfg.validate()?;
    if !cfg.num_modes.is_multiple_of(2) || cfg.num_modes > MAX_MATRIX_MODES {
        return Err(OpticalBudgetError::InvalidModeCount);
    }
    let num_bits = cfg.num_modes / 2;
    let mesh = PhotonicMesh::clements_dual_rail(
        num_bits,
        cfg.optical_depth,
        PI,
        PI,
        cfg.crossings_per_path > 0,
    )?;
    let bits: Vec<bool> = (0..num_bits).map(|i| i % 2 == 1).collect();
    let report = mesh.evaluate_dual_rail(&bits, &bits, &cfg.noise)?;
    if !report.state_fidelity.is_finite() {
        return Err(OpticalBudgetError::NonFiniteInput);
    }
    Ok(report.state_fidelity)
}

fn check_sweep_len(len: usize) -> Result<(), OpticalBudgetError> {
    if len == 0 {
        return Err(OpticalBudgetError::EmptySweep);
    }
    if len > MAX_SWEEP_POINTS {
        return Err(OpticalBudgetError::SweepTooLarge);
    }
    Ok(())
}

/// Deterministically sweep optical stage depth over `depths`.
pub fn sweep_optical_depth(
    base: &OpticalBudgetConfig,
    depths: &[usize],
) -> Result<Vec<OpticalBudgetPoint>, OpticalBudgetError> {
    check_sweep_len(depths.len())?;
    let mut out = Vec::with_capacity(depths.len());
    for &depth in depths {
        let mut cfg = *base;
        cfg.optical_depth = depth;
        let metrics = evaluate_optical_budget(&cfg)?;
        out.push(OpticalBudgetPoint {
            parameter_value: depth as f64,
            metrics,
        });
    }
    Ok(out)
}

/// Deterministically sweep optical symbol rate `rates_hz` (Hz).
pub fn sweep_symbol_rate(
    base: &OpticalBudgetConfig,
    rates_hz: &[f64],
) -> Result<Vec<OpticalBudgetPoint>, OpticalBudgetError> {
    check_sweep_len(rates_hz.len())?;
    let mut out = Vec::with_capacity(rates_hz.len());
    for &rate_hz in rates_hz {
        let mut cfg = *base;
        cfg.f_sym_hz = rate_hz;
        let metrics = evaluate_optical_budget(&cfg)?;
        out.push(OpticalBudgetPoint {
            parameter_value: rate_hz,
            metrics,
        });
    }
    Ok(out)
}

/// Deterministically evaluate the budget across modulator technologies (`techs`).
pub fn sweep_modulator_tech(
    base: &OpticalBudgetConfig,
    techs: &[ModulatorTech],
) -> Result<Vec<OpticalBudgetMetrics>, OpticalBudgetError> {
    check_sweep_len(techs.len())?;
    let mut out = Vec::with_capacity(techs.len());
    for &tech in techs {
        let cfg = base.with_tech(tech);
        out.push(evaluate_optical_budget(&cfg)?);
    }
    Ok(out)
}

/// Deterministically sweep global temperature excursion `delta_temps_k` (K).
pub fn sweep_thermal_drift(
    base: &OpticalBudgetConfig,
    delta_temps_k: &[f64],
) -> Result<Vec<OpticalBudgetPoint>, OpticalBudgetError> {
    check_sweep_len(delta_temps_k.len())?;
    let mut out = Vec::with_capacity(delta_temps_k.len());
    for &dt_k in delta_temps_k {
        let mut cfg = *base;
        cfg.noise.delta_temp_k = dt_k;
        let metrics = evaluate_optical_budget(&cfg)?;
        out.push(OpticalBudgetPoint {
            parameter_value: dt_k,
            metrics,
        });
    }
    Ok(out)
}
