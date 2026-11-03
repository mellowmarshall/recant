//! Clock waveforms for the power-clock experiments of issue #105 and the
//! flatness measures of a generated rail.
//!
//! - [`Perturb`]: one clock rail of the ideal trapezoid with its low and
//!   high levels offset and a ripple on its flats (experiment 1, the rail
//!   flatness spec). The ramps run linearly between the offset levels.
//! - [`half_sine`]: the ramps of every clock and data rail as half-cosines
//!   `(1 − cos πu)/2` of the linear ramp's progress `u` (experiment 2), the
//!   shape a resonant LC transition produces, with the same ramp time and
//!   ideal flats. The map is monotonic and symmetric (`s(1 − u) = 1 − s(u)`),
//!   so applying it to a data rail (the maximum of two clocks) or to an
//!   active-low rail gives the rail built from the shaped clocks.
//! - [`Recorded`]: one period of a generated rail, repeated and shifted by
//!   a tick per phase to stand for every phase (experiment 5).
//! - [`hold_deviation`], [`ramp_time`]: how far a rail is from its level
//!   during its holds, and its 10–90% transition time.

use std::f64::consts::PI;

use crate::clocks::{TICKS, Timing};
use crate::energy;

/// PWL samples per ramp time of the shaped and recorded clocks.
pub const RAMP_SAMPLES: usize = 64;

/// Ripple periods per flat of [`Perturb::ripple`].
pub const RIPPLE_PERIODS: f64 = 4.0;

/// A perturbation of the rail `φ̂_phase`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Perturb {
    /// The phase whose rail is perturbed.
    pub phase: usize,
    /// The low level, volts (0 ideally).
    pub low: f64,
    /// The high level's offset from `Vdd`, volts.
    pub high: f64,
    /// Amplitude of a sinusoidal ripple on both flats, volts: on each flat
    /// (from the end of a ramp to the start of the next) `sin(2π k s / L)`
    /// with `k` = [`RIPPLE_PERIODS`], `s` the time into the flat and `L` its
    /// length, so the ramps are unchanged.
    pub ripple: f64,
}

/// The half-cosine ramp map on `0 ≤ u ≤ 1`.
pub fn half_sine(u: f64) -> f64 {
    0.5 * (1.0 - (PI * u.clamp(0.0, 1.0)).cos())
}

/// `φ̂_i` of `t` at `x` with half-cosine ramps, volts.
pub fn shaped(t: &Timing, i: usize, x: f64) -> f64 {
    t.vdd * half_sine(t.hat_at(i, x) / t.vdd)
}

/// The unit ripple of [`Perturb::ripple`] on `φ̂_i` at `x`.
pub fn ripple(t: &Timing, i: usize, x: f64) -> f64 {
    let tau = (x - (i % TICKS) as f64 * t.tick()).rem_euclid(t.cycle());
    let half = 4.0 * t.tick();
    let len = half - t.ramp;
    let s = if tau < t.ramp || (half..half + t.ramp).contains(&tau) {
        return 0.0;
    } else if tau < half {
        tau - t.ramp
    } else {
        tau - half - t.ramp
    };
    (2.0 * PI * RIPPLE_PERIODS * s / len).sin()
}

/// `φ̂_i` of `t` at `x` with the perturbation `p`, volts.
pub fn perturbed(t: &Timing, p: &Perturb, i: usize, x: f64) -> f64 {
    let v = t.hat_at(i, x);
    if i % TICKS != p.phase % TICKS {
        return v;
    }
    let u = v / t.vdd;
    p.low + (t.vdd + p.high - p.low) * u + p.ripple * ripple(t, i, x)
}

/// PWL times every `ramp /` [`RAMP_SAMPLES`] from 0 to `cycles` periods,
/// with every corner of `t` (they fall on the grid).
pub fn dense_knots(t: &Timing, cycles: usize) -> Vec<f64> {
    let h = t.ramp / RAMP_SAMPLES as f64;
    let end = cycles as f64 * t.cycle();
    let n = (end / h).round() as usize;
    let mut out: Vec<f64> = (0..=n).map(|k| k as f64 * h).collect();
    out.extend(t.knots(cycles));
    out.sort_by(f64::total_cmp);
    out.dedup_by(|a, b| (*a - *b).abs() < 1e-6 * h);
    out
}

/// One period of a generated `φ̂_phase`, sampled every `ramp /`
/// [`RAMP_SAMPLES`] from the start of a period.
#[derive(Debug, Clone, PartialEq)]
pub struct Recorded {
    /// The phase it was recorded on.
    pub phase: usize,
    /// The sample spacing, seconds.
    pub step: f64,
    /// The samples, volts.
    pub values: Vec<f64>,
}

impl Recorded {
    /// The record of the samples `values` of `t`'s timing.
    pub fn from_values(t: &Timing, phase: usize, values: Vec<f64>) -> Recorded {
        Recorded {
            phase,
            step: t.ramp / RAMP_SAMPLES as f64,
            values,
        }
    }

    /// The period of `v(time)` that starts at `t0`.
    pub fn from_run(t: &Timing, phase: usize, time: &[f64], v: &[f64], t0: f64) -> Recorded {
        let step = t.ramp / RAMP_SAMPLES as f64;
        let n = (t.cycle() / step).round() as usize;
        let values = (0..n)
            .map(|k| energy::interp(time, v, t0 + k as f64 * step))
            .collect();
        Recorded::from_values(t, phase, values)
    }

    /// `φ̂_i` at `x`: the record shifted by `i − phase` ticks, periodic.
    pub fn at(&self, t: &Timing, i: usize, x: f64) -> f64 {
        let shift = (i % TICKS) as f64 - (self.phase % TICKS) as f64;
        let tau = (x - shift * t.tick()).rem_euclid(t.cycle()) / self.step;
        let k = tau.floor() as usize % self.values.len();
        let f = tau - tau.floor();
        let next = self.values[(k + 1) % self.values.len()];
        self.values[k] + f * (next - self.values[k])
    }
}

/// The level `φ̂_i` holds at `x`: `Vdd` from one tick after its rise to its
/// fall, 0 from one tick after its fall to its rise; `None` in the ticks of
/// its ramps.
pub fn hold_level(t: &Timing, i: usize, x: f64) -> Option<f64> {
    let tau = (x - (i % TICKS) as f64 * t.tick()).rem_euclid(t.cycle());
    let k = tau / t.tick();
    if (1.0..=4.0).contains(&k) {
        Some(t.vdd)
    } else if k >= 5.0 {
        Some(0.0)
    } else {
        None
    }
}

/// The largest deviation of `φ̂_i` (`v(time)`) from its level during its
/// holds ([`hold_level`]) within `[t0, t1]`, volts.
pub fn hold_deviation(t: &Timing, i: usize, time: &[f64], v: &[f64], t0: f64, t1: f64) -> f64 {
    time.iter()
        .zip(v)
        .filter(|(x, _)| (t0..=t1).contains(*x))
        .filter_map(|(&x, &y)| hold_level(t, i, x).map(|l| (y - l).abs()))
        .fold(0.0, f64::max)
}

/// The time-weighted RMS deviation of `φ̂_i` (`v(time)`) from its hold
/// level within `[t0, t1]` over the ticks in which the inputs of a cell on
/// phase `a` move (`a − 1` and `a + 5`, [`crate::clocks`]), volts: a
/// constant offset `ΔV` gives `ΔV`, so it compares with the flatness spec
/// of constant offsets (the crowbar energy grows as `ΔV²`).
pub fn input_rms(t: &Timing, a: usize, i: usize, time: &[f64], v: &[f64], t0: f64, t1: f64) -> f64 {
    let moving = |x: f64| {
        let k = ((x / t.tick()).floor() as usize) % TICKS;
        k == (a + TICKS - 1) % TICKS || k == (a + 5) % TICKS
    };
    let (mut sum, mut span) = (0.0, 0.0);
    for k in 1..time.len() {
        let (xa, xb) = (time[k - 1], time[k]);
        let mid = 0.5 * (xa + xb);
        if xa < t0 || xb > t1 || !moving(mid) {
            continue;
        }
        if let Some(l) = hold_level(t, i, mid) {
            let d = 0.5 * (v[k - 1] + v[k]) - l;
            sum += (xb - xa) * d * d;
            span += xb - xa;
        }
    }
    if span > 0.0 {
        (sum / span).sqrt()
    } else {
        f64::NAN
    }
}

/// The 10–90% time of the transition of `v(time)` that starts at `start`
/// (rising or falling between 0 and `vdd`), within one tick of `tick`.
pub fn ramp_time(time: &[f64], v: &[f64], start: f64, tick: f64, vdd: f64) -> Option<f64> {
    let rising = energy::interp(time, v, start) < 0.5 * vdd;
    let cross = |frac: f64| {
        let level = if rising { frac } else { 1.0 - frac } * vdd;
        let lo = time.partition_point(|&x| x < start);
        let hi = time.partition_point(|&x| x <= start + tick);
        (lo.max(1)..hi).find_map(|k| {
            let (a, b) = (v[k - 1] - level, v[k] - level);
            ((a <= 0.0) != (b <= 0.0)).then(|| time[k - 1] + (time[k] - time[k - 1]) * a / (a - b))
        })
    };
    Some(cross(0.9)? - cross(0.1)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn shapes() {
        assert!(close(half_sine(0.0), 0.0) && close(half_sine(0.5), 0.5));
        assert!(close(half_sine(1.0), 1.0) && close(half_sine(2.0), 1.0));
        for k in 0..=10 {
            let u = k as f64 / 10.0;
            assert!(close(half_sine(1.0 - u), 1.0 - half_sine(u)));
        }
        let t = Timing::new(0.7, 1e-9);
        let tick = t.tick();
        assert!(close(shaped(&t, 1, 2.5 * tick), 0.7) && close(shaped(&t, 1, tick + 0.5e-9), 0.35));
        assert!(close(shaped(&t, 1, tick + 0.25e-9), 0.7 * half_sine(0.25)));
    }

    #[test]
    fn perturbations() {
        let t = Timing::new(0.7, 1e-9);
        let tick = t.tick();
        let p = Perturb {
            phase: 1,
            low: 0.01,
            high: -0.02,
            ripple: 0.0,
        };
        assert!(close(perturbed(&t, &p, 1, 0.5 * tick), 0.01));
        assert!(close(perturbed(&t, &p, 1, 3.0 * tick), 0.68));
        assert!(close(perturbed(&t, &p, 1, tick + 0.5e-9), 0.345));
        assert!(close(perturbed(&t, &p, 2, 0.5 * tick), 0.0));
        // the ripple: zero on the ramps and at the ends of each flat
        let r = Perturb {
            low: 0.0,
            high: 0.0,
            ripple: 0.005,
            ..p
        };
        assert!(close(perturbed(&t, &r, 1, tick + 0.5e-9), 0.35));
        assert!(close(ripple(&t, 1, tick + 1e-9), 0.0));
        let len = 4.0 * tick - 1e-9;
        let quarter = tick + 1e-9 + len / (4.0 * RIPPLE_PERIODS);
        assert!(close(ripple(&t, 1, quarter), 1.0));
        assert!(close(
            ripple(&t, 1, 5.0 * tick + 1e-9 + len / (4.0 * RIPPLE_PERIODS)),
            1.0
        ));
    }

    #[test]
    fn knots_and_records() {
        let t = Timing::new(0.7, 1e-9);
        let k = dense_knots(&t, 1);
        assert_eq!(k.len(), 8 * 80 + 1);
        let time: Vec<f64> = (0..=4000).map(|j| j as f64 * 5e-12).collect();
        let v: Vec<f64> = time.iter().map(|&x| t.hat_at(1, x)).collect();
        let r = Recorded::from_run(&t, 1, &time, &v, t.cycle());
        assert_eq!(r.values.len(), 640);
        for j in 0..200 {
            let x = j as f64 * 0.13e-9;
            for i in [0, 1, 5, 7] {
                assert!((r.at(&t, i, x) - t.hat_at(i, x)).abs() < 1e-9, "{i} {x}");
            }
        }
        // flatness: zero for the ideal rail; an offset low level shows
        assert!(hold_deviation(&t, 1, &time, &v, 0.0, 2e-8) < 1e-12);
        let w: Vec<f64> = v.iter().map(|y| y + 0.003).collect();
        assert!(close(hold_deviation(&t, 1, &time, &w, 0.0, 2e-8), 0.003));
        // input ticks of a cell on φ_1: 0 and 6, where φ̂_1 is low, φ̂_5 high
        assert!(close(input_rms(&t, 1, 1, &time, &w, 0.0, 2e-8), 0.003));
        assert!(input_rms(&t, 1, 1, &time, &v, 0.0, 2e-8) < 1e-12);
        let u: Vec<f64> = time.iter().map(|&x| t.hat_at(5, x)).collect();
        assert!(input_rms(&t, 1, 5, &time, &u, 0.0, 2e-8) < 1e-12);
        assert_eq!(hold_level(&t, 1, 1.5 * t.tick()), None);
        assert_eq!(hold_level(&t, 5, 0.5 * t.tick()), Some(0.7));
        assert_eq!(hold_level(&t, 1, 6.5 * t.tick()), Some(0.0));
        let rt = ramp_time(&time, &v, t.tick(), t.tick(), 0.7).expect("rise");
        assert!((rt - 0.8e-9).abs() < 1e-13);
        let ft = ramp_time(&time, &v, 5.0 * t.tick(), t.tick(), 0.7).expect("fall");
        assert!((ft - 0.8e-9).abs() < 1e-13);
    }
}
