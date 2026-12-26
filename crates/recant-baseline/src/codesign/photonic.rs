//! Photonic Clements MZI analytical link-budget evaluation for `recant-baseline::codesign` `[I]`.

use std::f64::consts::PI;

use crate::codesign::{ArchMetrics, CodesignArch, CodesignConfig, CodesignError};
use crate::crossover::{BATCH, Kernel};

const SPEED_OF_LIGHT_M_PER_S: f64 = 299_792_458.0;
const PHOTON_ENERGY_1550NM_J: f64 = 1.281_577_92e-19;
const MAX_TOTAL_LOSS_DB: f64 = 250.0;

/// Photonic modulator technology kind evaluated by the co-design model `[I]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModulatorKind {
    /// Silicon thermo-optic heater phase shifter `[I]`.
    ThermoOpticSi,
    /// Thin-film lithium niobate electro-optic Pockels phase shifter `[I]`.
    ElectroOpticLiNbO3,
}

impl ModulatorKind {
    const fn heater_w(self) -> f64 {
        match self {
            Self::ThermoOpticSi => 15.0e-3,
            Self::ElectroOpticLiNbO3 => 50.0e-6,
        }
    }

    const fn mzi_loss_db(self) -> f64 {
        match self {
            Self::ThermoOpticSi => 0.15,
            Self::ElectroOpticLiNbO3 => 0.08,
        }
    }

    const fn wg_loss_db_per_cm(self) -> f64 {
        match self {
            Self::ThermoOpticSi => 1.5,
            Self::ElectroOpticLiNbO3 => 0.3,
        }
    }

    const fn stage_pitch_cm(self) -> f64 {
        match self {
            Self::ThermoOpticSi => 0.020,
            Self::ElectroOpticLiNbO3 => 0.080,
        }
    }

    const fn d_phi_d_t(self) -> f64 {
        match self {
            Self::ThermoOpticSi => 0.075,
            Self::ElectroOpticLiNbO3 => 0.008,
        }
    }

    const fn group_index(self) -> f64 {
        match self {
            Self::ThermoOpticSi => 4.2,
            Self::ElectroOpticLiNbO3 => 2.25,
        }
    }

    const fn area_per_mzi_mm2(self) -> f64 {
        match self {
            Self::ThermoOpticSi => 0.012,
            Self::ElectroOpticLiNbO3 => 0.060,
        }
    }
}

pub(super) fn kernel_photonic_spec(kernel: Kernel) -> (usize, bool) {
    match kernel {
        Kernel::LiftQ16 => (4, true),
        Kernel::LiftQ32 => (8, true),
        Kernel::Haar4x32 => (8, true),
        Kernel::Haar8x16 => (16, true),
        Kernel::Residual4x32 => (8, false),
        Kernel::Residual8x16 => (16, false),
    }
}

pub(super) fn eval_photonic(
    cfg: &CodesignConfig,
    kind: ModulatorKind,
    num_modes: usize,
) -> Result<(ArchMetrics, f64, f64), CodesignError> {
    let depth = num_modes;
    let mzi_count = num_modes * (num_modes - 1) / 2;
    let depth_f = depth as f64;
    let modes_f = num_modes as f64;
    let mzi_f = mzi_count as f64;
    let mesh_loss_db = depth_f * kind.mzi_loss_db();
    let path_cm = depth_f * kind.stage_pitch_cm();
    let total_loss_db = mesh_loss_db + 3.0 + kind.wg_loss_db_per_cm() * path_cm;
    if !total_loss_db.is_finite() || total_loss_db > MAX_TOTAL_LOSS_DB {
        return Err(CodesignError::LossBudgetOverflow);
    }
    let linear_loss = 10.0_f64.powf(total_loss_db / 10.0);
    let p_rx_total = cfg.photonic_p_rx_min_w * modes_f;
    let p_laser_wp = (p_rx_total * linear_loss) / cfg.photonic_laser_wpe;
    let p_tuning = kind.heater_w() * mzi_f;
    let e_txrx_per_mode = 80.0e-15;
    let p_txrx = e_txrx_per_mode * modes_f * cfg.photonic_symbol_rate_hz;
    let p_static = p_laser_wp + p_tuning;
    let p_total = p_static + p_txrx;
    let throughput = mzi_f * cfg.photonic_symbol_rate_hz;
    let e_op = p_total / throughput;
    let tof_s = (kind.group_index() * path_cm * 1.0e-2) / SPEED_OF_LIGHT_M_PER_S;
    let batch_window_s = (BATCH as f64) / cfg.photonic_symbol_rate_hz;
    let batch_latency_s = tof_s + batch_window_s + 0.15e-9;
    let total_energy_j = p_total * batch_window_s;

    let thermal_drift = kind.d_phi_d_t() * cfg.photonic_delta_temp_k;
    let dac_rms = (2.0 * PI / 1024.0) / 12.0_f64.sqrt();
    let phase_err_sq = thermal_drift.powi(2) + 0.005_f64.powi(2) + dac_rms.powi(2);
    let coupler_err_sq = 2.0 * 0.005_f64.powi(2);
    let fidelity = (-depth_f * (0.5 * phase_err_sq + 2.0 * coupler_err_sq))
        .exp()
        .clamp(0.0, 1.0);
    let p_shot = PHOTON_ENERGY_1550NM_J * cfg.photonic_symbol_rate_hz;
    let p_noise = cfg.photonic_p_rx_min_w * ((1.0 - fidelity) + 1.0e-5) + p_shot;
    let snr_db = 10.0
        * ((cfg.photonic_p_rx_min_w * fidelity) / p_noise)
            .max(1.0e-30)
            .log10();
    let area_proxy_mm2 = mzi_f * kind.area_per_mzi_mm2();
    let e_floor = (e_txrx_per_mode * modes_f) / mzi_f;

    let computed = [
        linear_loss,
        p_rx_total,
        p_laser_wp,
        p_tuning,
        p_txrx,
        p_static,
        p_total,
        throughput,
        e_op,
        tof_s,
        batch_window_s,
        batch_latency_s,
        total_energy_j,
        thermal_drift,
        phase_err_sq,
        fidelity,
        p_shot,
        p_noise,
        snr_db,
        area_proxy_mm2,
        e_floor,
    ];
    if computed.iter().any(|v| !v.is_finite())
        || !(e_op > 0.0 && batch_latency_s > 0.0 && p_total > 0.0 && total_energy_j > 0.0)
    {
        return Err(CodesignError::NumericOverflow);
    }

    let metrics = ArchMetrics {
        arch: match kind {
            ModulatorKind::ThermoOpticSi => CodesignArch::PhotonicClementsSi,
            ModulatorKind::ElectroOpticLiNbO3 => CodesignArch::PhotonicClementsLn,
        },
        energy_per_op_j: e_op,
        total_energy_j,
        latency_s: batch_latency_s,
        power_w: p_total,
        fidelity,
        area_proxy_mm2,
        mode_count: Some(num_modes),
        mzi_count: Some(mzi_count),
        insertion_loss_db: Some(total_loss_db),
        snr_db: Some(snr_db),
        calibrated: false,
        provenance_tag: "[I]",
    };
    Ok((metrics, p_static, e_floor))
}
