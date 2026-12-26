//! Single-FSR comb grid and linear thermal retuning of both ring banks.

use super::WdmConfig;

/// `[I]` Equal-spaced carriers and identical TX and RX rings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MrrMetrics {
    /// Resonator full width at half maximum, nanometres.
    pub fwhm_nm: f64,
    /// One free spectral range divided by the channel count, nanometres.
    pub channel_spacing_nm: f64,
    /// Worst-channel summed power leakage from up to four neighbours.
    pub xtalk_frac: f64,
    /// Uncompensated wavelength shift, nanometres.
    pub thermal_shift_nm: f64,
    /// Continuous tracking power per ring, watts.
    pub p_heater_ring_w: f64,
    /// Total TX and RX heater power, watts.
    pub p_heater_total_w: f64,
}

impl WdmConfig {
    /// Continuous tuning power for one ring and for both banks, watts.
    /// Linear tracking makes the value at one kelvin the exact W/K slope.
    pub(crate) fn heater_power_w(&self, delta_t_k: f64) -> (f64, f64) {
        let shift_nm = self.dlambda_dt_nm_per_k * delta_t_k;
        let ring_w = self.heater_power_per_fsr_w * (shift_nm / self.fsr_nm);
        (ring_w, 2.0 * self.num_channels as f64 * ring_w)
    }
}

/// The centre channel sees the most in-comb neighbours. Truncate each
/// side at two interferers and count each physical carrier at most once.
/// Track the full temperature excursion without resetting at resonance.
pub(super) fn evaluate(cfg: &WdmConfig) -> Result<MrrMetrics, &'static str> {
    let n = cfg.num_channels;
    let channel_spacing_nm = cfg.fsr_nm / n as f64;
    let fwhm_nm = cfg.lambda_center_nm / cfg.q_mrr;
    if !channel_spacing_nm.is_normal() || !fwhm_nm.is_normal() {
        return Err("invalid microring spectrum");
    }
    let mut xtalk_frac = 0.0;
    for offset in 1..=2 {
        let count = usize::from(n / 2 >= offset) + usize::from((n - 1) / 2 >= offset);
        let detuning = offset as f64 * channel_spacing_nm;
        let ratio = 2.0 * detuning / fwhm_nm;
        if count > 0 {
            if !ratio.powi(2).is_finite() {
                return Err("microring detuning overflow");
            }
            xtalk_frac += count as f64 / (1.0 + ratio.powi(2));
        }
    }
    if xtalk_frac >= 0.5 {
        return Err("overlapping WDM channels");
    }
    let thermal_shift_nm = cfg.dlambda_dt_nm_per_k * cfg.delta_t_k;
    let (p_heater_ring_w, p_heater_total_w) = cfg.heater_power_w(cfg.delta_t_k);
    if !thermal_shift_nm.is_finite() || !p_heater_total_w.is_finite() {
        return Err("thermal tracking overflow");
    }
    Ok(MrrMetrics {
        fwhm_nm,
        channel_spacing_nm,
        xtalk_frac,
        thermal_shift_nm,
        p_heater_ring_w,
        p_heater_total_w,
    })
}
