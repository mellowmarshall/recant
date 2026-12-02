//! Ideal 8-phase S2LAL power clocks and adiabatic data drivers as ngspice
//! PWL sources (issue #88).
//!
//! **Clocking (Frank et al., arXiv:2009.00448, §III.A and Fig. 2).** Time is
//! divided into ticks of equal length; a clock period is 8 ticks. The
//! active-high clock `φ̂_i` goes active (rises) in tick `i` and inactive
//! (falls) in tick `i + 4` (mod 8), so it is high for 3 ticks, low for 3
//! ticks and in transition for 2. Because the duty cycle is symmetric, the
//! active-low clock of phase `i` is a relabelling of another phase,
//! `φ̌_i = φ̂_{i+4}`, so 8 sources supply all 16 clock rails ([`cup`]).
//!
//! **Waveforms.** A tick is `ramp + flat` long. In the trapezoid
//! ([`Shape::Trapezoid`]) each transition is a linear ramp at the start of
//! its tick, followed by `flat` at the new level (the paper's `τ_tr ≤ τ̄_tr`,
//! §II.C rule 4). The option [`Shape::FlatTopSine`] is the ω + 3ω flat top
//! of #2 §5, `V(θ) = Vdd/2 · [1 + 9/8 (sin θ + sin 3θ / 9)]`, with one period
//! per clock cycle and its peak at the centre of the trapezoid's high
//! plateau. Both are written as explicit PWL points over the whole run (no
//! repeat), the trapezoid exactly and the sinusoid sampled at
//! [`SINE_SAMPLES_PER_TICK`] points per tick. The option [`Shape::Harmonic`]
//! (issue #269) is the trapezoid truncated to its odd harmonics by a bank of
//! resonators ([`crate::harmonic`]), sampled at
//! [`HARMONIC_SAMPLES_PER_TICK`] points per tick.
//!
//! **Data inputs (§III.C, Figs. 4 and 7).** A cell activated on phase `a`
//! needs its input stable through the clock pulse, transitions included:
//! valid for 5 ticks, `a … a + 4`, so it may rise in tick `a − 1` and fall
//! in tick `a + 5`, as the pipeline signal `S_{a−1}` of Fig. 7 does. In a
//! pipeline that signal rises with the forward stage clocked on `a − 1` and
//! falls with the reverse stage clocked on `a + 1` (Fig. 6), so the driver
//! here is `max(φ̂_{a−1}, φ̂_{a+1})` over one pulse: the rising half of
//! `φ̂_{a−1}`, the overlap, then the falling half of `φ̂_{a+1}`
//! ([`Timing::data_hat`]). It is adiabatic (the same ramps as the clocks) and
//! for the trapezoid exactly the Fig. 7 timing. The active-low rail is
//! `Vdd` minus the active-high one.

use std::f64::consts::PI;

use crate::harmonic::{Bank, Even};

/// Ticks per clock cycle (and number of phases).
pub const TICKS: usize = 8;

/// The flat time of [`Timing::new`] as a fraction of the ramp time.
pub const FLAT_FRACTION: f64 = 0.25;

/// Samples per tick of the [`Shape::FlatTopSine`] PWL.
pub const SINE_SAMPLES_PER_TICK: usize = 16;

/// Samples per tick of the [`Shape::Harmonic`] PWL: with the flat fraction
/// of [`Timing::new`], every corner of the trapezoid (tick start, ramp end
/// at 0.8 tick) is on this grid, so the trapezoid sampled at these times is
/// exact, and the 11th harmonic gets 29 points per period.
pub const HARMONIC_SAMPLES_PER_TICK: usize = 40;

/// Time after each waveform corner over which [`settle_source`] forces
/// simulator steps of at most [`SETTLE_STEP`], seconds.
pub const SETTLE_SPAN: f64 = 150e-12;

/// Largest simulator step within [`SETTLE_SPAN`] of a corner, seconds. With
/// 1 ps for 300 ps the cells' energies differ by under 0.5% (buffer, AND,
/// 0.5–0.7 V; 2026-11-02) and the runs take about 4× longer.
pub const SETTLE_STEP: f64 = 2e-12;

/// The clock waveform.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Shape {
    /// Linear ramps and flat tops (the paper's quasi-trapezoidal clock).
    Trapezoid,
    /// The ω + 3ω harmonic flat top of #2 §5.
    FlatTopSine,
    /// The trapezoid's odd harmonics up to `Nω` from a resonator bank
    /// ([`crate::harmonic`]; issue #269).
    Harmonic(Bank),
    /// The bank's wave plus even harmonics a real load adds
    /// ([`crate::harmonic::Even`]; issue #370).
    Even(Bank, Even),
    /// The bank's wave plus each phase's own even harmonics (`φ̂_0 .. φ̂_7`,
    /// each in its own rail's reference; issue #478).
    Evens(Bank, [Even; TICKS]),
}

impl Shape {
    /// PWL samples per tick of a sampled shape (`None`: the trapezoid,
    /// written exactly at its corners).
    pub fn samples_per_tick(&self) -> Option<usize> {
        match self {
            Shape::Trapezoid => None,
            Shape::FlatTopSine => Some(SINE_SAMPLES_PER_TICK),
            Shape::Harmonic(_) | Shape::Even(..) | Shape::Evens(..) => {
                Some(HARMONIC_SAMPLES_PER_TICK)
            }
        }
    }

    /// Short label: `trapezoid`, `sine`, `N=<n>` (with ` err` if the bank
    /// has errors).
    pub fn label(&self) -> String {
        match self {
            Shape::Trapezoid => "trapezoid".into(),
            Shape::FlatTopSine => "sine".into(),
            Shape::Harmonic(b) if b.is_ideal() => format!("N={}", b.n),
            Shape::Harmonic(b) if b.is_lanczos() => format!("N={} Lanczos", b.n),
            Shape::Harmonic(b) => format!("N={} err", b.n),
            Shape::Even(b, _) => format!("N={} even", b.n),
            Shape::Evens(b, _) => format!("N={} evens", b.n),
        }
    }
}

/// One clock system: supply, tick timing and shape.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Timing {
    /// Clock high level (the supply), volts.
    pub vdd: f64,
    /// Transition (ramp) time, seconds.
    pub ramp: f64,
    /// Flat time after each ramp within a tick, seconds.
    pub flat: f64,
    /// Waveform shape.
    pub shape: Shape,
}

/// The node of the active-high clock `φ̂_i`, `ph<i mod 8>`.
pub fn hat(i: usize) -> String {
    format!("ph{}", i % TICKS)
}

/// The node of the active-low clock `φ̌_i`: `φ̌_i = φ̂_{i+4}`.
pub fn cup(i: usize) -> String {
    hat(i + TICKS / 2)
}

impl Timing {
    /// A trapezoidal clock with `flat` = [`FLAT_FRACTION`] × `ramp`.
    pub fn new(vdd: f64, ramp: f64) -> Timing {
        Timing {
            vdd,
            ramp,
            flat: FLAT_FRACTION * ramp,
            shape: Shape::Trapezoid,
        }
    }

    /// The same timing with another shape.
    pub fn with_shape(self, shape: Shape) -> Timing {
        Timing { shape, ..self }
    }

    /// Tick length, seconds.
    pub fn tick(&self) -> f64 {
        self.ramp + self.flat
    }

    /// Clock period (8 ticks), seconds.
    pub fn cycle(&self) -> f64 {
        TICKS as f64 * self.tick()
    }

    /// Time of the peak of `φ̂_i` in cycle 0 (centre of its high plateau).
    pub fn peak(&self, i: usize) -> f64 {
        i as f64 * self.tick() + (self.ramp + 4.0 * self.tick()) / 2.0
    }

    fn phase_at(&self, p: usize, t: f64) -> f64 {
        let c = self.cycle();
        let shifted = if p == 0 {
            t
        } else {
            t - p as f64 * self.tick()
        };
        let tau = shifted.rem_euclid(c);
        match self.shape {
            Shape::Trapezoid => {
                let half = 4.0 * self.tick();
                let x = if tau < self.ramp {
                    tau / self.ramp
                } else if tau < half {
                    1.0
                } else if tau < half + self.ramp {
                    1.0 - (tau - half) / self.ramp
                } else {
                    0.0
                };
                self.vdd * x
            }
            Shape::FlatTopSine => {
                let theta = PI / 2.0 + 2.0 * PI * (tau - self.peak(0)) / c;
                flat_top(theta) * self.vdd
            }
            Shape::Harmonic(b) => {
                let theta = 2.0 * PI * (tau - self.peak(0)) / c;
                b.value(self.ramp / c, theta) * self.vdd
            }
            Shape::Even(b, e) => {
                let theta = 2.0 * PI * (tau - self.peak(0)) / c;
                (b.value(self.ramp / c, theta) + e.value(theta)) * self.vdd
            }
            Shape::Evens(b, es) => {
                let theta = 2.0 * PI * (tau - self.peak(0)) / c;
                (b.value(self.ramp / c, theta) + es[p].value(theta)) * self.vdd
            }
        }
    }

    /// `φ̂_0` at time `t` (periodic), volts.
    pub fn phase0(&self, t: f64) -> f64 {
        self.phase_at(0, t)
    }

    /// `φ̂_i` at time `t`, volts.
    pub fn hat_at(&self, i: usize, t: f64) -> f64 {
        self.phase_at(i % TICKS, t)
    }

    /// One data pulse (cycle 0) on the active-high rail of an input to a cell
    /// activated on phase `a`, built from the clocks `wave(i, t)` (`φ̂_i` at
    /// `t`): see the module notes. Zero outside the pulse.
    fn pulse(&self, a: usize, t: f64, wave: &dyn Fn(usize, f64) -> f64) -> f64 {
        let (lead, trail) = (a + TICKS - 1, a + 1);
        let p1 = self.peak(a) - self.tick();
        let p2 = p1 + 2.0 * self.tick();
        let half = 4.0 * self.tick();
        if t < p1 - half || t > p2 + half {
            0.0
        } else if t < p1 {
            wave(lead, t)
        } else if t <= p2 {
            wave(lead, t).max(wave(trail, t))
        } else {
            wave(trail, t)
        }
    }

    /// The active-high rail of an input to a cell activated on phase `a`
    /// (`1 ≤ a`), active in the cycles `c` where `active[c]`, volts.
    pub fn data_hat(&self, a: usize, active: &[bool], t: f64) -> f64 {
        self.data_with(a, active, t, &|i, x| self.hat_at(i, x))
    }

    /// [`Timing::data_hat`] with the clocks `wave(i, t)` in place of
    /// [`Timing::hat_at`] (issue #105: shaped or generated clocks; the
    /// pulse windows stay those of this timing).
    pub fn data_with(
        &self,
        a: usize,
        active: &[bool],
        t: f64,
        wave: &dyn Fn(usize, f64) -> f64,
    ) -> f64 {
        if active.is_empty() || !t.is_finite() {
            return 0.0;
        }
        let p1 = self.peak(a) - self.tick();
        let p2 = p1 + 2.0 * self.tick();
        let half = 4.0 * self.tick();
        let cyc = self.cycle();
        let lo = ((t - (p2 + half)) / cyc).floor() - 1.0;
        let hi = ((t - (p1 - half)) / cyc).ceil() + 2.0;
        let len = active.len() as f64;
        if hi <= 0.0 || lo >= len {
            return 0.0;
        }
        let start = lo.max(0.0) as usize;
        let end = hi.min(len) as usize;
        if start >= end {
            return 0.0;
        }
        (start..end)
            .filter(|&c| active[c])
            .map(|c| self.pulse(a, t - c as f64 * cyc, wave))
            .fold(0.0, f64::max)
    }

    /// The PWL times from 0 to `cycles` clock periods: every tick start and
    /// ramp end (trapezoid; these are all the breakpoints of every phase and
    /// data rail), or [`Shape::samples_per_tick`] per tick (sampled shapes).
    pub fn knots(&self, cycles: usize) -> Vec<f64> {
        let ticks = cycles * TICKS;
        let mut out = Vec::new();
        match self.shape.samples_per_tick() {
            None => {
                for k in 0..ticks {
                    let t0 = k as f64 * self.tick();
                    out.push(t0);
                    if self.flat > 0.0 {
                        out.push(t0 + self.ramp);
                    }
                }
            }
            Some(per) => {
                let dt = self.tick() / per as f64;
                out.extend((0..ticks * per).map(|k| k as f64 * dt));
            }
        }
        out.push(ticks as f64 * self.tick());
        out
    }
}

/// The ω + 3ω flat top normalized to 0..1: `[1 + 9/8 (sin θ + sin 3θ / 9)] / 2`.
pub fn flat_top(theta: f64) -> f64 {
    0.5 * (1.0 + 9.0 / 8.0 * (theta.sin() + (3.0 * theta).sin() / 9.0))
}

/// An ngspice `PWL(...)` of `f` at the times `knots`.
pub fn pwl(knots: &[f64], f: impl Fn(f64) -> f64) -> String {
    let pts: Vec<String> = knots
        .iter()
        .map(|&t| format!("{t:.6e} {:.9e}", f(t)))
        .collect();
    let out = format!("PWL({})", pts.join(" "));
    recant_meter::charge(recant_meter::Unit::Deck, out.len() as u64);
    out
}

/// The times `corners` (sorted) and, after each, points every
/// [`SETTLE_STEP`] for [`SETTLE_SPAN`] (or up to the next corner).
pub fn settle_knots(corners: &[f64]) -> Vec<f64> {
    let mut out = Vec::new();
    for (k, &c) in corners.iter().enumerate() {
        let next = corners.get(k + 1).copied().unwrap_or(c);
        out.push(c);
        let mut j = 1;
        while (j as f64) * SETTLE_STEP < SETTLE_SPAN
            && c + (j as f64) * SETTLE_STEP < next * (1.0 - 1e-12)
        {
            out.push(c + j as f64 * SETTLE_STEP);
            j += 1;
        }
    }
    out
}

/// A zero-volt source `Vknots kn 0` (with `Rknots` to ground) whose PWL
/// points are [`settle_knots`] of `corners`. ngspice puts a breakpoint at
/// every PWL point of any source, so the simulator steps at most
/// [`SETTLE_STEP`] (often less: it restarts with a short backward-Euler step
/// after each breakpoint) for [`SETTLE_SPAN`] after every corner of the real
/// sources, without changing them. **Why:** the trapezoidal rule with steps
/// much longer than a node's time constant `τ` does not damp the transient
/// that starts at a ramp corner; the node keeps ringing by about `τ dV/dt`,
/// which changes the energy the sources exchange by the order of the
/// adiabatic loss itself (the RC check was off by +58% at `T = 1000 τ` with
/// steps of `T/40`; with this source it is within 0.07% at every ramp, and
/// halving the step changes a cell's energy by under 0.5%; issue #88).
pub fn settle_source(corners: &[f64]) -> String {
    let k = settle_knots(corners);
    format!("Vknots kn 0 {}\nRknots kn 0 1e9\n", pwl(&k, |_| 0.0))
}

/// The 8 clock sources `Vph<i> ph<i> 0 PWL(...)` of the clocks `wave(i, t)`
/// at the times `knots` (for the ideal clocks of `t` over `cycles` periods:
/// `t.knots(cycles)` and [`Timing::hat_at`]).
pub fn sources(knots: &[f64], wave: &dyn Fn(usize, f64) -> f64) -> String {
    (0..TICKS)
        .map(|i| format!("V{} {} 0 {}\n", hat(i), hat(i), pwl(knots, |x| wave(i, x))))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn phases_and_complements() {
        let t = Timing::new(0.7, 100e-12);
        let tick = t.tick();
        assert!(close(tick, 125e-12) && close(t.cycle(), 1e-9));
        // φ̂_i rises in tick i and falls in tick i + 4
        for i in 0..TICKS {
            let at = |k: f64| t.hat_at(i, (i as f64 + k) * tick);
            assert!(close(at(0.0), 0.0), "{i}");
            assert!(close(at(0.4), 0.7 * 0.5), "{i} mid-rise");
            for k in [1.0, 2.0, 3.0, 3.99] {
                assert!(close(at(k), 0.7), "{i} high at {k}");
            }
            assert!(close(at(4.4), 0.35), "{i} mid-fall");
            for k in [5.0, 6.0, 7.0, 7.99] {
                assert!(close(at(k), 0.0), "{i} low at {k}");
            }
        }
        // φ̌_i = φ̂_{i+4} is the complement of φ̂_i at every instant
        assert_eq!(cup(1), "ph5");
        assert_eq!(cup(6), "ph2");
        for k in 0..400 {
            let x = k as f64 * t.cycle() / 400.0;
            for i in 0..TICKS {
                assert!(close(t.hat_at(i, x) + t.hat_at(i + 4, x), 0.7));
            }
        }
    }

    #[test]
    fn data_pulse_matches_fig7() {
        let t = Timing::new(0.5, 40e-12);
        let tick = t.tick();
        // input to a cell on φ_1: rises in tick 0, valid ticks 1..5, falls
        // in tick 6, low in tick 7
        let v = |k: f64| t.data_hat(1, &[true, false], k * tick);
        assert!(close(v(0.0), 0.0) && close(v(0.4), 0.25));
        for k in [0.8, 1.0, 3.0, 5.0, 5.99] {
            assert!(close(v(k), 0.5), "high at {k}");
        }
        assert!(close(v(6.4), 0.25));
        for k in [6.8, 7.5, 8.0, 9.0, 15.0] {
            assert!(close(v(k), 0.0), "low at {k}");
        }
        // back-to-back active cycles return to 0 for one tick (tick 7)
        let w = |k: f64| t.data_hat(1, &[true, true], k * tick);
        assert!(close(w(7.5), 0.0) && close(w(10.0), 0.5));
    }

    #[test]
    fn flat_top_shape() {
        // V'(π/2) = V''(π/2) = 0: flat to second order at the peak
        assert!(close(flat_top(PI / 2.0), 1.0));
        assert!(close(flat_top(-PI / 2.0), 0.0));
        let d = 1e-3;
        assert!((flat_top(PI / 2.0 + d) - 1.0).abs() < 1e-9);
        let t = Timing::new(0.6, 50e-12).with_shape(Shape::FlatTopSine);
        assert!(close(t.hat_at(3, t.peak(3)), 0.6));
        assert!(close(t.hat_at(3, t.peak(3) + 4.0 * t.tick()), 0.0));
        for k in 0..64 {
            let x = k as f64 * t.cycle() / 64.0;
            assert!(close(t.hat_at(2, x) + t.hat_at(6, x), 0.6));
        }
    }

    #[test]
    fn pwl_text_and_knots() {
        let t = Timing::new(0.7, 10e-12);
        let k = t.knots(1);
        assert_eq!(k.len(), 2 * TICKS + 1);
        assert!(close(*k.last().unwrap(), t.cycle()));
        let s = sources(&t.knots(1), &|i, x| t.hat_at(i, x));
        assert_eq!(s.lines().count(), TICKS);
        assert!(
            s.starts_with("Vph0 ph0 0 PWL(0.000000e0 0.000000000e0 1.000000e-11 7.000000000e-1 ")
        );
        let flat0 = Timing { flat: 0.0, ..t };
        assert_eq!(flat0.knots(2).len(), 2 * TICKS + 1);
        let sine = t.with_shape(Shape::FlatTopSine);
        assert_eq!(sine.knots(1).len(), TICKS * SINE_SAMPLES_PER_TICK + 1);
        // 2 ps points for 150 ps after each corner, or up to the next one
        let s = settle_knots(&[0.0, 2.5e-12, 1e-9, 2e-9]);
        assert_eq!(s.len(), 2 + 75 + 75 + 1);
        assert!(close(s[2], 2.5e-12) && close(s[3], 4.5e-12) && close(s[76], 150.5e-12));
        assert!(close(s[77], 1e-9) && close(s[152], 2e-9));
        assert!(
            settle_source(&[0.0, 2e-12])
                .starts_with("Vknots kn 0 PWL(0.000000e0 0.000000000e0 2.000000e-12 ")
        );
    }

    #[test]
    fn per_phase_evens_give_each_rail_its_own_vector_in_its_own_reference() {
        let b = Bank::ideal(9);
        let es: [Even; TICKS] = std::array::from_fn(|p| Even {
            amp: [0.001 * (p + 1) as f64, 0.0005, 0.0],
            phase: [0.2 * p as f64, -0.3, 0.0],
        });
        let multi = Timing::new(0.7, 10e-9).with_shape(Shape::Evens(b, es));
        assert_eq!(
            multi.shape.samples_per_tick(),
            Some(HARMONIC_SAMPLES_PER_TICK)
        );
        assert_eq!(multi.shape.label(), "N=9 evens");
        for (p, &ep) in es.iter().enumerate() {
            let single = Timing::new(0.7, 10e-9).with_shape(Shape::Even(b, ep));
            for k in 0..32 {
                let x = k as f64 * multi.cycle() / 32.0;
                assert!(
                    close(multi.hat_at(p, x), single.hat_at(p, x)),
                    "ph {p} k {k}"
                );
            }
        }
        assert!(!close(
            multi.hat_at(0, multi.peak(0)),
            multi.hat_at(5, multi.peak(5))
        ));
    }

    #[test]
    fn data_with_bounded_scan_matches_full_scan() {
        let t = Timing::new(0.7, 10e-9);
        let active: Vec<bool> = (0..64).map(|k| (k * 7 + 3) % 5 < 2).collect();
        let wave = |i: usize, x: f64| t.hat_at(i, x);
        for a in 1..=TICKS {
            for s in 0..200 {
                let x = (s as f64 - 10.0) * t.cycle() / 3.0;
                let fast = t.data_with(a, &active, x, &wave);
                let brute = active
                    .iter()
                    .enumerate()
                    .filter(|(_, on)| **on)
                    .map(|(c, _)| t.pulse(a, x - c as f64 * t.cycle(), &wave))
                    .fold(0.0, f64::max);
                assert_eq!(fast, brute, "a={a} s={s} x={x}");
            }
        }
    }
}
