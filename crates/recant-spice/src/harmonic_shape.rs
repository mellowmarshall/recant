//! The shape of one rail's wave from a [`Bank`] (issue #510): the figures a
//! waveform target must keep to do the same work as the nominal bank.
//!
//! All figures are of the normalized wave (`0` the low rail, `1` the high
//! rail) for ramp fraction `rc`, sampled at [`SAMPLES`] points per cycle;
//! `θ` is `0` at the high plateau's centre, the rising edge is at `−π/2`.
//! The trapezoid's flat top is `|θ| ≤ π/2 − π rc` and its flat bottom the
//! same about `π`.

use crate::harmonic::Bank;
use std::f64::consts::PI;

/// Samples per cycle.
pub const SAMPLES: usize = 8192;

/// One wave's shape.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shape {
    /// The largest value (`max − 1` is the overshoot).
    pub peak: f64,
    /// The smallest value (`−min` is the undershoot).
    pub trough: f64,
    /// The mean over the trapezoid's flat top.
    pub top_mean: f64,
    /// The smallest value over the trapezoid's flat top.
    pub top_min: f64,
    /// The mean over the trapezoid's flat bottom.
    pub bottom_mean: f64,
    /// The largest value over the trapezoid's flat bottom.
    pub bottom_max: f64,
    /// The largest slope `dx/dθ` on the rising edge.
    pub slope: f64,
    /// The rising edge's 10–90 % time, radians of the cycle.
    pub rise_10_90: f64,
    /// The rising edge's 50 % crossing, radians from `−π/2`.
    pub mid: f64,
    /// The falling edge's 50 % crossing, radians from `+π/2`.
    pub mid_fall: f64,
}

/// The wave at sample `j` (`θ = −π + 2π j / SAMPLES`).
fn at(b: &Bank, rc: f64, j: usize) -> f64 {
    b.value(rc, -PI + 2.0 * PI * j as f64 / SAMPLES as f64)
}

/// The first `θ` in `[lo, hi)` (radians) where the wave crosses `level`
/// going up (`up`) or down, linear between samples.
fn crossing(b: &Bank, rc: f64, level: f64, up: bool, lo: f64, hi: f64) -> Option<f64> {
    let n = SAMPLES as f64;
    let j0 = ((lo + PI) / (2.0 * PI) * n).floor() as usize;
    let j1 = ((hi + PI) / (2.0 * PI) * n).ceil() as usize;
    (j0..j1).find_map(|j| {
        let (a, c) = (at(b, rc, j), at(b, rc, j + 1));
        let hit = if up {
            a < level && c >= level
        } else {
            a > level && c <= level
        };
        hit.then(|| -PI + 2.0 * PI * (j as f64 + (level - a) / (c - a)) / n)
    })
}

/// Mean and extreme (`max` when `hi`, else `min`) of the wave over
/// `|θ − centre| ≤ half`.
fn flat(b: &Bank, rc: f64, centre: f64, half: f64, hi: bool) -> (f64, f64) {
    let m = 2001;
    let xs: Vec<f64> = (0..m)
        .map(|j| b.value(rc, centre - half + 2.0 * half * j as f64 / (m - 1) as f64))
        .collect();
    let ext = if hi {
        xs.iter().copied().fold(f64::MIN, f64::max)
    } else {
        xs.iter().copied().fold(f64::MAX, f64::min)
    };
    (xs.iter().sum::<f64>() / m as f64, ext)
}

impl Shape {
    /// The shape of bank `b` at ramp fraction `rc`.
    pub fn of(b: &Bank, rc: f64) -> Shape {
        let xs: Vec<f64> = (0..=SAMPLES).map(|j| at(b, rc, j)).collect();
        let peak = xs.iter().copied().fold(f64::MIN, f64::max);
        let trough = xs.iter().copied().fold(f64::MAX, f64::min);
        let half = PI / 2.0 - PI * rc;
        let (top_mean, top_min) = flat(b, rc, 0.0, half, false);
        let (bottom_mean, bottom_max) = flat(b, rc, PI, half, true);
        let dth = 2.0 * PI / SAMPLES as f64;
        // the rising edge: within a ramp and a half of −π/2
        let w = 1.5 * 2.0 * PI * rc;
        let (lo, hi) = (-PI / 2.0 - w, -PI / 2.0 + w);
        let slope = xs
            .windows(2)
            .enumerate()
            .filter(|(j, _)| {
                let th = -PI + dth * *j as f64;
                th >= lo && th <= hi
            })
            .map(|(_, x)| (x[1] - x[0]) / dth)
            .fold(f64::MIN, f64::max);
        let c = |level: f64| crossing(b, rc, level, true, lo, hi).unwrap_or(f64::NAN);
        let fall = crossing(b, rc, 0.5, false, PI / 2.0 - w, PI / 2.0 + w).unwrap_or(f64::NAN);
        Shape {
            peak,
            trough,
            top_mean,
            top_min,
            bottom_mean,
            bottom_max,
            slope,
            rise_10_90: c(0.9) - c(0.1),
            mid: c(0.5) + PI / 2.0,
            mid_fall: fall - PI / 2.0,
        }
    }

    /// The swing between the flat top's and the flat bottom's means.
    pub fn swing(&self) -> f64 {
        self.top_mean - self.bottom_mean
    }

    /// The share of the cycle above `½`, from the two crossings.
    pub fn above_half(&self) -> f64 {
        0.5 + (self.mid_fall - self.mid) / (2.0 * PI)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harmonic::Bank;

    #[test]
    fn the_nominal_bank_is_symmetric_and_centred() {
        let s = Shape::of(&Bank::ideal(9), 0.1);
        // half-wave symmetry: overshoot = undershoot, flat means about ½ ± ½
        assert!((s.peak - 1.0 + s.trough).abs() < 1e-9, "{s:?}");
        assert!((s.top_mean + s.bottom_mean - 1.0).abs() < 1e-9, "{s:?}");
        assert!(s.peak > 1.011 && s.peak < 1.012, "{}", s.peak);
        assert!(s.mid.abs() < 1e-9 && s.mid_fall.abs() < 1e-9, "{s:?}");
        assert!((s.above_half() - 0.5).abs() < 1e-9);
        // the 10–90 time is about the ramp's 0.8 × 2π rc, the Gibbs ripple
        // dips the flat top by about 5 %
        assert!(s.rise_10_90 > 0.4 && s.rise_10_90 < 0.6, "{}", s.rise_10_90);
        assert!(s.top_min > 0.95 && s.top_min < 0.952, "{}", s.top_min);
        assert!(s.slope > 1.85 && s.slope < 1.9, "{}", s.slope);
    }

    #[test]
    fn a_phase_error_moves_the_edges_and_an_amplitude_error_the_levels() {
        let n = Shape::of(&Bank::ideal(9), 0.1);
        // the 3rd's phase moves both 50 % crossings, the same way in time
        let p = Shape::of(&Bank::ideal(9).with_phase(3, 2.0), 0.1);
        assert!(p.mid < -1e-3 && p.mid_fall < -1e-3, "{p:?}");
        assert!((p.above_half() - 0.5).abs() < 1e-3);
        // the fundamental's amplitude +2 %: a larger swing, the same edges
        let a = Shape::of(&Bank::ideal(9).with_amplitude(1, 2.0), 0.1);
        assert!(a.swing() > n.swing() + 0.015, "{} {}", a.swing(), n.swing());
        assert!(a.mid.abs() < 1e-9);
        // the 3rd's amplitude +5 %: a steeper edge, a higher flat top
        let s = Shape::of(&Bank::ideal(9).with_amplitude(3, 5.0), 0.1);
        assert!(s.slope > n.slope && s.top_mean > n.top_mean, "{s:?}");
    }
}
