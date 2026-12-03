//! View 7: the register charge-state map of a real compiled program on
//! the PISA-T emulator ([`crate::charge_run`]), forward and then back.
//!
//! One row per register that holds charge at some step (the others hold
//! 0 throughout), one column per `bin` emulator steps: the forward run on
//! the left, the backward run from its end on the right, on one step
//! scale. A column is drawn in the state [`crate::charge_run::drawn`]
//! picks from the steps the register spends in each state over it (a park
//! shows if it lasts one step). Every cell carries those counts
//! (`data-steps`, in `zero live peak nullzero` order), its state and, as
//! its `data-source`, the steps in that state. The heading states the
//! peak live and parked registers and the registers at 0 when the
//! backward run has given back the start.

use std::fmt::Display;

use crate::charge_run::{Charge, ChargeRun, Steps, counts, drawn};
use crate::chart::{self, Frame};
use crate::markup::{Doc, exact, px};
use crate::scale::{Linear, Tick, nice_step};

const W: f64 = 880.0;
const LEFT: f64 = 140.0;
const RIGHT: f64 = 24.0;
const TOP: f64 = 132.0;
const BOTTOM: f64 = 56.0;
/// The gap between the forward and the backward half.
const GAP: f64 = 14.0;

/// The frame for `rows` register rows.
fn frame(rows: usize) -> Frame {
    Frame {
        w: W,
        h: TOP + row_h(rows) * rows as f64 + BOTTOM,
        left: LEFT,
        right: RIGHT,
        top: TOP,
        bottom: BOTTOM,
    }
}

/// A row's height: 16 for a few rows, 14 for many.
fn row_h(rows: usize) -> f64 {
    match rows <= 12 {
        true => 16.0,
        false => 14.0,
    }
}

/// One direction: its name, its steps and the left edge of its half.
struct Half<'a> {
    name: &'static str,
    steps: &'a Steps,
    x0: f64,
}

/// Refuse a run the view cannot draw: no steps either way, a step that
/// does not have one state per register, or no register that holds charge.
fn check(r: &ChargeRun) -> Result<(), String> {
    let n = r.homes.len();
    let all = r.forward.iter().chain(&r.backward);
    if r.forward.is_empty() || r.backward.is_empty() {
        return Err(format!("{}: a run without steps", r.key));
    }
    if all.clone().any(|s| s.len() != n) {
        return Err(format!("{}: a step without {n} register states", r.key));
    }
    if r.charged().is_empty() {
        return Err(format!("{}: no register holds charge", r.key));
    }
    Ok(())
}

/// A summary figure in the subtitle: text, then the value as a datum.
fn fact(doc: &mut Doc, text: &str, series: &str, v: usize) {
    doc.text(text);
    doc.open(
        "tspan",
        &[
            ("class", &"ink"),
            ("data-series", &series),
            ("data-index", &0),
            ("data-source", &exact(v as f64)),
        ],
    );
    doc.text(&v.to_string());
    doc.close();
}

fn summary(doc: &mut Doc, r: &ChargeRun) {
    doc.open("text", &[("x", &px(LEFT)), ("y", &"58")]);
    fact(doc, "steps: forward ", "forward_steps", r.forward.len());
    fact(doc, ", backward ", "backward_steps", r.backward.len());
    fact(
        doc,
        "; peak live ",
        "peak_live",
        r.peak(|c| c == Charge::Live),
    );
    fact(doc, ", peak parked ", "peak_parked", r.peak(Charge::parked));
    fact(
        doc,
        "; at 0 after the backward run ",
        "end_zero",
        r.end_zero(),
    );
    doc.text(&format!(" of {} registers", r.homes.len()));
    doc.close();
    doc.nl();
}

fn legend(doc: &mut Doc) {
    doc.open("g", &[("class", &"legend")]);
    let mut at = LEFT;
    for c in Charge::ALL {
        let class = format!("k{}", c.index());
        doc.leaf(
            "rect",
            &[
                ("class", &class),
                ("x", &px(at)),
                ("y", &"76"),
                ("width", &"12"),
                ("height", &"12"),
                ("rx", &"2"),
            ],
        );
        let label = c.label();
        doc.text_el("text", &[("x", &px(at + 18.0)), ("y", &"86")], label);
        at += 18.0 + 7.0 * label.chars().count() as f64 + 20.0;
    }
    doc.close();
    doc.nl();
}

/// The ticks of a half: step counts on a 1-2-5 step, at their position.
fn ticks(h: &Half, x: &Linear) -> Vec<Tick> {
    let len = h.steps.len();
    let step = nice_step(len as f64, 4).max(1.0) as usize;
    (0..=len)
        .step_by(step)
        .map(|s| (h.x0 + x.at(s as f64) - x.r0, s.to_string()))
        .collect()
}

fn cells(doc: &mut Doc, h: &Half, rows: &[usize], bin: usize, x: &Linear, rh: f64) {
    let len = h.steps.len();
    doc.open("g", &[("data-direction", &h.name)]);
    for (k, r) in rows.iter().enumerate() {
        let series = format!("{} r{r}", h.name);
        let y = px(TOP + k as f64 * rh);
        let ht = px(rh - 1.0);
        for (col, from) in (0..len).step_by(bin).enumerate() {
            let to = (from + bin).min(len);
            let c = counts(h.steps, *r, from, to);
            let state = drawn(&c);
            let class = ["k0", "k1", "k2", "k3"][state.index()];
            let (a, b) = (
                h.x0 + x.at(from as f64) - x.r0,
                h.x0 + x.at(to as f64) - x.r0,
            );
            let steps = format_args!("{} {} {} {}", c[0], c[1], c[2], c[3]);
            let source = c[state.index()] as f64;
            let attrs: [(&str, &dyn Display); 11] = [
                ("class", &class),
                ("x", &px(a)),
                ("y", &y),
                ("width", &px(b - a)),
                ("height", &ht),
                ("data-series", &series),
                ("data-index", &col),
                ("data-source", &source),
                ("data-state", &state.name()),
                ("data-from", &from),
                ("data-steps", &steps),
            ];
            doc.leaf("rect", &attrs);
        }
        doc.nl();
    }
    doc.close();
    doc.nl();
}

/// The map of `r` at `columns` columns a direction as a standalone SVG;
/// refused for a run the view cannot draw.
pub fn svg(r: &ChargeRun, columns: usize) -> Result<String, String> {
    check(r)?;
    let rows = r.charged();
    let f = frame(rows.len());
    let rh = row_h(rows.len());
    let bin = r.bin(columns);
    let mut doc = Doc::new();
    let title = format!("Register charge-state map: {}", r.key);
    chart::begin(
        &mut doc,
        &f,
        "charge",
        &[
            ("data-program", &r.key),
            ("data-path", &r.path),
            ("data-bin", &bin),
            ("data-registers", &r.homes.len()),
        ],
        &title,
        "The charge state of each register at each PISA-T emulator step of a real compiled Recant program (recant-syntax, recant-mir, recant-backend, recant-emu), forward from its run line and back from the forward end.",
    );
    chart::heading(
        &mut doc,
        &f,
        &title,
        &format!(
            "{}: compiled by recant-backend, run on recant-emu; {bin} step(s) per column",
            r.path
        ),
    );
    summary(&mut doc, r);
    legend(&mut doc);
    let half_w = (f.x1() - f.x0() - GAP) / 2.0;
    let longest = r.forward.len().max(r.backward.len());
    let x = Linear {
        d0: 0.0,
        d1: longest.div_ceil(bin).max(1) as f64 * bin as f64,
        r0: 0.0,
        r1: half_w,
    };
    let halves = [
        Half {
            name: "forward",
            steps: &r.forward,
            x0: f.x0(),
        },
        Half {
            name: "backward",
            steps: &r.backward,
            x0: f.x0() + half_w + GAP,
        },
    ];
    for h in &halves {
        let label = format!("{} run ({} steps)", h.name, h.steps.len());
        doc.text_el(
            "text",
            &[("class", &"ink"), ("x", &px(h.x0)), ("y", &px(TOP - 10.0))],
            &label,
        );
    }
    for (k, reg) in rows.iter().enumerate() {
        let label = match &r.homes[*reg] {
            Some(v) => format!("r{reg} {v}"),
            None => format!("r{reg}"),
        };
        let y = px(TOP + k as f64 * rh + rh - 2.0);
        doc.text_el(
            "text",
            &[("x", &px(f.x0() - 8.0)), ("y", &y), ("text-anchor", &"end")],
            &label,
        );
    }
    doc.nl();
    for h in &halves {
        cells(&mut doc, h, &rows, bin, &x, rh);
    }
    let all: Vec<Tick> = halves.iter().flat_map(|h| ticks(h, &x)).collect();
    chart::x_axis(
        &mut doc,
        &f,
        &all,
        "emulator step (forward run | backward run)",
    );
    Ok(doc.finish())
}
