//! View 6: a kernel's constant-capacitance tank (#2 §4.1). The analytic
//! model's ballast, `recant_sim::ballast::ballast_trace`, on the tank
//! `recant_sim::ballast::tank_for` sizes to the run's peak data load,
//! overlaid on the engine's trace, `recant_engine::tank_trace::rows`.
//!
//! Four lines in pF per cycle, kept apart: the data capacitance
//! (`Row::data_f`), the model's ballast capacitance (`ballast_trace`), the
//! engine's planned ballast (`Row::ballast_f`, binary-weighted groups,
//! dashed) and the total load, data plus the model's ballast, which is
//! flat at the tank. A long run shows a window of its first cycles; the
//! tank is the whole run's. Every marker and the stated tank carry their
//! exact source value.

use recant_sim::ballast::{ballast_trace, tank_for};

use crate::chart::{self, Frame, Mark};
use crate::markup::{Doc, exact, px};
use crate::scale::{Linear, Tick, nice_step};
use crate::tank_view::TankPanel;

/// The model's tank for a trace: its capacitance and the ballast of each
/// cycle of the run, F.
#[derive(Clone, Debug, PartialEq)]
pub struct Overlay {
    /// The tank, `tank_for` of the run's data loads.
    pub tank_f: f64,
    /// Each cycle's ballast, `ballast_trace` of the data loads on the tank.
    pub ballast_f: Vec<f64>,
}

/// The model's overlay of `p`'s trace; refused for a trace without
/// cycles, or with a data load that is not a finite capacitance at or
/// above 0 (`tank_for` gives no tank).
pub fn overlay(p: &TankPanel) -> Result<Overlay, String> {
    let active: Vec<f64> = p.trace.rows.iter().map(|r| r.data_f).collect();
    let tank_f = tank_for(&active).ok_or(format!(
        "{}: no tank for the data loads (no cycles, or a load not finite and at or above 0)",
        p.key
    ))?;
    let ballast_f = ballast_trace(&active, tank_f).ok_or(format!(
        "{}: a data load above the tank of {tank_f} F",
        p.key
    ))?;
    Ok(Overlay { tank_f, ballast_f })
}

const F: Frame = Frame {
    w: 880.0,
    h: 420.0,
    left: 64.0,
    right: 24.0,
    top: 96.0,
    bottom: 56.0,
};

/// A per-cycle series: its name, legend text, slot, dashed, and values.
type Line<'a> = (&'a str, &'a str, usize, bool, Vec<f64>);

fn line(doc: &mut Doc, l: &Line, x: &Linear, y: &Linear) {
    let (series, _, slot, dashed, values) = l;
    let pts: Vec<(f64, f64)> = values
        .iter()
        .enumerate()
        .map(|(c, v)| (x.at(c as f64 + 0.5), y.at(v * 1e12)))
        .collect();
    doc.open("g", &[("data-series", series)]);
    let class = match dashed {
        true => format!("l{slot} dash"),
        false => format!("l{slot}"),
    };
    let points: Vec<String> = pts
        .iter()
        .map(|(a, b)| format!("{},{}", px(*a), px(*b)))
        .collect();
    doc.leaf(
        "polyline",
        &[
            ("class", &class),
            ("points", &points.join(" ")),
            ("aria-hidden", &"true"),
        ],
    );
    let m = format!("m{slot}");
    for (c, (v, (cx, cy))) in values.iter().zip(&pts).enumerate() {
        let tip = format!("cycle {c}: {series} = {:.4} pF", v * 1e12);
        chart::datum(
            doc,
            "circle",
            &[
                ("class", &m),
                ("cx", &px(*cx)),
                ("cy", &px(*cy)),
                ("r", &"2.4"),
            ],
            series,
            c,
            *v,
            &tip,
        );
    }
    doc.close();
    doc.nl();
}

/// The view as a standalone SVG; refused for a trace
/// [`TankPanel::check`] or [`overlay`] refuses.
pub fn svg(p: &TankPanel) -> Result<String, String> {
    p.check()?;
    let o = overlay(p)?;
    let shown = p.shown();
    let rows = &p.trace.rows[..shown];
    let model = &o.ballast_f[..shown];
    let mut doc = Doc::new();
    chart::begin(
        &mut doc,
        &F,
        "ballast",
        &[
            ("data-kernel", &p.key),
            ("data-mode", &p.trace.mode.name()),
            ("data-cycles", &shown),
        ],
        &format!(
            "Constant-capacitance tank: {} ({})",
            p.kernel,
            p.trace.mode.name()
        ),
        "Per-cycle data capacitance, the analytic model's ballast (recant_sim::ballast::ballast_trace, on the tank that tank_for sizes to the peak data load), the engine's planned ballast (recant_engine::tank_trace::rows) and the flat total load.",
    );
    doc.text_el(
        "text",
        &[("class", &"title"), ("x", &px(F.x0())), ("y", &"22")],
        &format!(
            "Constant-capacitance tank: {} ({})",
            p.kernel,
            p.trace.mode.name()
        ),
    );
    doc.open("text", &[("x", &px(F.x0())), ("y", &"40")]);
    doc.text(&format!(
        "first {shown} of {} cycles; tank sized to the run's peak data load: ",
        p.trace.rows.len()
    ));
    doc.open(
        "tspan",
        &[
            ("data-series", &"tank_f"),
            ("data-index", &0),
            ("data-source", &exact(o.tank_f)),
        ],
    );
    doc.text(&format!("{:.2} pF", o.tank_f * 1e12));
    doc.close();
    doc.text("; total = data + ballast_trace");
    doc.close();
    doc.nl();
    let lines: [Line; 4] = [
        (
            "data_f",
            "data (data_f)",
            0,
            false,
            rows.iter().map(|r| r.data_f).collect(),
        ),
        (
            "ballast_trace",
            "ballast (ballast_trace)",
            1,
            false,
            model.to_vec(),
        ),
        (
            "ballast_f",
            "engine ballast (ballast_f)",
            6,
            true,
            rows.iter().map(|r| r.ballast_f).collect(),
        ),
        (
            "total_f",
            "total load",
            3,
            false,
            rows.iter().zip(model).map(|(r, b)| r.data_f + b).collect(),
        ),
    ];
    let top = lines
        .iter()
        .flat_map(|l| l.4.iter().copied())
        .fold(o.tank_f, f64::max);
    let x = Linear {
        d0: 0.0,
        d1: shown as f64,
        r0: F.x0(),
        r1: F.x1(),
    };
    let y = Linear::zero_to(top * 1e12, F.y0(), F.y1());
    chart::y_axis(&mut doc, &F, &y.ticks(5), "capacitance (pF)");
    let step = nice_step(shown as f64, 8).max(1.0) as usize;
    let xt: Vec<Tick> = (0..shown)
        .step_by(step)
        .map(|c| (x.at(c as f64 + 0.5), c.to_string()))
        .collect();
    chart::x_axis(&mut doc, &F, &xt, "cycle");
    let items: Vec<(usize, &str, Mark)> = lines.iter().map(|l| (l.2, l.1, Mark::Dot)).collect();
    chart::legend(&mut doc, F.x0(), 68.0, &items);
    // The flat total first, so the lines it meets are drawn over it.
    for k in [3, 0, 1, 2] {
        line(&mut doc, &lines[k], &x, &y);
    }
    Ok(doc.finish())
}
