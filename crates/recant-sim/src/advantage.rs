//! Iso-Vdd energy advantage of adiabatic logic over irreversible CMOS (#2 §4.1).

use std::f64::consts::PI;

use crate::presets::NodePreset;

/// Inputs of the iso-Vdd advantage formula. Every field comes from measurement or
/// simulation (floorplan, Baseline A, SPICE gate); none is a target.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AdvantageInputs {
    /// CMOS activity: probability of a 0→1 transition per node per cycle (`P = α·C·Vdd²·f`), measured
    /// including clock tree and flops. A toggle rate that counts both edges must be halved first.
    pub alpha_cmos: f64,
    /// Fraction of adiabatic nodes whose channels switch per cycle (after gating and Null parking).
    pub alpha_logic: f64,
    /// Constant tank-load fraction `C_tank / C_chip` (peak active set plus ballast).
    pub alpha_tank: f64,
    /// Uncomputation step multiplier: 1 for `burn`, up to 2 for full `cant`/`recant`.
    pub m_rev: f64,
    /// Adiabatic-to-CMOS switched capacitance per logical bit (the rail
    /// overhead; for a node, [`NodePreset::k_c_total`] via [`node_range`]).
    pub k_c: f64,
    /// Ramp shape factor `ξ` (see [`crate::ramp`]).
    pub xi: f64,
    /// Loaded stage time constant over ramp time, `RC / T_ramp` (for a node,
    /// [`NodePreset::tau_stage_s`] over the ramp via [`node_range`]).
    pub rc_over_t_ramp: f64,
    /// Effective loaded quality factor of the power-clock tank.
    pub q_eff: f64,
}

/// Iso-Vdd advantage:
/// `α_CMOS / (M_rev · k_C · (α_logic · 2ξ·RC/T + α_tank · π/(4Q)))`.
pub fn iso_vdd_advantage(i: &AdvantageInputs) -> f64 {
    let resistive = i.alpha_logic * 2.0 * i.xi * i.rc_over_t_ramp;
    let tank = i.alpha_tank * PI / (4.0 * i.q_eff);
    i.alpha_cmos / (i.m_rev * i.k_c * (resistive + tank))
}

/// Tank-limited ceiling (resistive term ignored): `4·α_CMOS·Q / (π·M_rev·k_C·α_tank)`.
pub fn tank_limited_ceiling(
    alpha_cmos: f64,
    q_eff: f64,
    m_rev: f64,
    k_c: f64,
    alpha_tank: f64,
) -> f64 {
    4.0 * alpha_cmos * q_eff / (PI * m_rev * k_c * alpha_tank)
}

/// The advantage of `base` on node `p` at ramp `t_ramp` (s), with the
/// node's `k_c` ([`NodePreset::k_c_total`]) and `RC/T_ramp` (its stage time
/// constant, device plus wire, [`NodePreset::tau_stage_s`]) in place of
/// `base`'s: `(worst, best)`, the worst with the high `k_c` and the high
/// time constant. `None` while the node lacks either.
pub fn node_range(base: &AdvantageInputs, p: &NodePreset, t_ramp: f64) -> Option<(f64, f64)> {
    let (k_lo, k_hi) = p.k_c_total?;
    let (tau_lo, tau_hi) = p.tau_stage_s()?;
    let at = |k_c: f64, tau: f64| {
        iso_vdd_advantage(&AdvantageInputs {
            k_c,
            rc_over_t_ramp: tau / t_ramp,
            ..*base
        })
    };
    Some((at(k_hi, tau_hi), at(k_lo, tau_lo)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::presets::{ASAP7, FINFET_16_12};

    #[test]
    fn node_range_takes_the_generated_terms() {
        let base = AdvantageInputs {
            alpha_cmos: 0.15,
            alpha_logic: 0.2,
            alpha_tank: 0.5,
            m_rev: 1.0,
            k_c: f64::NAN,
            xi: 1.0,
            rc_over_t_ramp: f64::NAN,
            q_eff: 100.0,
        };
        let t = 10e-9;
        let (worst, best) = node_range(&base, &ASAP7, t).expect("ASAP7 has both");
        let (k, tau) = (ASAP7.k_c_total.unwrap(), ASAP7.tau_stage_s().unwrap());
        let at = |k_c, tau: f64| {
            iso_vdd_advantage(&AdvantageInputs {
                k_c,
                rc_over_t_ramp: tau / t,
                ..base
            })
        };
        assert_eq!(worst, at(k.1, tau.1));
        assert_eq!(best, at(k.0, tau.0));
        assert!(worst < best);
        // the stage time constant is the device part plus the wire part
        let device_only = at(k.1, ASAP7.tau_stage_device_s.unwrap().1);
        assert!(worst < device_only);
        assert_eq!(node_range(&base, &FINFET_16_12, t), None);
    }
}
