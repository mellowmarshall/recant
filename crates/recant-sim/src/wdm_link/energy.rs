//! Per-bit energy and equal-energy lengths for two pump policies.

use super::WdmConfig;
use crate::optical_budget::MAX_TOTAL_LOSS_DB;
use std::f64::consts::LN_10;

/// `[I]` Optical energy ledger and repeatered copper comparison.
#[derive(Debug, Clone, PartialEq)]
pub struct EnergyMetrics {
    /// Fixed electrical laser cost shared across all channels, J/bit.
    pub e_laser_j_per_bit: f64,
    /// Both tuned ring banks, J/bit.
    pub e_heater_j_per_bit: f64,
    /// Random OOK switching, J/bit.
    pub e_mod_j_per_bit: f64,
    /// Receiver electronics, J/bit.
    pub e_rx_j_per_bit: f64,
    /// Sum at the specified pump, J/bit.
    pub e_total_j_per_bit: f64,
    /// Fixed-pump energy for 32 bits, joules.
    pub e_word_32b_j: f64,
    /// Repeatered copper energy at the specified length, J/bit.
    pub e_elec_j_per_bit: f64,
    /// Nonnegative equality length at fixed pump, mm. Independent of BER.
    pub crossover_length_mm: Option<f64>,
    /// Total J/bit with pump adjusted to exactly meet the target BER.
    pub e_min_pump_j_per_bit: f64,
    /// All nonnegative equality lengths within the loss budget when
    /// the pump tracks sensitivity, mm, in increasing order.
    pub min_pump_crossovers_mm: Vec<f64>,
}

/// Locate both branches of the exponential-versus-linear equation.
/// With x = kL, F(x) = laser₀ exp(x) + offset − slope x/k is convex.
/// For g = slope/k and d = offset/g, x = d − W(−laser₀ exp(d)/g).
/// Evaluate the two real branches by bracketing F at its exact minimum.
/// This avoids forming exp(d), which can overflow even for small roots.
fn scaled_roots(
    laser: f64,
    offset: f64,
    slope: f64,
    k: f64,
    max_x: f64,
) -> Result<Vec<f64>, &'static str> {
    if k == 0.0 {
        let root = (laser + offset) / slope;
        return Ok((root >= 0.0).then_some(root).into_iter().collect());
    }
    let gradient = slope / k;
    let minimum = (gradient.ln() - laser.ln()).clamp(0.0, max_x);
    let difference = |x: f64| (laser + offset) + laser * x.exp_m1() - gradient * x;
    let scale = (laser * minimum.exp())
        .max(offset.abs())
        .max(gradient * minimum);
    if minimum > 0.0
        && minimum < max_x
        && scale.is_finite()
        && difference(minimum).abs() <= 8.0 * f64::EPSILON * scale
    {
        return Ok(vec![minimum / k]);
    }
    let mut roots = Vec::new();
    for (mut left, mut right) in [(0.0, minimum), (minimum, max_x)] {
        let (a, b) = (difference(left), difference(right));
        if !a.is_finite() || !b.is_finite() {
            return Err("minimum-pump crossover overflow");
        }
        if a == 0.0 {
            roots.push(left / k);
        }
        if b == 0.0 {
            roots.push(right / k);
        }
        if a == 0.0 || b == 0.0 || a.signum() == b.signum() {
            continue;
        }
        for _ in 0..1100 {
            let mid = left.midpoint(right);
            if mid == left || mid == right {
                break;
            }
            if difference(mid).signum() == a.signum() {
                left = mid;
            } else {
                right = mid;
            }
        }
        let x = left.midpoint(right);
        if difference(x).abs() > 1e-12 * (laser * x.exp()).max(offset.abs()).max(gradient * x) {
            return Err("unresolved minimum-pump crossover");
        }
        roots.push(x / k);
    }
    roots.dedup();
    Ok(roots)
}

pub(super) fn evaluate(
    cfg: &WdmConfig,
    pump: f64,
    heater: f64,
    required: f64,
    fixed_loss: f64,
) -> Result<EnergyMetrics, &'static str> {
    let throughput = cfg.num_channels as f64 * cfg.bit_rate_hz;
    let e_laser_j_per_bit = pump / throughput;
    let e_heater_j_per_bit = heater / throughput;
    let e_mod_j_per_bit = 0.25 * cfg.c_mod_f * cfg.v_pp.powi(2);
    let e_rx_j_per_bit = cfg.p_rx_elec_per_ch_w / cfg.bit_rate_hz;
    let other = e_heater_j_per_bit + e_mod_j_per_bit + e_rx_j_per_bit;
    let e_total_j_per_bit = e_laser_j_per_bit + other;
    let e_word_32b_j = 32.0 * e_total_j_per_bit;
    let slope = cfg.e_elec_j_per_bit_per_mm;
    let e_elec_j_per_bit = cfg.e_elec_fixed_j_per_bit + slope * cfg.length_mm;
    let crossing = (e_total_j_per_bit - cfg.e_elec_fixed_j_per_bit) / slope;
    let k = (LN_10 / 100.0) * cfg.waveguide_loss_db_per_cm;
    let max_x = (MAX_TOTAL_LOSS_DB - fixed_loss) * (LN_10 / 10.0);
    let laser = required * 10.0_f64.powf((fixed_loss + cfg.flatness_penalty_db) / 10.0)
        / (cfg.comb_conversion_eff * cfg.wall_plug_eff * cfg.bit_rate_hz);
    let e_min_pump_j_per_bit = other + laser * (k * cfg.length_mm).exp();
    if !laser.is_normal()
        || !e_laser_j_per_bit.is_normal()
        || !e_mod_j_per_bit.is_normal()
        || ![
            crossing,
            e_elec_j_per_bit,
            e_word_32b_j,
            e_min_pump_j_per_bit,
        ]
        .iter()
        .all(|v| v.is_finite())
    {
        return Err("WDM energy overflow");
    }
    let min_pump_crossovers_mm =
        scaled_roots(laser, other - cfg.e_elec_fixed_j_per_bit, slope, k, max_x)?;
    if !min_pump_crossovers_mm.iter().all(|v| v.is_finite()) {
        return Err("non-finite crossover distance");
    }
    Ok(EnergyMetrics {
        e_laser_j_per_bit,
        e_heater_j_per_bit,
        e_mod_j_per_bit,
        e_rx_j_per_bit,
        e_total_j_per_bit,
        e_word_32b_j,
        e_elec_j_per_bit,
        crossover_length_mm: (crossing >= 0.0).then_some(crossing),
        e_min_pump_j_per_bit,
        min_pump_crossovers_mm,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scaled_crossover_tangent_and_physical_boundaries() {
        let laser = (-2.0_f64).exp();
        let tangent = scaled_roots(laser, 1.0, 1.0, 1.0, 50.0).unwrap();
        assert_eq!(tangent.len(), 1);
        assert!((tangent[0] - 2.0).abs() < 1e-14);
        assert!(
            scaled_roots(laser, 1.01, 1.0, 1.0, 50.0)
                .unwrap()
                .is_empty()
        );
        let pair = scaled_roots(laser, 0.99, 1.0, 1.0, 50.0).unwrap();
        assert_eq!(pair.len(), 2);
        assert!(pair[0] < 2.0 && pair[1] > 2.0);
        assert_eq!(
            scaled_roots(laser, 0.99, 1.0, 1.0, 2.0).unwrap(),
            vec![pair[0]]
        );
        assert_eq!(scaled_roots(1.0, -1.0, 1.0, 1.0, 5.0).unwrap(), vec![0.0]);
    }
}
