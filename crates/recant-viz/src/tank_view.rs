//! View 2: a kernel's per-cycle, per-phase tank load, from
//! `recant_engine::tank_trace::rows` ([`Trace`]).
//!
//! The top panel is a heat map of each cycle's operation stages on each of
//! the eight phases (`Row::op_stages`); the bottom panel is the cycle's
//! data load (`Row::data_f`) and ballast (`Row::ballast_f`) in pF. A long
//! run shows a window of its first cycles, stated in the subtitle; the
//! held-bit stages, the peak and the mean load are of the whole run. Every
//! cell, marker and stated figure is tagged with its exact source value.

use recant_engine::tank_trace::{Row, Trace};

use crate::chart::{self, Frame, Mark};
use crate::markup::{Doc, exact, px};
use crate::palette::{RAMP_STEPS, ramp_class};
use crate::scale::{Linear, Tick, nice_step};

/// One kernel's trace, as the view draws it.
#[derive(Clone, Copy, Debug)]
pub struct TankPanel<'a> {
    /// The kernel's name (`Case::name`).
    pub kernel: &'a str,
    /// Its short name (`Case::key`).
    pub key: &'a str,
    /// The trace.
    pub trace: &'a Trace,
    /// The most cycles drawn (at least 1).
    pub window: usize,
}

impl TankPanel<'_> {
    /// The cycles drawn: the first `window` of the run (all of a shorter
    /// run).
    pub fn shown(&self) -> usize {
        self.trace.rows.len().min(self.window.max(1))
    }

    /// Refuse a trace the view cannot draw: one without cycles, or a
    /// shown cycle's figure, or the run's peak or mean, that is not a
    /// finite number at or above 0.
    pub fn check(&self) -> Result<(), String> {
        let t = self.trace;
        let key = self.key;
        if t.rows.is_empty() {
            return Err(format!("{key}: the trace has no cycles"));
        }
        let ok = |v: f64| v.is_finite() && v >= 0.0;
        for (c, r) in t.rows[..self.shown()].iter().enumerate() {
            let all = r.op_stages.iter().chain([&r.data_f, &r.ballast_f]);
            if let Some(v) = all.copied().find(|v| !ok(*v)) {
                return Err(format!("{key}: cycle {c} has the figure {v}"));
            }
        }
        match ok(t.peak_f()) && ok(t.mean_f()) {
            true => Ok(()),
            false => Err(format!(
                "{key}: peak {} F, mean {} F",
                t.peak_f(),
                t.mean_f()
            )),
        }
    }
}

/// A per-cycle figure of a trace row.
type Column = fn(&Row) -> f64;

const W: f64 = 880.0;
const H: f64 = 520.0;
const ROW: f64 = 18.0;

fn heat_frame(phases: usize) -> Frame {
    let top = 96.0;
    Frame {
        w: W,
        h: H,
        left: 64.0,
        right: 24.0,
        top,
        bottom: H - top - ROW * phases as f64,
    }
}

const LOAD: Frame = Frame {
    w: W,
    h: H,
    left: 64.0,
    right: 24.0,
    top: 290.0,
    bottom: 56.0,
};

/// A stated figure: a `<tspan>` tagged with the exact source text.
fn fact(doc: &mut Doc, series: &str, source: &str, text: &str) {
    doc.open(
        "tspan",
        &[
            ("data-series", &series),
            ("data-index", &0),
            ("data-source", &source),
        ],
    );
    doc.text(text);
    doc.close();
}

fn subtitle(doc: &mut Doc, p: &TankPanel, f: &Frame) {
    let t = p.trace;
    doc.open("text", &[("x", &px(f.x0())), ("y", &"40")]);
    doc.text(&format!(
        "first {} of {} cycles; held-bit stages per phase ",
        p.shown(),
        t.rows.len()
    ));
    let hold = t.rows.first().map_or(0, |r| r.hold_stages);
    fact(doc, "hold_stages", &hold.to_string(), &hold.to_string());
    doc.text("; peak load ");
    fact(
        doc,
        "peak_f",
        &exact(t.peak_f()),
        &format!("{:.2} pF", t.peak_f() * 1e12),
    );
    doc.text(", mean ");
    fact(
        doc,
        "mean_f",
        &exact(t.mean_f()),
        &format!("{:.2} pF", t.mean_f() * 1e12),
    );
    doc.text(&format!(" over the run; ballast {} bits", t.bits));
    doc.close();
    doc.nl();
}

fn ramp_legend(doc: &mut Doc, max: f64) {
    let x = W - 24.0 - 84.0 - 22.0 * (RAMP_STEPS + 1) as f64 - 120.0;
    doc.open("g", &[("class", &"legend")]);
    doc.text_el(
        "text",
        &[("x", &px(x)), ("y", &"74")],
        "op stages per phase:",
    );
    for c in 0..=RAMP_STEPS {
        let class = format!("q{c}");
        let cx = x + 120.0 + 22.0 * c as f64;
        doc.leaf(
            "rect",
            &[
                ("class", &class),
                ("x", &px(cx)),
                ("y", &"64"),
                ("width", &"20"),
                ("height", &"12"),
            ],
        );
    }
    let end = x + 120.0 + 22.0 * (RAMP_STEPS + 1) as f64;
    doc.text_el(
        "text",
        &[("x", &px(end + 4.0)), ("y", &"74")],
        &format!("0 – {max:.1}"),
    );
    doc.close();
    doc.nl();
}

/// The view as a standalone SVG; refused for a trace
/// [`TankPanel::check`] refuses.
pub fn svg(p: &TankPanel) -> Result<String, String> {
    p.check()?;
    let t = p.trace;
    let shown = p.shown();
    let rows = &t.rows[..shown];
    let phases = rows.first().map_or(0, |r| r.op_stages.len());
    let heat = heat_frame(phases);
    let mut doc = Doc::new();
    chart::begin(
        &mut doc,
        &heat,
        "tank",
        &[
            ("data-kernel", &p.key),
            ("data-mode", &t.mode.name()),
            ("data-cycles", &shown),
        ],
        &format!("Tank-load trace: {} ({})", p.kernel, t.mode.name()),
        "Per-cycle operation stages on each of the 8 clock phases, and the cycle's data load and ballast, from recant_engine::tank_trace::rows.",
    );
    doc.text_el(
        "text",
        &[("class", &"title"), ("x", &px(heat.x0())), ("y", &"22")],
        &format!(
            "Tank-load trace: {} ({}, 8 phases per cycle)",
            p.kernel,
            t.mode.name()
        ),
    );
    subtitle(&mut doc, p, &heat);
    let x = Linear {
        d0: 0.0,
        d1: shown as f64,
        r0: heat.x0(),
        r1: heat.x1(),
    };
    let band = x.at(1.0) - x.at(0.0);
    let max = rows
        .iter()
        .flat_map(|r| r.op_stages.iter().copied())
        .fold(0.0, f64::max);
    ramp_legend(&mut doc, max);
    let yt: Vec<Tick> = (0..phases)
        .map(|i| (heat.y1() + ROW * (i as f64 + 0.5), format!("φ{i}")))
        .collect();
    chart::y_axis(&mut doc, &heat, &yt, "phase");
    for i in 0..phases {
        let series = format!("phase {i}");
        doc.open("g", &[("data-series", &series)]);
        let y = px(heat.y1() + ROW * i as f64 + 1.0);
        for (c, r) in rows.iter().enumerate() {
            let v = r.op_stages[i];
            let class = format!("q{}", ramp_class(v, max));
            let tip = format!("cycle {c}, φ{i}: {v} op stages");
            chart::datum(
                &mut doc,
                "rect",
                &[
                    ("class", &class),
                    ("x", &px(x.at(c as f64))),
                    ("y", &y),
                    ("width", &px((band - 1.0).max(0.5))),
                    ("height", &px(ROW - 2.0)),
                ],
                &series,
                c,
                v,
                &tip,
            );
        }
        doc.close();
        doc.nl();
    }
    let top = rows
        .iter()
        .map(|r| r.data_f.max(r.ballast_f))
        .fold(0.0, f64::max);
    let y = Linear::zero_to(top * 1e12, LOAD.y0(), LOAD.y1());
    chart::y_axis(&mut doc, &LOAD, &y.ticks(4), "load (pF)");
    let step = nice_step(shown as f64, 8).max(1.0) as usize;
    let xt: Vec<Tick> = (0..shown)
        .step_by(step)
        .map(|c| (x.at(c as f64 + 0.5), c.to_string()))
        .collect();
    chart::x_axis(&mut doc, &LOAD, &xt, "cycle");
    chart::legend(
        &mut doc,
        LOAD.x0(),
        LOAD.y1() - 16.0,
        &[
            (0, "data load (data_f)", Mark::Dot),
            (1, "ballast (ballast_f)", Mark::Dot),
        ],
    );
    let lines: [(&str, Column); 2] = [("data_f", |r| r.data_f), ("ballast_f", |r| r.ballast_f)];
    for (slot, (series, get)) in lines.iter().enumerate() {
        let pts: Vec<(f64, f64)> = rows
            .iter()
            .enumerate()
            .map(|(c, r)| (x.at(c as f64 + 0.5), y.at(get(r) * 1e12)))
            .collect();
        doc.open("g", &[("data-series", series)]);
        chart::polyline(&mut doc, slot, &pts);
        let class = format!("m{slot}");
        for (c, (r, (cx, cy))) in rows.iter().zip(&pts).enumerate() {
            let tip = format!("cycle {c}: {series} = {:.4} pF", get(r) * 1e12);
            chart::datum(
                &mut doc,
                "circle",
                &[
                    ("class", &class),
                    ("cx", &px(*cx)),
                    ("cy", &px(*cy)),
                    ("r", &"2.6"),
                ],
                series,
                c,
                get(r),
                &tip,
            );
        }
        doc.close();
        doc.nl();
    }
    Ok(doc.finish())
}
