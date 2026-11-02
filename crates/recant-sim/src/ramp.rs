//! Resistive (channel) loss of adiabatic charging through an on-resistance.

use std::f64::consts::PI;

/// Shape factor `ξ` for a linear ramp.
pub const XI_LINEAR: f64 = 1.0;

/// Shape factor `ξ = π²/8` for a sinusoidal ramp (ramp time = half period).
pub const XI_SINE: f64 = PI * PI / 8.0;

/// Resistive loss per cycle (charge and recover): `2ξ·(RC/T_ramp)·C·Vdd²`.
///
/// Valid in the adiabatic regime `T_ramp ≫ RC`.
pub fn resistive_loss_per_cycle_j(
    xi: f64,
    resistance_ohm: f64,
    capacitance_f: f64,
    ramp_time_s: f64,
    vdd_v: f64,
) -> f64 {
    2.0 * xi * (resistance_ohm * capacitance_f / ramp_time_s) * capacitance_f * vdd_v * vdd_v
}
