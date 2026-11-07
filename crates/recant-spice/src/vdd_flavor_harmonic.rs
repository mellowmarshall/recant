//! The #16 datapath picks re-checked with the harmonic clocks (issue
//! #274): the rule of [`crate::vdd_flavor_pick`] (every datapath cell
//! within [`MARGIN`] of the bench tolerances over the measurement window at
//! every corner and temperature, and within the plain tolerances one swept
//! supply step lower) applied with each bank of [`harmonic_banks`] in place
//! of the trapezoid. [`crate::vdd_flavor_candidates`] runs it through the
//! trapezoid grid's candidates in rank order with each bank, as it does
//! with the trapezoid, so a pick that fails with a bank is replaced by the
//! next point that passes with it. [`report`] writes, per pick and
//! bank, the margin used per corner, temperature and cell, the droop step,
//! the energy the bank adds per operation at TT 25 °C, and the point the
//! rule picks with the bank.

use std::fmt::Write;

use crate::clocks::Shape;
use crate::lal2_report::{aj, header};
use crate::s2lal::Cell;
use crate::vdd_flavor::Cond;
use crate::vdd_flavor_candidates::{HARMONIC_ORDER, harmonic_banks};
use crate::vdd_flavor_pick::{self as pick, DATAPATH_CELLS, MARGIN, PICK_RAMPS, Pick};
use crate::vdd_flavor_report::{both_at, mhz, pct, step_mv};
use crate::vdd_flavor_results::Results;

/// The pick of the rule at `ramp` with clock `shape` (`None`: no point
/// passes, or its runs are not complete).
pub fn pick_with(r: &Results, shape: &Shape, ramp: f64) -> Option<Pick> {
    pick::best(r, shape, &DATAPATH_CELLS, ramp)
}

/// Whether the point `p` passes the rule at `ramp` with clock `shape`.
pub fn passes(r: &Results, shape: &Shape, p: &Pick, ramp: f64) -> bool {
    pick::eligible(
        r,
        shape,
        &DATAPATH_CELLS,
        &Cond::all(),
        p.flavor,
        p.vdd,
        ramp,
    )
}

/// The rule's verdict on `p` with clock `shape`: `yes`, `no` (a finished
/// run uses more than its limit, or could not finish), or `incomplete`
/// (runs missing, none beyond its limit yet).
pub fn verdict(r: &Results, shape: &Shape, p: &Pick, ramp: f64) -> &'static str {
    if passes(r, shape, p, ramp) {
        return "yes";
    }
    let steps = [Some((p.vdd, MARGIN)), pick::below(p.vdd).map(|v| (v, 1.0))];
    let mut missing = false;
    for (v, limit) in steps.into_iter().flatten() {
        let t = pick::clocks(v, ramp, shape);
        for &cell in &DATAPATH_CELLS {
            for c in Cond::all() {
                match r.run_with(cell, p.flavor, c, &t) {
                    Some(x) if pick::used(Some(x)) > limit => return "no",
                    Some(_) => {}
                    None => missing = true,
                }
            }
        }
    }
    if missing { "incomplete" } else { "no" }
}

/// The shapes of the check: the trapezoid, then each bank.
fn shapes() -> Vec<Shape> {
    let mut v = vec![Shape::Trapezoid];
    v.extend(harmonic_banks().map(Shape::Harmonic));
    v
}

fn energy(r: &Results, shape: &Shape, cell: Cell, p: &Pick, ramp: f64) -> Option<f64> {
    pick::typical_energy(r, shape, cell, p.flavor, p.vdd, ramp)
}

fn point(p: &Pick) -> String {
    format!("{} {:.2} V", p.flavor.lib(), p.vdd)
}

/// The harmonic-clock margins section (see the module notes).
pub fn report(out: &mut String, r: &Results) {
    let banks: Vec<Shape> = shapes().into_iter().skip(1).collect();
    let labels: Vec<String> = banks.iter().map(Shape::label).collect();
    let _ = writeln!(
        out,
        "## Harmonic-clock margins at the picks (#274)\n\nThe datapath picks re-checked under the same rule with the harmonic clocks of #269 (order {HARMONIC_ORDER}: {}) in place of the trapezoid: every datapath cell within {:.0}% of the bench tolerances over the measurement window at all {} corner × temperature pairs, and within the plain tolerances {} mV lower. If a pick fails with a bank, the rule goes on through the grid's candidates with that bank. Margins in %, `window / whole run`; `fail` beyond the plain tolerance or not run (the rule stops a point's runs at the first one beyond its limit); `incomplete`: runs missing and none beyond its limit yet.\n",
        labels.join(" and "),
        MARGIN * 100.0,
        Cond::all().len(),
        step_mv()
    );
    let mut cols: Vec<String> = ["clock", "trapezoid pick", "bank", "passes"]
        .map(String::from)
        .to_vec();
    cols.extend(DATAPATH_CELLS.map(|c| c.name().to_string()));
    cols.extend([format!("−{} mV", step_mv()), "pick with the bank".into()]);
    header(out, &cols);
    let mut picks = Vec::new();
    for ramp in PICK_RAMPS {
        let Some(p) = pick::datapath(r, ramp) else {
            continue;
        };
        picks.push((ramp, p));
        for shape in &banks {
            let t = pick::clocks(p.vdd, ramp, shape);
            let cells: Vec<String> = DATAPATH_CELLS
                .iter()
                .map(|&c| both_at(r, &[c], &Cond::all(), p.flavor, &t))
                .collect();
            let droop = pick::below(p.vdd).map_or("—".into(), |v| {
                let u = DATAPATH_CELLS
                    .iter()
                    .map(|&c| pick::worst_used(r, shape, c, &Cond::all(), p.flavor, v, ramp))
                    .fold(0.0, f64::max);
                pct(u)
            });
            let v = verdict(r, shape, &p, ramp);
            let with = match pick_with(r, shape, ramp) {
                Some(q) => format!("{} ({} aJ)", point(&q), aj(q.energy)),
                None if v == "incomplete" => "—".into(),
                None => "none".into(),
            };
            let _ = writeln!(
                out,
                "| {} | {} | {} | {} | {} | {droop} | {with} |",
                mhz(ramp),
                point(&p),
                shape.label(),
                v,
                cells.join(" | ")
            );
        }
    }
    out.push('\n');
    energy_table(out, r, &picks);
    for (ramp, p) in &picks {
        pairs_table(out, r, &banks, *ramp, p);
    }
}

/// Energy per operation at TT 25 °C per clock shape, and what each bank
/// adds over the trapezoid.
fn energy_table(out: &mut String, r: &Results, picks: &[(f64, Pick)]) {
    let _ = writeln!(
        out,
        "### Energy the bank adds at the picks\n\nEnergy per operation at TT 25 °C (aJ), and in parentheses what the bank adds over the trapezoid (the clock sources and the helper clamps together: the waveform loss of #269 at these points).\n"
    );
    let mut cols: Vec<String> = ["clock", "pick", "cell"].map(String::from).to_vec();
    cols.extend(shapes().iter().map(Shape::label));
    header(out, &cols);
    for (ramp, p) in picks {
        for &cell in &DATAPATH_CELLS {
            let trap = energy(r, &Shape::Trapezoid, cell, p, *ramp);
            let row: Vec<String> = shapes()
                .iter()
                .map(|s| match (energy(r, s, cell, p, *ramp), trap) {
                    (Some(e), Some(t)) if *s != Shape::Trapezoid => {
                        format!("{} ({:+.2})", aj(e), (e - t) * 1e18)
                    }
                    (Some(e), _) => aj(e),
                    (None, _) => "—".into(),
                })
                .collect();
            let _ = writeln!(
                out,
                "| {} | {} | {} | {} |",
                mhz(*ramp),
                point(p),
                cell.name(),
                row.join(" | ")
            );
        }
    }
    out.push('\n');
}

/// Margin used per corner and temperature at one pick, per bank and cell
/// (window), and the droop step's worst cell (plain tolerance).
fn pairs_table(out: &mut String, r: &Results, banks: &[Shape], ramp: f64, p: &Pick) {
    let _ = writeln!(
        out,
        "### {} pick {} per corner and temperature\n\nMargin used over the window (%), per bank and cell; `−{} mV`: the worst cell one supply step lower (plain tolerance).\n",
        mhz(ramp),
        point(p),
        step_mv()
    );
    let mut cols = vec!["condition".to_string()];
    for s in banks {
        cols.extend(
            DATAPATH_CELLS
                .iter()
                .map(|c| format!("{} {}", s.label(), c.name())),
        );
        cols.push(format!("{} −{} mV", s.label(), step_mv()));
    }
    header(out, &cols);
    for c in Cond::all() {
        let mut row = Vec::new();
        for s in banks {
            for &cell in &DATAPATH_CELLS {
                row.push(pct(pick::worst_used(
                    r,
                    s,
                    cell,
                    &[c],
                    p.flavor,
                    p.vdd,
                    ramp,
                )));
            }
            row.push(pick::below(p.vdd).map_or("—".into(), |v| {
                let u = DATAPATH_CELLS
                    .iter()
                    .map(|&cell| pick::worst_used(r, s, cell, &[c], p.flavor, v, ramp))
                    .fold(0.0, f64::max);
                pct(u)
            }));
        }
        let _ = writeln!(out, "| {} | {} |", c.label(), row.join(" | "));
    }
    out.push('\n');
}
