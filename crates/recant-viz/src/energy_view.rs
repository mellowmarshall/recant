//! View 3: each report kernel's energy per run on the engine (the
//! characterized 2LAL ledger, `recant_engine::ledger::Ledger::total`,
//! Clocked and Gated, low..high end) against its Baseline A rows
//! (`recant_engine::baseline::rows_for`), at one stage-2 pick and its
//! middle η point, the point of MODEL.md's headline tables.
//!
//! Every figure carries the set's label (`Prices::label`, with the [I]
//! inputs of the set); the banner above the plot says the set's own word:
//! **CALIBRATED** at a pick whose gate is closed (#23, stage2-10MHz),
//! **UNCALIBRATED** at one whose gate is open (stage2-1MHz). Kernels without a Baseline A row are named, not
//! compared.

use std::fmt::Display;

use recant_energy::{CALIBRATED, UNCALIBRATED};
use recant_engine::baseline;
use recant_engine::cases::Case;
use recant_engine::ledger::{Ledger, Mode, Shape};
use recant_engine::prices::Prices;

use crate::chart::{self, Frame, Mark};
use crate::markup::{Doc, px};
use crate::scale::Log10;

/// One kernel against one Baseline A row (joules; low, high end).
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    /// The kernel's name (`Case::name`).
    pub kernel: &'static str,
    /// The Baseline A workload.
    pub workload: &'static str,
    /// Baseline A's energy per run.
    pub baseline_j: f64,
    /// The engine, [`Mode::Clocked`].
    pub clocked: (f64, f64),
    /// The engine, [`Mode::Gated`].
    pub gated: (f64, f64),
}

/// The comparison at one stage-2 pick.
#[derive(Clone, Debug, PartialEq)]
pub struct Comparison {
    /// The set's name, e.g. `stage2-10MHz`.
    pub set: String,
    /// The set's label (`Prices::label`).
    pub label: String,
    /// Whether the set is calibrated.
    pub calibrated: bool,
    /// The set's [I] inputs (`Prices::assumed`), CALIBRATED or not.
    pub assumed: Vec<String>,
    /// The η point.
    pub eta: f64,
    /// The compared rows.
    pub rows: Vec<Row>,
    /// The kernels with no Baseline A row.
    pub unrowed: Vec<&'static str>,
}

impl Comparison {
    /// Refuse a comparison the log-scale view cannot draw: an energy that
    /// is not a finite, positive number of joules.
    pub fn check(&self) -> Result<(), String> {
        for r in &self.rows {
            let all = [r.baseline_j, r.clocked.0, r.clocked.1, r.gated.0, r.gated.1];
            if let Some(v) = all.iter().find(|v| !(v.is_finite() && **v > 0.0)) {
                return Err(format!(
                    "{} against {}: energy {v} J is not finite and positive",
                    r.kernel, r.workload
                ));
            }
        }
        Ok(())
    }

    /// `CALIBRATED` or `UNCALIBRATED` (`recant_energy`'s words).
    pub fn word(&self) -> &'static str {
        match self.calibrated {
            true => CALIBRATED,
            false => UNCALIBRATED,
        }
    }
}

/// The middle η point of `p`'s set (MODEL.md's headline η).
pub fn mid_eta(p: &Prices) -> Result<f64, String> {
    let e = p.etas();
    e.get(e.len() / 2)
        .copied()
        .ok_or("a set without η points".into())
}

/// The comparison of `cases` at `p`.
pub fn comparison(cases: &[Case], p: &Prices) -> Result<Comparison, String> {
    let eta = mid_eta(p)?;
    let mut rows = Vec::new();
    let mut unrowed = Vec::new();
    for c in cases {
        let e = &c.run.engine;
        let (k, sh) = (e.counters(), Shape::of(e.array().config()));
        let [clocked, gated] = Mode::ALL.map(|md| Ledger::of(k, &sh, p, eta, md).total());
        let base = baseline::rows_for(c.name)?;
        if base.is_empty() {
            unrowed.push(c.name);
        }
        for b in base {
            rows.push(Row {
                kernel: c.name,
                workload: b.workload,
                baseline_j: b.energy,
                clocked,
                gated,
            });
        }
    }
    let c = Comparison {
        set: p.name.clone(),
        label: p.label(),
        calibrated: p.params.calibration.calibrated,
        assumed: p.assumed(),
        eta,
        rows,
        unrowed,
    };
    c.check()?;
    Ok(c)
}

const ROW_H: f64 = 56.0;
const TOP: f64 = 150.0;

/// The left edge of the heading, banner and notes.
const EDGE: f64 = 24.0;

fn banner(doc: &mut Doc, c: &Comparison, f: &Frame) {
    let word = c.word();
    doc.open("g", &[("class", &"banner"), ("data-calibration", &word)]);
    doc.leaf(
        "rect",
        &[
            ("class", &"flag"),
            ("x", &px(EDGE)),
            ("y", &"34"),
            ("width", &px(f.w - 2.0 * EDGE)),
            ("height", &"34"),
            ("rx", &"4"),
        ],
    );
    let flag = match c.calibrated {
        true => word.to_string(),
        false => format!("⚠ {word}"),
    };
    doc.text_el(
        "text",
        &[("class", &"flag"), ("x", &px(EDGE + 12.0)), ("y", &"57")],
        &flag,
    );
    doc.text_el(
        "text",
        &[("class", &"ink"), ("x", &px(EDGE + 190.0)), ("y", &"56")],
        &format!("set label: {}", c.label),
    );
    doc.close();
    doc.nl();
}

fn range(doc: &mut Doc, slot: usize, series: &str, i: usize, ends: (f64, f64), x: &Log10, y: f64) {
    let (a, b) = (x.at(ends.0 * 1e9), x.at(ends.1 * 1e9));
    let class = format!("l{slot} range");
    doc.leaf(
        "line",
        &[
            ("class", &class),
            ("x1", &px(a)),
            ("y1", &px(y)),
            ("x2", &px(b)),
            ("y2", &px(y)),
        ],
    );
    let m = format!("m{slot}");
    for (end, v, cx) in [("low", ends.0, a), ("high", ends.1, b)] {
        let name = format!("{series}_{end}");
        let tip = format!("{series} {end} end: {:.3} nJ", v * 1e9);
        chart::datum(
            doc,
            "circle",
            &[("class", &m), ("cx", &px(cx)), ("cy", &px(y)), ("r", &"4")],
            &name,
            i,
            v,
            &tip,
        );
    }
}

/// The view as a standalone SVG; refused for an energy
/// [`Comparison::check`] refuses.
pub fn svg(c: &Comparison) -> Result<String, String> {
    c.check()?;
    let n = c.rows.len().max(1);
    let f = Frame {
        w: 880.0,
        h: TOP + ROW_H * n as f64 + 76.0,
        left: 200.0,
        right: 32.0,
        top: TOP,
        bottom: 76.0,
    };
    let mut doc = Doc::new();
    chart::begin(
        &mut doc,
        &f,
        "energy",
        &[("data-set", &c.set), ("data-calibration", &c.word())],
        &format!(
            "Energy per run against Baseline A at {} — {}",
            c.set,
            c.word()
        ),
        &format!(
            "{}; [I]: {}: the engine's characterized 2LAL ledger, Clocked and Gated (low..high end), against Baseline A's measured energy per run, at η = {}.",
            c.label,
            c.assumed.join(", "),
            c.eta
        ),
    );
    doc.text_el(
        "text",
        &[("class", &"title"), ("x", &px(EDGE)), ("y", &"22")],
        &format!(
            "Energy per run against Baseline A at {} ({})",
            c.set,
            c.word()
        ),
    );
    banner(&mut doc, c, &f);
    doc.text_el(
        "text",
        &[("x", &px(EDGE)), ("y", &"90")],
        &format!(
            "η = {} (the set's middle point); engine ranges are the low (median wire) .. high (p90 wire) end; log scale",
            c.eta
        ),
    );
    chart::legend(
        &mut doc,
        f.x0(),
        116.0,
        &[
            (0, "Baseline A (measured)", Mark::Diamond),
            (1, "engine, Clocked", Mark::Dot),
            (2, "engine, Gated", Mark::Dot),
        ],
    );
    let all = c
        .rows
        .iter()
        .flat_map(|r| [r.baseline_j, r.clocked.0, r.clocked.1, r.gated.0, r.gated.1]);
    let lo = all.clone().fold(f64::INFINITY, f64::min);
    let hi = all.fold(0.0, f64::max);
    let (lo, hi) = match c.rows.is_empty() {
        true => (1.0, 10.0),
        false => (lo * 1e9, hi * 1e9),
    };
    let x = Log10::around(lo, hi, f.x0(), f.x1());
    let ticks = x.ticks();
    for (tx, _) in &ticks {
        doc.leaf(
            "line",
            &[
                ("class", &"grid"),
                ("x1", &px(*tx)),
                ("y1", &px(f.y1())),
                ("x2", &px(*tx)),
                ("y2", &px(f.y0())),
            ],
        );
    }
    chart::x_axis(&mut doc, &f, &ticks, "energy per run (nJ, log scale)");
    for (i, r) in c.rows.iter().enumerate() {
        let mid = f.y1() + ROW_H * (i as f64 + 0.5);
        doc.open(
            "g",
            &[("data-kernel", &r.kernel), ("data-workload", &r.workload)],
        );
        doc.text_el(
            "text",
            &[
                ("class", &"ink"),
                ("x", &px(f.x0() - 12.0)),
                ("y", &px(mid - 2.0)),
                ("text-anchor", &"end"),
            ],
            r.kernel,
        );
        doc.text_el(
            "text",
            &[
                ("x", &px(f.x0() - 12.0)),
                ("y", &px(mid + 13.0)),
                ("text-anchor", &"end"),
            ],
            &format!("vs Baseline A {}", r.workload),
        );
        let tip = format!("Baseline A {}: {:.3} nJ", r.workload, r.baseline_j * 1e9);
        let g = chart::diamond(x.at(r.baseline_j * 1e9), mid - 14.0);
        let mut geom: Vec<(&str, &dyn Display)> = vec![("class", &"m0")];
        geom.extend(g.iter().map(|(k, v)| (*k, v as &dyn Display)));
        chart::datum(&mut doc, "rect", &geom, "baseline_a", i, r.baseline_j, &tip);
        range(&mut doc, 1, "clocked", i, r.clocked, &x, mid);
        range(&mut doc, 2, "gated", i, r.gated, &x, mid + 14.0);
        doc.close();
        doc.nl();
    }
    if !c.unrowed.is_empty() {
        doc.text_el(
            "text",
            &[("x", &px(EDGE)), ("y", &px(f.h - 14.0))],
            &format!("No Baseline A row, not compared: {}", c.unrowed.join(", ")),
        );
    }
    Ok(doc.finish())
}
