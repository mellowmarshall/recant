//! Fast `[I] UNCALIBRATED` analytical Elmore skew, phase-load variance,
//! resonant frequency detuning, and adiabatic recovery estimators.

use std::f64::consts::PI;

use super::model::{HTreeSpec, ResonantTankSpec, ScheduleCandidate, SignoffBenchmark};
use super::{ANALYTICAL_PROVENANCE, SignoffError};

/// Fast analytical electrical estimates (`[I] UNCALIBRATED`) for one schedule candidate.
#[derive(Debug, Clone, PartialEq)]
pub struct AnalyticalMetrics {
    /// Explicit calibration provenance (`"[I] UNCALIBRATED"`).
    pub provenance: &'static str,
    /// Mean phase switching capacitance across all phases, farads.
    pub mean_phase_cap_f: f64,
    /// Minimum phase switching capacitance across all phases, farads.
    pub min_phase_cap_f: f64,
    /// Maximum phase switching capacitance across all phases, farads.
    pub max_phase_cap_f: f64,
    /// Population variance of phase switching capacitances, F^2.
    pub phase_load_variance_f2: f64,
    /// Population standard deviation of phase switching capacitances, farads.
    pub phase_load_std_f: f64,
    /// Phase-load modulation depth `(max - min) / (max + min)`.
    pub modulation_depth: f64,
    /// Peak-to-mean phase switching load ratio `max / mean`.
    pub peak_to_mean_load: f64,
    /// Distributed H-tree Elmore delay per phase (primary followed by secondary), ps.
    pub elmore_delays_ps: Vec<f64>,
    /// Worst-case H-tree leaf Elmore skew `max(tau) - min(tau)`, ps.
    pub elmore_skew_ps: f64,
    /// Worst-case fractional resonant frequency detuning `max |f_p - f_clk| / f_clk`.
    pub max_detuning_frac: f64,
    /// Analytical recovery efficiency. Negative values mean losses exceed reference energy.
    pub analytical_eta_recovery: f64,
    /// Analytical per-cycle dissipation across all islands and hybrid bridges, fJ.
    pub analytical_dissipation_fj: f64,
    /// Analytical supply current peak-to-average ripple ratio (`PAPR`).
    pub analytical_ripple_papr: f64,
}

struct IslandSummary {
    delays_s: Vec<f64>,
    detuning_signed: Vec<f64>,
    phase_losses_j: Vec<f64>,
    cmos_ref_j: f64,
}

fn evaluate_island(
    tank: &ResonantTankSpec,
    htree: &HTreeSpec,
    loads: &[f64],
) -> Result<IslandSummary, SignoffError> {
    let n = loads.len() as f64;
    let c_mean = loads.iter().sum::<f64>() / n;
    let vdd2 = tank.vdd_v * tank.vdd_v;
    let mut delays_s = Vec::with_capacity(loads.len());
    let mut detuning_signed = Vec::with_capacity(loads.len());
    let mut phase_losses_j = Vec::with_capacity(loads.len());
    let mut cmos_ref_j = 0.0_f64;

    for &cp in loads {
        let c_tot = tank.c_ballast_f + htree.c_wire_f + cp;
        let tau = htree.elmore_delay_s(cp);
        let f_p = 1.0 / (2.0 * PI * (tank.l_tank_h * c_tot).sqrt());
        let df_signed = (f_p - tank.freq_hz) / tank.freq_hz;
        let e_coil = 0.5 * PI * PI * tank.freq_hz * tank.r_coil_ohm * c_tot * c_tot * vdd2;
        let c_wire_eff = 0.5 * htree.c_wire_f + cp;
        let e_tree =
            0.5 * PI * PI * tank.freq_hz * htree.r_tree_ohm * c_wire_eff * c_wire_eff * vdd2;
        let e_sw = if cp > 0.0 {
            0.5 * PI * PI * tank.freq_hz * tank.r_switch_ohm * c_mean * cp * vdd2
        } else {
            0.0
        };
        let dtheta = (PI * df_signed.abs()).min(0.5 * PI);
        let dv_det = 0.5 * tank.vdd_v * dtheta.sin();
        let e_det = c_tot * dv_det * dv_det;
        let e_total = e_coil + e_tree + e_sw + e_det;
        if !e_total.is_finite() || !tau.is_finite() || !df_signed.is_finite() {
            return Err(SignoffError::InvalidParameter {
                field: "analytical",
                detail: "non-finite analytical energy or delay value".into(),
            });
        }
        delays_s.push(tau);
        detuning_signed.push(df_signed);
        phase_losses_j.push(e_total);
        cmos_ref_j += c_tot * vdd2;
    }

    Ok(IslandSummary {
        delays_s,
        detuning_signed,
        phase_losses_j,
        cmos_ref_j,
    })
}

/// Compute fast `[I] UNCALIBRATED` analytical electrical metrics for `candidate`.
pub fn analyze_candidate(
    bench: &SignoffBenchmark,
    candidate: &ScheduleCandidate,
) -> Result<AnalyticalMetrics, SignoffError> {
    bench.validate()?;
    bench.validate_candidate(candidate)?;

    let primary = evaluate_island(&bench.tank, &bench.htree, &candidate.c_phase_f)?;
    let mut all_loads = candidate.c_phase_f.clone();
    let mut all_delays_s = primary.delays_s.clone();
    let mut all_detuning: Vec<f64> = primary.detuning_signed.iter().map(|d| d.abs()).collect();
    let mut all_losses = primary.phase_losses_j.clone();
    let mut cmos_ref_j = primary.cmos_ref_j;
    let mut bridge_loss_j = 0.0_f64;

    if let Some(hb) = &bench.hybrid_bridge {
        let secondary = evaluate_island(
            &hb.secondary_tank,
            &hb.secondary_htree,
            &candidate.secondary_c_phase_f,
        )?;
        cmos_ref_j += secondary.cmos_ref_j;
        let p_cnt = bench.family.phase_count();
        let ratio = hb.secondary_family.phase_count() / p_cnt;
        let period = 1.0 / bench.tank.freq_hz;
        let vdd2 = bench.tank.vdd_v * bench.tank.vdd_v;
        for k in 0..p_cnt {
            let b_idx = k * ratio;
            let dtau = (primary.delays_s[k] - secondary.delays_s[b_idx]).abs();
            let ddet = (primary.detuning_signed[k] - secondary.detuning_signed[b_idx]).abs();
            let dphi = (2.0 * PI * bench.tank.freq_hz * dtau + PI * ddet).min(0.5 * PI);
            let v_diff = 0.5 * bench.tank.vdd_v * dphi.sin();
            let e_circ = 0.5 * (v_diff * v_diff / hb.r_bridge_ohm) * period;
            let e_cap = 0.5
                * PI
                * PI
                * bench.tank.freq_hz
                * hb.r_bridge_ohm
                * hb.c_bridge_f
                * hb.c_bridge_f
                * vdd2;
            bridge_loss_j += e_circ + e_cap;
            cmos_ref_j += hb.c_bridge_f * vdd2;
        }
        all_loads.extend_from_slice(&candidate.secondary_c_phase_f);
        all_delays_s.extend_from_slice(&secondary.delays_s);
        all_detuning.extend(secondary.detuning_signed.iter().map(|d| d.abs()));
        all_losses.extend_from_slice(&secondary.phase_losses_j);
    }

    let n = all_loads.len() as f64;
    let mean_phase_cap_f = all_loads.iter().sum::<f64>() / n;
    let min_phase_cap_f = all_loads.iter().copied().fold(f64::INFINITY, f64::min);
    let max_phase_cap_f = all_loads.iter().copied().fold(0.0_f64, f64::max);
    let phase_load_variance_f2 = if min_phase_cap_f == max_phase_cap_f {
        0.0
    } else {
        all_loads
            .iter()
            .map(|c| (c - mean_phase_cap_f).powi(2))
            .sum::<f64>()
            / n
    };
    let phase_load_std_f = phase_load_variance_f2.sqrt();
    let modulation_depth = if min_phase_cap_f == max_phase_cap_f {
        0.0
    } else {
        (max_phase_cap_f - min_phase_cap_f) / (max_phase_cap_f + min_phase_cap_f)
    };
    let peak_to_mean_load = max_phase_cap_f / mean_phase_cap_f;
    let elmore_delays_ps: Vec<f64> = all_delays_s.iter().map(|t| t * 1e12).collect();
    let min_tau = elmore_delays_ps
        .iter()
        .copied()
        .fold(f64::INFINITY, f64::min);
    let max_tau = elmore_delays_ps.iter().copied().fold(0.0_f64, f64::max);
    let elmore_skew_ps = (max_tau - min_tau).max(0.0);
    let max_detuning_frac = all_detuning.iter().copied().fold(0.0_f64, f64::max);

    let total_loss_j = all_losses.iter().sum::<f64>() + bridge_loss_j;
    let analytical_eta_recovery = 1.0 - total_loss_j / cmos_ref_j;
    if !analytical_eta_recovery.is_finite() {
        return Err(SignoffError::InvalidParameter {
            field: "analytical_eta_recovery",
            detail: "non-finite analytical energy recovery".into(),
        });
    }
    let analytical_dissipation_fj = total_loss_j * 1e15;
    let mean_phase_loss = all_losses.iter().sum::<f64>() / all_losses.len() as f64;
    let max_phase_loss = all_losses.iter().copied().fold(0.0_f64, f64::max);
    let pulse_overlap = 1.0 / (all_losses.len() as f64 * 0.055);
    let analytical_ripple_papr = pulse_overlap * (max_phase_loss / mean_phase_loss.max(1e-30));

    Ok(AnalyticalMetrics {
        provenance: ANALYTICAL_PROVENANCE,
        mean_phase_cap_f,
        min_phase_cap_f,
        max_phase_cap_f,
        phase_load_variance_f2,
        phase_load_std_f,
        modulation_depth,
        peak_to_mean_load,
        elmore_delays_ps,
        elmore_skew_ps,
        max_detuning_frac,
        analytical_eta_recovery,
        analytical_dissipation_fj,
        analytical_ripple_papr,
    })
}
