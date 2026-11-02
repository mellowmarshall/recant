//! Power-clock waveforms: the single-tone sinusoid and the 1st + 3rd harmonic
//! flat-top wave of #2 §5, `V(θ) = Vdd/2·[1 + 9/8·(sin θ + sin 3θ / 9)]`.
//!
//! Droop is measured from the peak value `Vdd`, as a fraction of the AC
//! amplitude `Vdd/2`, at a phase offset `δ` (radians) from the peak.

use std::f64::consts::PI;

/// Droop of the sinusoid `Vdd/2·(1 + sin θ)` at offset `δ` from its peak:
/// `1 − cos δ` (fraction of the AC amplitude).
pub fn sine_droop(delta: f64) -> f64 {
    1.0 - delta.cos()
}

/// Droop of the flat-top wave at offset `δ` from its peak:
/// `9/8·(8/9 − cos δ + cos 3δ / 9)` (fraction of the AC amplitude). Its first
/// and second derivatives vanish at the peak; near it the droop is `3δ⁴/8`.
pub fn flat_top_droop(delta: f64) -> f64 {
    9.0 / 8.0 * (8.0 / 9.0 - delta.cos() + (3.0 * delta).cos() / 9.0)
}

/// The flat-top wave as a fraction of `Vdd` at phase `θ`.
pub fn flat_top(theta: f64) -> f64 {
    0.5 * (1.0 + 9.0 / 8.0 * (theta.sin() + (3.0 * theta).sin() / 9.0))
}

/// The half-width `δ` (radians) of the phase window around the peak where the
/// droop stays at or below `limit`, for a droop function that rises from 0
/// over `[0, π/2]`. Bisection to machine precision.
///
/// `None` if `limit` is not a number, is negative, or reaches the droop at
/// `π/2` (the window would not end inside `[0, π/2]`, where the droop
/// functions here rise monotonically).
pub fn droop_window(droop: impl Fn(f64) -> f64, limit: f64) -> Option<f64> {
    if !(limit >= 0.0 && limit < droop(PI / 2.0)) {
        return None;
    }
    let (mut lo, mut hi) = (0.0_f64, PI / 2.0);
    for _ in 0..200 {
        let mid = 0.5 * (lo + hi);
        if droop(mid) <= limit {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    Some(lo)
}

/// Mean-square slope of the flat-top wave relative to the sinusoid with the
/// same peak-to-peak swing: `45/32`. The flat-top wave's resistive ramp loss
/// is this much larger, and so is the tank loss when the tank's Q comes from
/// series resistance (both scale with the mean-square current `C·dV/dt`)
/// (#2 §5).
pub const FLAT_TOP_SLOPE_RATIO: f64 = 45.0 / 32.0;
