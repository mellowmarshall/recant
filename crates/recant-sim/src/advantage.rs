//! Iso-Vdd energy advantage of adiabatic logic over irreversible CMOS (#2 §4.1).

use std::f64::consts::PI;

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
    /// Adiabatic-to-CMOS switched capacitance per logical bit (quad-rail overhead).
    pub k_c: f64,
    /// Ramp shape factor `ξ` (see [`crate::ramp`]).
    pub xi: f64,
    /// Loaded stage time constant over ramp time, `RC / T_ramp`.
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
