//! View 1: the eight power-clock phases over one clock cycle, each the
//! flat-top wave of `recant_sim::waveform::flat_top` (#2 §5) at the
//! phase origin of the SPICE decks' clocks, `recant_spice::clocks`
//! ([`Shape::FlatTopSine`]).
//!
//! A clock cycle is [`TICKS`] ticks. Phase `i` is phase 0 delayed by `i`
//! ticks, and phase 0 peaks at `Timing::peak(0)`, the centre of the
//! trapezoid's high plateau: `(ramp + 4·tick) / 2`, 2.4 ticks with
//! [`recant_spice::clocks::FLAT_FRACTION`] = 1/4. At time `t` phase `i` is
//! `flat_top(π/2 + 2π·(τ − peak₀)/cycle)`, `τ = (t − i·tick) mod cycle`,
//! the angle `Timing::hat_at` takes, so each sample is
//! `Timing::hat_at(i, t) / vdd` bit for bit. The timing has `vdd = 1`
//! (values are fractions of Vdd); the shape depends only on `t / cycle`.
//! Samples are `t = j·cycle/n`, `j = 0..=n` so the cycle closes. Every
//! sample is a marker tagged with its value.

use std::f64::consts::PI;

use recant_sim::waveform::flat_top;
use recant_spice::clocks::{Shape, TICKS, Timing};

use crate::chart::{self, Frame, Mark};
use crate::markup::{Doc, px};
use crate::scale::{Linear, Tick};

/// The phases of the power clock.
pub const PHASES: usize = TICKS;

/// The eight phases sampled over one cycle.
#[derive(Clone, Debug, PartialEq)]
pub struct ClockWaves {
    /// The clock timing the phases are drawn at ([`timing`]).
    pub timing: Timing,
    /// Samples per cycle, `n` (each phase has `n + 1` values).
    pub samples: usize,
    /// `values[i][j]`: phase `i` at [`sample_time`] `j`, fraction of Vdd.
    pub values: Vec<Vec<f64>>,
}

/// The view's clock: the flat-top shape of `recant_spice::clocks` at
/// `vdd = 1` and a ramp of 1 (time unit arbitrary: the axis is in ticks).
pub fn timing() -> Timing {
    Timing::new(1.0, 1.0).with_shape(Shape::FlatTopSine)
}

/// The time of sample `j` of `samples` per cycle.
pub fn sample_time(t: &Timing, j: usize, samples: usize) -> f64 {
    j as f64 * t.cycle() / samples as f64
}

/// The flat-top angle of phase `i` at time `t`, as
/// `recant_spice::clocks::Timing::hat_at` takes it for
/// [`Shape::FlatTopSine`] (module docs).
pub fn theta(timing: &Timing, i: usize, t: f64) -> f64 {
    let c = timing.cycle();
    let shifted = match i % PHASES {
        0 => t,
        p => t - p as f64 * timing.tick(),
    };
    let tau = shifted.rem_euclid(c);
    PI / 2.0 + 2.0 * PI * (tau - timing.peak(0)) / c
}

/// The eight phases at `samples` points per cycle (at least 1).
pub fn waves(samples: usize) -> ClockWaves {
    let samples = samples.max(1);
    let t = timing();
    let values = (0..PHASES)
        .map(|i| {
            (0..=samples)
                .map(|j| flat_top(theta(&t, i, sample_time(&t, j, samples))))
                .collect()
        })
        .collect();
    ClockWaves {
        timing: t,
        samples,
        values,
    }
}

const FRAME: Frame = Frame {
    w: 880.0,
    h: 380.0,
    left: 64.0,
    right: 24.0,
    top: 76.0,
    bottom: 56.0,
};

/// The view as a standalone SVG.
pub fn svg(w: &ClockWaves) -> String {
    let f = FRAME;
    let mut doc = Doc::new();
    let n = w.samples;
    chart::begin(
        &mut doc,
        &f,
        "clock",
        &[("data-samples", &n)],
        "8-phase power clock (flat-top wave)",
        "Each of the 8 power-clock phases over one clock cycle: recant_sim::waveform::flat_top at the phase origin of recant_spice::clocks (FlatTopSine), phase i delayed by i ticks.",
    );
    let tm = &w.timing;
    let peak = tm.peak(0) / tm.tick();
    chart::heading(
        &mut doc,
        &f,
        "8-phase power clock: flat-top wave V(θ) = Vdd/2·[1 + 9/8·(sin θ + sin 3θ / 9)]",
        &format!(
            "recant_sim::waveform::flat_top at recant_spice::clocks' origin: φ0 peaks at tick {peak} (plateau centre), φi i ticks later; {n} samples per cycle"
        ),
    );
    let x = Linear {
        d0: 0.0,
        d1: PHASES as f64,
        r0: f.x0(),
        r1: f.x1(),
    };
    let y = Linear {
        d0: 0.0,
        d1: 1.0,
        r0: f.y0(),
        r1: f.y1(),
    };
    chart::y_axis(&mut doc, &f, &y.ticks(5), "V / Vdd");
    let xt: Vec<Tick> = (0..=PHASES)
        .map(|t| (x.at(t as f64), t.to_string()))
        .collect();
    chart::x_axis(&mut doc, &f, &xt, "time (ticks of one clock cycle)");
    let names: Vec<String> = (0..PHASES).map(|i| format!("φ{i}")).collect();
    let items: Vec<(usize, &str, Mark)> = names
        .iter()
        .enumerate()
        .map(|(i, s)| (i, s.as_str(), Mark::Dot))
        .collect();
    chart::legend(&mut doc, f.x0(), 60.0, &items);
    let tick = |j: usize| sample_time(tm, j, n) / tm.tick();
    for (i, phase) in w.values.iter().enumerate() {
        let pts: Vec<(f64, f64)> = phase
            .iter()
            .enumerate()
            .map(|(j, v)| (x.at(tick(j)), y.at(*v)))
            .collect();
        let series = format!("phase {i}");
        doc.open("g", &[("data-series", &series)]);
        chart::polyline(&mut doc, i, &pts);
        let class = format!("m{i}");
        for (j, (v, (cx, cy))) in phase.iter().zip(&pts).enumerate() {
            let tip = format!("φ{i}, tick {:.3}: V/Vdd = {v:.4}", tick(j));
            chart::datum(
                &mut doc,
                "circle",
                &[
                    ("class", &class),
                    ("cx", &px(*cx)),
                    ("cy", &px(*cy)),
                    ("r", &"2.2"),
                ],
                &series,
                j,
                *v,
                &tip,
            );
        }
        doc.close();
        doc.nl();
    }
    doc.finish()
}
