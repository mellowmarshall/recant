//! The ω + 3ω flat-top power clock behind a resistive clock network, and the
//! diplexer's effect on the tank Q (#2 §5).
//!
//! A clock node is driven through the stage resistance and loaded by its own
//! capacitance: a single-pole low-pass with time constant `τ`. In steady
//! state each harmonic `k` of the drive reaches the node with amplitude
//! `1/√(1 + (kωτ)²)` and phase lag `atan(kωτ)`.
//!
//! A pure time delay shifts both harmonics by the same time, which leaves
//! the flat top's shape alone. What tilts it is the part of the third
//! harmonic's lag that a pure delay would not give, `atan(3x) − 3·atan(x)`
//! (`x = ωτ`, about `−8x³` for small `x`), together with its extra
//! attenuation.

use std::f64::consts::PI;

/// The node voltage, as a fraction of `Vdd`, at drive phase `θ` behind a
/// single pole with `x = ωτ`. `harmonic` selects the flat-top drive
/// `Vdd/2·[1 + 9/8·(sin θ + sin 3θ / 9)]`; otherwise the drive is the
/// sinusoid `Vdd/2·(1 + sin θ)`.
pub fn filtered_wave(theta: f64, x: f64, harmonic: bool) -> f64 {
    let (a1, p1) = ((1.0 + x * x).sqrt().recip(), x.atan());
    if !harmonic {
        return 0.5 * (1.0 + a1 * (theta - p1).sin());
    }
    let (a3, p3) = ((1.0 + 9.0 * x * x).sqrt().recip(), (3.0 * x).atan());
    0.5 * (1.0 + 9.0 / 8.0 * (a1 * (theta - p1).sin() + a3 / 9.0 * (3.0 * theta - p3).sin()))
}

/// The third harmonic's phase error relative to a pure delay of the
/// fundamental: `atan(3x) − 3·atan(x)` (radians, negative: the third
/// harmonic arrives early relative to the fundamental's delay).
pub fn third_harmonic_phase_error(x: f64) -> f64 {
    (3.0 * x).atan() - 3.0 * x.atan()
}

/// The PARK window of a waveform `v(θ)` (fraction of `Vdd`) that has one
/// maximum per cycle: the phase extents `(left, right)` from the maximum over
/// which the voltage stays within `limit·Vdd/2` of it. Grid search for the
/// maximum, then golden-section refinement and bisection on each side.
/// `None` if `limit` is not positive and finite.
///
/// The total width `left + right` is well conditioned. The split between the
/// sides is not for a flat top: its maximum is flat to fourth order, so the
/// located peak can sit about 1e-4 rad off, moving width from one side to the
/// other.
pub fn park_window(v: impl Fn(f64) -> f64, limit: f64) -> Option<(f64, f64)> {
    if !(limit > 0.0 && limit.is_finite()) {
        return None;
    }
    let n = 4096;
    let mut best = 0.0;
    for k in 0..n {
        let th = 2.0 * PI * k as f64 / n as f64;
        if v(th) > v(best) {
            best = th;
        }
    }
    // golden-section refinement around the grid maximum
    let (mut a, mut b) = (best - 2.0 * PI / n as f64, best + 2.0 * PI / n as f64);
    let g = (5.0_f64.sqrt() - 1.0) / 2.0;
    for _ in 0..200 {
        let c = b - g * (b - a);
        let d = a + g * (b - a);
        if v(c) > v(d) {
            b = d;
        } else {
            a = c;
        }
    }
    let peak = 0.5 * (a + b);
    let vmax = v(peak);
    let droop = |d: f64| (vmax - v(peak + d)) / 0.5;
    let side = |sign: f64| {
        let (mut lo, mut hi) = (0.0_f64, PI / 2.0);
        for _ in 0..200 {
            let mid = 0.5 * (lo + hi);
            if droop(sign * mid) <= limit {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        lo
    };
    Some((side(-1.0), side(1.0)))
}

/// Effective Q of a tank that shares its stored energy with a diplexer trap:
/// `1/Q = (1 − p)/Q_tank + p/Q_trap`, where `p` is the fraction of the
/// fundamental's stored energy held in the trap (energy participation).
pub fn participation_q(q_tank: f64, q_trap: f64, p: f64) -> f64 {
    1.0 / ((1.0 - p) / q_tank + p / q_trap)
}
