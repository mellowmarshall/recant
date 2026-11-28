//! View 1: the eight power-clock phases over one clock cycle, each the
//! flat-top wave of `recant_sim::waveform::flat_top` (#2 §5).
//!
//! A clock cycle is [`TICKS_PER_CYCLE`] ticks; phase `i` is the same wave
//! one tick (2π / 8 of the cycle) later than phase `i − 1`
//! (`recant_spice::clocks`: phase `i` goes active in tick `i`). Phase `i`
//! at sample `j` of `n` is `flat_top(2π·j/n − i·2π/8)` as a fraction of
//! Vdd, `j = 0..=n` so the cycle closes. Every sample is a marker tagged
//! with that value.

use std::f64::consts::PI;

use recant_engine::timing::TICKS_PER_CYCLE;
use recant_sim::waveform::flat_top;

use crate::chart::{self, Frame};
use crate::markup::{Doc, px};
use crate::scale::{Linear, Tick};

/// The phases of the power clock.
pub const PHASES: usize = TICKS_PER_CYCLE as usize;

/// The eight phases sampled over one cycle.
#[derive(Clone, Debug, PartialEq)]
pub struct ClockWaves {
    /// Samples per cycle, `n` (each phase has `n + 1` values).
    pub samples: usize,
    /// `values[i][j]`: phase `i` at sample `j`, fraction of Vdd.
    pub values: Vec<Vec<f64>>,
}

/// The phase angle of sample `j` of `samples` per cycle, radians.
pub fn theta(j: usize, samples: usize) -> f64 {
    2.0 * PI * j as f64 / samples as f64
}

/// The delay of phase `i`, radians: `i` ticks of the cycle.
pub fn phase_delay(i: usize) -> f64 {
    2.0 * PI * i as f64 / PHASES as f64
}

/// The eight phases at `samples` points per cycle (at least 1).
pub fn waves(samples: usize) -> ClockWaves {
    let samples = samples.max(1);
    let values = (0..PHASES)
        .map(|i| {
            (0..=samples)
                .map(|j| flat_top(theta(j, samples) - phase_delay(i)))
                .collect()
        })
        .collect();
    ClockWaves { samples, values }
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
        "Each of the 8 power-clock phases over one clock cycle: recant_sim::waveform::flat_top, phase i delayed by i ticks.",
    );
    chart::heading(
        &mut doc,
        &f,
        "8-phase power clock: flat-top wave V(θ) = Vdd/2·[1 + 9/8·(sin θ + sin 3θ / 9)]",
        &format!(
            "recant_sim::waveform::flat_top, {n} samples per cycle; phase i delayed by i of {PHASES} ticks"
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
    let items: Vec<(usize, &str)> = names.iter().map(String::as_str).enumerate().collect();
    chart::legend(&mut doc, f.x0(), 60.0, &items);
    let tick = |j: usize| PHASES as f64 * j as f64 / n as f64;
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
