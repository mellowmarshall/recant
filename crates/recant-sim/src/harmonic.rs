//! The ω + 3ω flat-top power clock behind a resistive clock network, and the
//! diplexer's effect on the tank Q (#2 §5).
//!
//! A clock node is driven through the stage resistance and loaded by its own
//! capacitance: a single-pole low-pass with time constant `τ` (a first
//! approximation; a chain of 2–3 T-gates in series is not single-pole). In
//! steady state each harmonic `k` of the drive reaches the node with
//! amplitude `1/√(1 + (kωτ)²)` and phase lag `atan(kωτ)`.
//!
//! A pure time delay shifts both harmonics by the same time, which leaves
//! the flat top's shape alone. Two effects change it, with `x = ωτ`:
//! - the third harmonic's extra attenuation, `a3/a1 ≈ 1 − 4x²`, which is
//!   symmetric: it rounds the top and narrows the PARK window. At 250 MHz
//!   (x ≈ 0.024–0.047) this is almost all of the narrowing; driving the third
//!   harmonic about `(1 + 4x²)` harder would undo it;
//! - the part of its lag that a pure delay would not give,
//!   `atan(3x) − 3·atan(x) ≈ −8x³`, which tilts the top: it moves the peak
//!   (by about `(ε/4)^(1/3)`, since the top is flat to fourth order) and splits the
//!   window unevenly, but barely changes its total width at small x.

use std::f64::consts::PI;

/// The node voltage, as a fraction of `Vdd`, at drive phase `θ` behind a
/// single pole with `x = ωτ`. `harmonic` selects the flat-top drive
/// `Vdd/2·[1 + 9/8·(sin θ + sin 3θ / 9)]`; otherwise the drive is the
/// sinusoid `Vdd/2·(1 + sin θ)`.
pub fn filtered_wave(theta: f64, x: f64, harmonic: bool) -> f64 {
    shaped_wave(theta, x, harmonic, true, true)
}

/// [`filtered_wave`] with each effect of the third harmonic's path switched
/// separately: `attenuate` keeps its extra attenuation (else it gets the
/// fundamental's), `skew` keeps its non-delay phase error (else it gets a
/// pure delay, `3·atan(x)`). Both on is the real node; both off is a pure
/// delay and attenuation of the whole wave.
pub fn shaped_wave(theta: f64, x: f64, harmonic: bool, attenuate: bool, skew: bool) -> f64 {
    let (a1, p1) = ((1.0 + x * x).sqrt().recip(), x.atan());
    if !harmonic {
        return 0.5 * (1.0 + a1 * (theta - p1).sin());
    }
    let a3 = if attenuate {
        (1.0 + 9.0 * x * x).sqrt().recip()
    } else {
        a1
    };
    let p3 = if skew { (3.0 * x).atan() } else { 3.0 * p1 };
    0.5 * (1.0 + 9.0 / 8.0 * (a1 * (theta - p1).sin() + a3 / 9.0 * (3.0 * theta - p3).sin()))
}

/// The third harmonic's phase error relative to a pure delay of the
/// fundamental: `atan(3x) − 3·atan(x)` (radians, negative: the third
/// harmonic arrives early relative to the fundamental's delay).
pub fn third_harmonic_phase_error(x: f64) -> f64 {
    (3.0 * x).atan() - 3.0 * x.atan()
}

/// Where the PARK window's droop is measured from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reference {
    /// The node's own maximum: what matters for the reconnection spark,
    /// because PARK and WAKE happen on the same waveform.
    OwnPeak,
    /// The rail `Vdd`: what matters when the held level must match the rail.
    Rail,
}

/// The PARK window of a waveform `v(θ)` (fraction of `Vdd`) that has one
/// maximum per cycle: the phase extents `(left, right)` from its maximum over
/// which the voltage stays within `limit·Vdd/2` of the reference (the
/// fraction is of the AC amplitude `Vdd/2`, as in [`crate::waveform`]).
/// Grid search for the maximum, golden-section refinement, then bisection on
/// each side.
///
/// `None` if `limit` is negative or not finite, if the window would reach
/// ±π/2, or (for [`Reference::Rail`]) if the maximum itself is below the
/// rail by more than the limit.
///
/// The total width `left + right` is well conditioned. The split between the
/// sides is not for a flat top: its maximum is flat to fourth order, so the
/// located peak can sit about 1e-4 rad off, moving width from one side to the
/// other.
pub fn park_window(v: impl Fn(f64) -> f64, limit: f64, reference: Reference) -> Option<(f64, f64)> {
    if !(limit >= 0.0 && limit.is_finite()) {
        return None;
    }
    let n = 4096;
    let step = 2.0 * PI / n as f64;
    let mut best = 0.0;
    let mut best_v = v(best);
    for k in 1..n {
        let th = step * k as f64;
        let value = v(th);
        if value > best_v {
            best = th;
            best_v = value;
        }
    }
    let (mut a, mut b) = (best - step, best + step);
    let g = (5.0_f64.sqrt() - 1.0) / 2.0;
    for _ in 0..200 {
        let c = b - g * (b - a);
        let d = a + g * (b - a);
        if c == a && d == b {
            break;
        }
        if v(c) > v(d) {
            b = d;
        } else {
            a = c;
        }
    }
    let peak = 0.5 * (a + b);
    let top = match reference {
        Reference::OwnPeak => v(peak),
        Reference::Rail => 1.0,
    };
    let droop = |d: f64| (top - v(peak + d)) / 0.5;
    if droop(0.0) > limit {
        return None;
    }
    let side = |sign: f64| {
        if droop(sign * PI / 2.0) <= limit {
            return None;
        }
        let (mut lo, mut hi) = (0.0_f64, PI / 2.0);
        for _ in 0..200 {
            let mid = 0.5 * (lo + hi);
            if mid == lo || mid == hi {
                break;
            }
            if droop(sign * mid) <= limit {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        Some(lo)
    };
    Some((side(-1.0)?, side(1.0)?))
}

/// Effective Q of a tank that shares its stored energy with a diplexer trap:
/// `1/Q = (1 − p)/Q_tank + p/Q_trap`, where `p` is the fraction of the
/// fundamental's stored energy held in the trap and `Q_trap` is the trap's
/// own `ω·W/P` at the fundamental (energy participation: the losses add).
pub fn participation_q(q_tank: f64, q_trap: f64, p: f64) -> f64 {
    1.0 / ((1.0 - p) / q_tank + p / q_trap)
}
