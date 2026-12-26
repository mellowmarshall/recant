//! Resonant LC power-clock tank: frequency, loss, injection lock and delivery-path limits.

use std::f64::consts::PI;

/// Natural frequency of an LC tank, `f = 1 / (2π√(LC))`.
pub fn lc_frequency_hz(inductance_h: f64, capacitance_f: f64) -> f64 {
    1.0 / (2.0 * PI * (inductance_h * capacitance_f).sqrt())
}

/// Fractional frequency shift when the tank capacitance is scaled by `capacitance_ratio`
/// (`C_new / C_old`): `f_new / f_old − 1 = 1/√ratio − 1`.
pub fn frequency_shift_for_capacitance_ratio(capacitance_ratio: f64) -> f64 {
    1.0 / capacitance_ratio.sqrt() - 1.0
}

/// Tank loss per cycle for a node swinging `0 → Vdd` sinusoidally.
///
/// The AC amplitude is `Vdd/2`, so the stored AC energy is `C·Vdd²/8` and the loss per
/// cycle is `2π·E/Q = π·C·Vdd²/(4Q)`. This is the same `C·Vdd²` normalization as the
/// resistive ramp term (`ξ = π²/8` for a sinusoid).
pub fn tank_loss_per_cycle_j(capacitance_f: f64, vdd_v: f64, q: f64) -> f64 {
    PI / (4.0 * q) * capacitance_f * vdd_v * vdd_v
}

/// Adler injection-locking half-range: `Δf = f0/(2Q) · I_inj/I_osc`.
pub fn adler_lock_range_hz(f0_hz: f64, q: f64, injection_ratio: f64) -> f64 {
    f0_hz / (2.0 * q) * injection_ratio
}

/// Largest fractional tank-capacitance change that stays inside the Adler lock range.
///
/// For small changes `Δf/f ≈ −ΔC/(2C)`, so `|ΔC/C| ≤ 2·Δf_lock/f0 = injection_ratio / Q`.
pub fn max_capacitance_variation(q: f64, injection_ratio: f64) -> f64 {
    injection_ratio / q
}

/// Q ceiling set by series resistance in the delivery path (pads, package, bumps, TSVs):
/// `Q_R = 1 / (ω·R_s·C_L)`.
pub fn delivery_path_q_limit(frequency_hz: f64, series_resistance_ohm: f64, load_f: f64) -> f64 {
    1.0 / (2.0 * PI * frequency_hz * series_resistance_ohm * load_f)
}

/// Loaded quality factor of a piezoelectric resonator (motional capacitance
/// `C_m`, shunt `C_0`, unloaded `Q_m`) driving a load `C_L` through series
/// resistance `R_s` (#2 §4.5):
/// `1/Q_eff = 1/(Q_m·C_m/(C_m + C_0 + C_L)) + ω·R_s·C_L`.
pub fn piezo_loaded_q(
    q_m: f64,
    motional_f: f64,
    shunt_f: f64,
    load_f: f64,
    frequency_hz: f64,
    series_resistance_ohm: f64,
) -> f64 {
    let diluted = q_m * motional_f / (motional_f + shunt_f + load_f);
    1.0 / (1.0 / diluted + 2.0 * PI * frequency_hz * series_resistance_ohm * load_f)
}

pub use crate::tank_sweep::{
    ClockWaveform, MAX_SWEEP_POINTS, ResonantClockConfig, ResonantPointMetrics, ResonantSweepError,
    ResonantSweepReport, evaluate_resonant_point, sweep_frequency, sweep_frequency_retuned,
    sweep_load_capacitance_mismatch, sweep_perturbation_grid, sweep_phase_skew,
};
