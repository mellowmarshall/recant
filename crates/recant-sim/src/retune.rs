//! Coarse epoch retuning: when whole banks park for long epochs the tank
//! capacitance is lowered (switched inductor or varactor bank) and the
//! injection-locked oscillator re-acquires lock (#2 §4.1). The model charges
//! the re-lock time and energy.

use std::f64::consts::PI;

/// Adler's locking bandwidth `ω_L = 2π·f0·(I_inj/I_osc)/(2Q)` (rad/s): the
/// locking range in rad/s.
pub fn lock_bandwidth_rad_s(f0_hz: f64, q: f64, injection_ratio: f64) -> f64 {
    2.0 * PI * f0_hz * injection_ratio / (2.0 * q)
}

/// Time to pull the phase error from `φ0` to `ε` (radians, `0 < ε < φ0 < π`)
/// after the free-running frequency is re-centred on the reference. Adler's
/// equation with zero detuning, `dφ/dt = −ω_L·sin φ`, has the solution
/// `tan(φ/2) = tan(φ0/2)·e^(−ω_L·t)`, so `t = ln(tan(φ0/2)/tan(ε/2))/ω_L`.
pub fn relock_time_s(f0_hz: f64, q: f64, injection_ratio: f64, phi0: f64, eps: f64) -> f64 {
    ((phi0 / 2.0).tan() / (eps / 2.0).tan()).ln() / lock_bandwidth_rad_s(f0_hz, q, injection_ratio)
}

/// Energy of one retune event:
/// `E_switch + N_relock·π/(4Q)·C_tank·Vdd² + (1 − r)·C_removed·Vdd²/8`.
/// The tank keeps losing `π/(4Q)·C·Vdd²` per cycle while no useful work is
/// done during the `N_relock` re-lock cycles; the removed capacitance held
/// `C·Vdd²/8` of AC energy, of which the fraction `r` is recovered.
pub fn retune_energy_j(
    switch_j: f64,
    relock_cycles: f64,
    tank_f: f64,
    removed_f: f64,
    vdd_v: f64,
    q: f64,
    recovered: f64,
) -> f64 {
    switch_j
        + relock_cycles * PI / (4.0 * q) * tank_f * vdd_v * vdd_v
        + (1.0 - recovered) * removed_f * vdd_v * vdd_v / 8.0
}

/// Epoch length (cycles) above which a retune pays: removing `C_removed`
/// from the tank saves `π/(4Q)·C_removed·Vdd²` per cycle.
pub fn retune_break_even_cycles(retune_j: f64, removed_f: f64, vdd_v: f64, q: f64) -> f64 {
    retune_j / (PI / (4.0 * q) * removed_f * vdd_v * vdd_v)
}
