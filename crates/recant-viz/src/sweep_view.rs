//! View 4: the operating-point sweep. Each report kernel's energy per run
//! on the engine (the characterized 2LAL ledger, Clocked and Gated,
//! low..high end, at each set's middle η: the figures of View 3) at every
//! stage-2 pick (`recant_engine::prices::Prices::all`) on a log clock
//! axis, against its Baseline A run (`recant_engine::baseline::rows_for`)
//! at Baseline A's own measured clock. One figure per Baseline A row.
//!
//! The engine figures come from the stage-2 sets. While any set is
//! uncalibrated (#23's gate open) the figure says **UNCALIBRATED** in a
//! banner and carries every set's label (`Prices::label`). Every marker
//! carries its exact energy in `data-source` and its clock in `data-hz`.

use std::fmt::Display;

use recant_energy::{CALIBRATED, UNCALIBRATED};
use recant_engine::baseline;
use recant_engine::prices::Prices;

use crate::chart::{self, Frame, Mark};
use crate::energy_view::Comparison;
use crate::markup::{Doc, exact, px};
use crate::scale::Log10;

/// One operating point: a stage-2 pick.
#[derive(Clone, Debug, PartialEq)]
pub struct Point {
    /// The set's name, e.g. `stage2-10MHz`.
    pub set: String,
    /// The set's label (`Prices::label`).
    pub label: String,
    /// Whether the set is calibrated.
    pub calibrated: bool,
    /// The pick's clock, Hz (`Prices::hz`).
    pub hz: f64,
    /// The η point (the set's middle point).
    pub eta: f64,
}

/// One kernel against one Baseline A row at every point (joules; low,
/// high end), in point order.
#[derive(Clone, Debug, PartialEq)]
pub struct Track {
    /// The kernel's name (`Case::name`).
    pub kernel: &'static str,
    /// The Baseline A workload.
    pub workload: &'static str,
    /// Baseline A's energy per run.
    pub baseline_j: f64,
    /// Baseline A's clock, Hz.
    pub baseline_hz: f64,
    /// The engine, Clocked, per point.
    pub clocked: Vec<(f64, f64)>,
    /// The engine, Gated, per point.
    pub gated: Vec<(f64, f64)>,
}

/// The sweep: the points, and one track per compared row.
#[derive(Clone, Debug, PartialEq)]
pub struct Sweep {
    /// The operating points, in `Prices::all` order.
    pub points: Vec<Point>,
    /// The compared rows, in case order.
    pub tracks: Vec<Track>,
    /// The kernels with no Baseline A row.
    pub unrowed: Vec<&'static str>,
}

fn positive(v: f64) -> bool {
    v.is_finite() && v > 0.0
}

impl Sweep {
    /// Refuse a sweep the log-log view cannot draw: no points, a clock or
    /// energy that is not a finite, positive number, or a track without
    /// one figure per point.
    pub fn check(&self) -> Result<(), String> {
        if self.points.is_empty() {
            return Err("a sweep without operating points".into());
        }
        if let Some(p) = self.points.iter().find(|p| !positive(p.hz / 1e6)) {
            return Err(format!(
                "{}: clock {} Hz is not finite and positive",
                p.set, p.hz
            ));
        }
        let n = self.points.len();
        for t in &self.tracks {
            let at = format!("{} against {}", t.kernel, t.workload);
            if t.clocked.len() != n || t.gated.len() != n {
                return Err(format!("{at}: not one figure per operating point"));
            }
            if !positive(t.baseline_hz / 1e6) {
                return Err(format!(
                    "{at}: baseline clock {} Hz is not finite and positive",
                    t.baseline_hz
                ));
            }
            let ends = t.clocked.iter().chain(&t.gated).flat_map(|e| [e.0, e.1]);
            if let Some(v) = [t.baseline_j]
                .into_iter()
                .chain(ends)
                .find(|v| !positive(*v * 1e9))
            {
                return Err(format!("{at}: {v} J is not finite and positive in nJ"));
            }
            if let Some(&(lo, hi)) = t.clocked.iter().chain(&t.gated).find(|&&(lo, hi)| lo > hi) {
                return Err(format!("{at}: reversed energy range {lo}..{hi} J"));
            }
        }
        Ok(())
    }

    /// `CALIBRATED` when every set is, else `UNCALIBRATED`.
    pub fn word(&self) -> &'static str {
        match !self.points.is_empty() && self.points.iter().all(|p| p.calibrated) {
            true => CALIBRATED,
            false => UNCALIBRATED,
        }
    }
}

/// The sweep of View 3's comparisons `energy`, each at its set's prices
/// in `prices` (the same sets, in the same order).
pub fn sweep(energy: &[Comparison], prices: &[Prices]) -> Result<Sweep, String> {
    if energy.len() != prices.len() {
        return Err("not one comparison per set of prices".into());
    }
    let first = energy.first().ok_or("a sweep without operating points")?;
    let mut points = Vec::with_capacity(energy.len());
    for (c, p) in energy.iter().zip(prices) {
        if c.set != p.name || c.rows.len() != first.rows.len() {
            return Err(format!(
                "comparison {} does not pair with set {}",
                c.set, p.name
            ));
        }
        points.push(Point {
            set: c.set.clone(),
            label: c.label.clone(),
            calibrated: c.calibrated,
            hz: p.hz,
            eta: c.eta,
        });
    }
    let mut tracks = Vec::with_capacity(first.rows.len());
    for (i, r) in first.rows.iter().enumerate() {
        let b = baseline::rows_for(r.kernel)?
            .into_iter()
            .find(|b| b.workload == r.workload && b.energy.to_bits() == r.baseline_j.to_bits())
            .ok_or(format!("{}: no Baseline A row {}", r.kernel, r.workload))?;
        let mut t = Track {
            kernel: r.kernel,
            workload: r.workload,
            baseline_j: b.energy,
            baseline_hz: b.hz,
            clocked: Vec::with_capacity(energy.len()),
            gated: Vec::with_capacity(energy.len()),
        };
        for c in energy {
            let o = &c.rows[i];
            if (o.kernel, o.workload) != (r.kernel, r.workload)
                || o.baseline_j.to_bits() != r.baseline_j.to_bits()
            {
                return Err(format!("{}: the sets' rows differ at {i}", c.set));
            }
            t.clocked.push(o.clocked);
            t.gated.push(o.gated);
        }
        tracks.push(t);
    }
    let s = Sweep {
        points,
        tracks,
        unrowed: first.unrowed.clone(),
    };
    s.check()?;
    Ok(s)
}

const F: Frame = Frame {
    w: 880.0,
    h: 480.0,
    left: 80.0,
    right: 32.0,
    top: 164.0,
    bottom: 76.0,
};

/// The inset of the first and last decade from the plot box's sides, so
/// a point on a decade is not drawn over the axis labels.
const INSET: f64 = 28.0;

/// The left edge of the heading, banner and notes.
const EDGE: f64 = 24.0;

fn banner(doc: &mut Doc, s: &Sweep) {
    let word = s.word();
    doc.open("g", &[("class", &"banner"), ("data-calibration", &word)]);
    doc.leaf(
        "rect",
        &[
            ("class", &"flag"),
            ("x", &px(EDGE)),
            ("y", &"34"),
            ("width", &px(F.w - 2.0 * EDGE)),
            ("height", &"34"),
            ("rx", &"4"),
        ],
    );
    let flag = match word == CALIBRATED {
        true => word.to_string(),
        false => format!("⚠ {word}"),
    };
    let x = px(EDGE + 12.0);
    doc.text_el(
        "text",
        &[("class", &"flag"), ("x", &x), ("y", &"57")],
        &flag,
    );
    doc.text_el(
        "text",
        &[("class", &"ink"), ("x", &px(EDGE + 190.0)), ("y", &"56")],
        "engine figures from the stage-2 sets below",
    );
    for (k, p) in s.points.iter().enumerate() {
        let y = px(88.0 + 16.0 * k as f64);
        let line = format!(
            "{} ({} MHz, η = {}): set label: {}",
            p.set,
            p.hz / 1e6,
            p.eta,
            p.label
        );
        doc.text_el("text", &[("x", &x), ("y", &y)], &line);
    }
    doc.close();
    doc.nl();
}

/// One marker: a circle at `(cx, cy)` tagged with its energy and clock.
fn marker(doc: &mut Doc, class: &str, at: (f64, f64), series: &str, i: usize, v: f64, hz: f64) {
    let src_hz = exact(hz);
    let tip = format!("{series} at {} MHz: {:.3} nJ", hz / 1e6, v * 1e9);
    chart::datum(
        doc,
        "circle",
        &[
            ("class", &class),
            ("cx", &px(at.0)),
            ("cy", &px(at.1)),
            ("r", &"4"),
            ("data-hz", &src_hz),
        ],
        series,
        i,
        v,
        &tip,
    );
}

/// One mode's figures: a low..high bar at each point, its ends tagged,
/// and a line through the low and through the high ends in clock order.
fn mode(
    doc: &mut Doc,
    slot: usize,
    name: &str,
    ends: &[(f64, f64)],
    at: &dyn Fn(f64, f64) -> (f64, f64),
    hz: &[f64],
    dx: f64,
) {
    let mut order: Vec<usize> = (0..ends.len()).collect();
    order.sort_by(|a, b| hz[*a].total_cmp(&hz[*b]));
    doc.open("g", &[("data-mode", &name)]);
    let picks: [fn((f64, f64)) -> f64; 2] = [|e| e.0, |e| e.1];
    for pick in picks {
        let pts: Vec<(f64, f64)> = order
            .iter()
            .map(|&j| {
                let (x, y) = at(hz[j], pick(ends[j]));
                (x + dx, y)
            })
            .collect();
        chart::polyline(doc, slot, &pts);
    }
    let (bar, m) = (format!("l{slot} range"), format!("m{slot}"));
    for (j, e) in ends.iter().enumerate() {
        let (x, lo) = at(hz[j], e.0);
        let (_, hi) = at(hz[j], e.1);
        let x = x + dx;
        doc.leaf(
            "line",
            &[
                ("class", &bar),
                ("x1", &px(x)),
                ("y1", &px(lo)),
                ("x2", &px(x)),
                ("y2", &px(hi)),
            ],
        );
        marker(doc, &m, (x, lo), &format!("{name}_low"), j, e.0, hz[j]);
        marker(doc, &m, (x, hi), &format!("{name}_high"), j, e.1, hz[j]);
    }
    doc.close();
    doc.nl();
}

/// The figure of track `i` as a standalone SVG; refused for a sweep
/// [`Sweep::check`] refuses or a track it does not have.
pub fn svg(s: &Sweep, i: usize) -> Result<String, String> {
    s.check()?;
    let t = s
        .tracks
        .get(i)
        .ok_or(format!("the sweep has no track {i}"))?;
    let word = s.word();
    let mut doc = Doc::new();
    let title = format!(
        "Operating-point sweep: {} against Baseline A {} ({word})",
        t.kernel, t.workload
    );
    chart::begin(
        &mut doc,
        &F,
        "sweep",
        &[
            ("data-kernel", &t.kernel),
            ("data-workload", &t.workload),
            ("data-calibration", &word),
        ],
        &title,
        "The engine's characterized 2LAL ledger per run, Clocked and Gated (low..high end), at every stage-2 pick against Baseline A's measured energy per run at its own clock; log-log.",
    );
    doc.text_el(
        "text",
        &[("class", &"title"), ("x", &px(EDGE)), ("y", &"22")],
        &title,
    );
    banner(&mut doc, s);
    let hz: Vec<f64> = s.points.iter().map(|p| p.hz).collect();
    let ends = t.clocked.iter().chain(&t.gated).flat_map(|e| [e.0, e.1]);
    let joules: Vec<f64> = ends.chain([t.baseline_j]).collect();
    let clocks = hz.iter().copied().chain([t.baseline_hz]);
    let span = |v: &mut dyn Iterator<Item = f64>| {
        v.fold((f64::INFINITY, 0.0f64), |(lo, hi), x| {
            (lo.min(x), hi.max(x))
        })
    };
    let (flo, fhi) = span(&mut clocks.map(|h| h / 1e6));
    let (elo, ehi) = span(&mut joules.iter().map(|j| j * 1e9));
    let x = Log10::around(flo, fhi, F.x0() + INSET, F.x1() - INSET);
    let y = Log10::around(elo, ehi, F.y0(), F.y1());
    let xt = x.ticks();
    for (tx, _) in &xt {
        doc.leaf(
            "line",
            &[
                ("class", &"grid"),
                ("x1", &px(*tx)),
                ("y1", &px(F.y1())),
                ("x2", &px(*tx)),
                ("y2", &px(F.y0())),
            ],
        );
    }
    chart::y_axis(&mut doc, &F, &y.ticks(), "energy per run (nJ, log scale)");
    chart::x_axis(&mut doc, &F, &xt, "clock (MHz, log scale)");
    chart::legend(
        &mut doc,
        F.x0(),
        F.y1() - 18.0,
        &[
            (0, "Baseline A (measured, its own clock)", Mark::Diamond),
            (1, "engine, Clocked", Mark::Dot),
            (2, "engine, Gated", Mark::Dot),
        ],
    );
    let at = |h: f64, j: f64| (x.at(h / 1e6), y.at(j * 1e9));
    let (bx, by) = at(t.baseline_hz, t.baseline_j);
    doc.leaf(
        "line",
        &[
            ("class", &"l0 dash"),
            ("x1", &px(F.x0())),
            ("y1", &px(by)),
            ("x2", &px(F.x1())),
            ("y2", &px(by)),
            ("aria-hidden", &"true"),
        ],
    );
    let g = chart::diamond(bx, by);
    let bhz = exact(t.baseline_hz);
    let mut geom: Vec<(&str, &dyn Display)> = vec![("class", &"m0"), ("data-hz", &bhz)];
    geom.extend(g.iter().map(|(k, v)| (*k, v as &dyn Display)));
    let tip = format!(
        "Baseline A {} at {} MHz: {:.3} nJ",
        t.workload,
        t.baseline_hz / 1e6,
        t.baseline_j * 1e9
    );
    chart::datum(&mut doc, "rect", &geom, "baseline_a", 0, t.baseline_j, &tip);
    doc.nl();
    mode(&mut doc, 1, "clocked", &t.clocked, &at, &hz, -6.0);
    mode(&mut doc, 2, "gated", &t.gated, &at, &hz, 6.0);
    if !s.unrowed.is_empty() {
        doc.text_el(
            "text",
            &[("x", &px(EDGE)), ("y", &px(F.h - 10.0))],
            &format!("No Baseline A row, not compared: {}", s.unrowed.join(", ")),
        );
    }
    Ok(doc.finish())
}
