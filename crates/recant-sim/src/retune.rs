//! Coarse epoch retuning: when whole banks park for long epochs the tank
//! capacitance is lowered (switched inductor or varactor bank) and the
//! injection-locked oscillator re-acquires lock (#2 §4.1). The model charges
//! the re-lock time and energy. It assumes the inductance is switched with
//! the capacitance so that the frequency, and Q, stay put; a stepped retune
//! still leaves a residual detuning, which the re-lock time takes as input.

use std::f64::consts::PI;

/// Adler's locking bandwidth `ω_L = 2π·f0·(I_inj/I_osc)/(2Q)` (rad/s): the
/// locking range in rad/s.
pub fn lock_bandwidth_rad_s(f0_hz: f64, q: f64, injection_ratio: f64) -> f64 {
    2.0 * PI * f0_hz * injection_ratio / (2.0 * q)
}

/// Time for Adler's equation `dφ/dt = Δω − ω_L·sin φ` to pull the phase error
/// from `φ0` to within `ε` of its locked value `φ* = asin(Δω/ω_L)`, where `Δω`
/// (rad/s) is the residual detuning the retune leaves. With `t = tan(φ/2)`
/// the equation integrates to `ln|(t − t₊)/(t − t₋)| / s`, which grows at the
/// rate 1 on either side, where `t₋ = tan(φ*/2)` and `t₊` are the roots of
/// `Δω·t² − 2ω_L·t + Δω` and `s = √(ω_L² − Δω²)` (for `Δω = 0`,
/// `ln|tan(φ0/2)/tan(ε/2)|/ω_L`).
///
/// The phase approaches from above (`φ* + ε < φ0 < π − φ*`, target
/// `φ* + ε`) or from below (`−π − φ* < φ0 < φ* − ε`, target `φ* − ε`);
/// `π − φ*` is the unstable point. `None` unless all inputs are finite,
/// `|Δω| < ω_L` (else lock is lost), `ε > 0`, and `φ0` lies in one of those
/// ranges.
pub fn relock_time_s(lock_rad_s: f64, detuning_rad_s: f64, phi0: f64, eps: f64) -> Option<f64> {
    let (a, b) = (detuning_rad_s, lock_rad_s);
    if !(b.is_finite()
        && b > 0.0
        && a.abs() < b
        && eps.is_finite()
        && eps > 0.0
        && phi0.is_finite())
    {
        return None;
    }
    let star = (a / b).asin();
    let target = if phi0 > star {
        (phi0 > star + eps && phi0 < PI - star).then_some(star + eps)
    } else {
        (phi0 < star - eps && phi0 > -PI - star).then_some(star - eps)
    }?;
    let (t0, te) = ((phi0 / 2.0).tan(), (target / 2.0).tan());
    if a == 0.0 {
        return Some((t0 / te).abs().ln() / b);
    }
    let s = (b * b - a * a).sqrt();
    // t₋ = (b − s)/a, written without the cancellation for small Δω
    let (tp, tm) = ((b + s) / a, a / (b + s));
    let f = |t: f64| ((t - tp) / (t - tm)).abs().ln();
    Some((f(te) - f(t0)) / s)
}

/// Energy of one retune event:
/// `E_switch + N_relock·π/(4Q)·C_tank·Vdd² + (1 − r)·ΔC·Vdd²/8`.
/// `C_tank` is the tank capacitance while it re-locks (after the event); it
/// keeps losing `π/(4Q)·C·Vdd²` per cycle while no useful work is done during
/// the `N_relock` re-lock cycles. The capacitance switched out (or back in),
/// `ΔC`, held (or needs) `ΔC·Vdd²/8` of AC energy (`½·C·(Vdd/2)²` for a
/// `0 → Vdd` sinusoid), of which the fraction `r` is recovered.
pub fn retune_energy_j(
    switch_j: f64,
    relock_cycles: f64,
    tank_f: f64,
    switched_f: f64,
    vdd_v: f64,
    q: f64,
    recovered: f64,
) -> f64 {
    switch_j
        + relock_cycles * PI / (4.0 * q) * tank_f * vdd_v * vdd_v
        + (1.0 - recovered) * switched_f * vdd_v * vdd_v / 8.0
}

/// Epoch length (cycles) above which a parked epoch with a retune pays: the
/// epoch costs two retune events (remove `ΔC` at its start, restore it at its
/// end) and saves `π/(4Q)·ΔC·Vdd²` per cycle.
pub fn retune_break_even_cycles(
    remove_j: f64,
    restore_j: f64,
    removed_f: f64,
    vdd_v: f64,
    q: f64,
) -> f64 {
    (remove_j + restore_j) / (PI / (4.0 * q) * removed_f * vdd_v * vdd_v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relock_time_rejects_non_finite_inputs() {
        assert_eq!(relock_time_s(f64::INFINITY, 1.0, 0.5, 0.01), None);
        assert_eq!(relock_time_s(f64::INFINITY, 0.0, 0.5, 0.01), None);
        assert_eq!(relock_time_s(f64::NAN, 0.0, 0.5, 0.01), None);
        assert_eq!(relock_time_s(10.0, f64::INFINITY, 0.5, 0.01), None);
        assert_eq!(relock_time_s(10.0, f64::NAN, 0.5, 0.01), None);
        assert_eq!(relock_time_s(10.0, 1.0, f64::INFINITY, 0.01), None);
        assert_eq!(relock_time_s(10.0, 1.0, f64::NEG_INFINITY, 0.01), None);
        assert_eq!(relock_time_s(10.0, 1.0, f64::NAN, 0.01), None);
        assert_eq!(relock_time_s(10.0, 1.0, 0.5, f64::INFINITY), None);
        assert_eq!(relock_time_s(10.0, 1.0, 0.5, f64::NAN), None);
        let t = relock_time_s(10.0, 1.0, 0.5, 0.01).expect("finite valid inputs");
        assert!(t.is_finite() && t > 0.0);
    }
}
