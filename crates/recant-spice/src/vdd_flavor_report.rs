//! Markdown report of the Vdd × flavor sweep (issue #16,
//! [`crate::vdd_flavor`]), in the style of the #88 and #269 reports: the
//! picks, the functional margins, the energy and the clocked latch pair
//! (the device sections are in [`crate::vdd_flavor_report_devices`]).

use std::fmt::Write;

use crate::asap7::Flavor;
use crate::clocks::{Shape, Timing};
use crate::lal2_report::{aj, header, ns};
use crate::s2lal::Cell;
use crate::s2lal_bench::{SWING_TOL, TRACK_TOL};
use crate::tgate_sweep::{TEMPS, VDDS};
use crate::vdd_flavor::{Cond, FLAVORS, GRID_RAMPS, GRID_TEMPS, LATCH_RAMP};
use crate::vdd_flavor_candidates::CANDIDATES;
use crate::vdd_flavor_pick::{self as pick, DATAPATH_CELLS, MARGIN, PICK_RAMPS, Pick, SPLIT_RAMPS};
use crate::vdd_flavor_report_devices as devices;
use crate::vdd_flavor_results::Results;

/// Whether a datapath point was picked at every clock and a latch-pair
/// point.
pub fn picked(r: &Results) -> bool {
    PICK_RAMPS.iter().all(|&x| pick::datapath(r, x).is_some()) && pick::latch_pair(r).is_some()
}

/// The clock frequency of `ramp`, e.g. `10 MHz`.
pub(crate) fn mhz(ramp: f64) -> String {
    let f = 1e-6 / Timing::new(1.0, ramp).cycle();
    format!("{} MHz", (f * 100.0).round() / 100.0)
}

/// `-40, 25 and 125 °C`.
pub(crate) fn temps(t: &[f64]) -> String {
    let v: Vec<String> = t.iter().map(|x| x.to_string()).collect();
    match v.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} and {last} °C", rest.join(", ")),
        _ => format!("{} °C", v.join("")),
    }
}

/// The swept supply step, mV.
pub(crate) fn step_mv() -> f64 {
    ((VDDS[1] - VDDS[0]) * 1e3).round()
}

/// A flavor × supply table with `cell(f, vdd)` in each entry.
pub(crate) fn grid(out: &mut String, cell: &dyn Fn(Flavor, f64) -> String) {
    let mut cols = vec!["flavor".to_string()];
    cols.extend(VDDS.map(|v| format!("{v:.2} V")));
    header(out, &cols);
    for f in FLAVORS {
        let row: Vec<String> = VDDS.iter().map(|&v| cell(f, v)).collect();
        let _ = writeln!(out, "| {} | {} |", f.lib(), row.join(" | "));
    }
    out.push('\n');
}

/// A margin used as a percentage, `fail` outside a tolerance (or
/// missing).
pub(crate) fn pct(u: f64) -> String {
    if u.is_finite() && u <= 1.0 {
        format!("{:.0}", u * 100.0)
    } else {
        "fail".into()
    }
}

/// The worst margin used of `cells` over `conds` with clocks `t`, window
/// and whole run; `err` if a run could not finish.
pub(crate) fn both_at(
    r: &Results,
    cells: &[Cell],
    conds: &[Cond],
    f: Flavor,
    t: &Timing,
) -> String {
    let runs: Vec<_> = cells
        .iter()
        .flat_map(|&cell| conds.iter().map(move |&c| (cell, c)))
        .map(|(cell, c)| r.run_with(cell, f, c, t))
        .collect();
    if runs.iter().any(|x| pick::errored(*x)) {
        return "err".into();
    }
    let w = runs.iter().map(|x| pick::used(*x)).fold(0.0, f64::max);
    let a = runs
        .iter()
        .map(|x| pick::used_whole(*x))
        .fold(0.0, f64::max);
    format!("{} / {}", pct(w), pct(a))
}

fn both(r: &Results, cells: &[Cell], conds: &[Cond], f: Flavor, vdd: f64, ramp: f64) -> String {
    both_at(r, cells, conds, f, &Timing::new(vdd, ramp))
}

pub(crate) fn worst_energy(
    r: &Results,
    cell: Cell,
    f: Flavor,
    vdd: f64,
    ramp: f64,
) -> Option<(f64, Cond)> {
    Cond::all()
        .into_iter()
        .filter_map(|c| Some((r.run(cell, f, c, vdd, ramp)?.outcome.as_ref()?.per_op(), c)))
        .max_by(|a, b| a.0.total_cmp(&b.0))
}

fn pick_line(
    out: &mut String,
    r: &Results,
    what: &str,
    p: Option<Pick>,
    cells: &[Cell],
    ramp: f64,
) {
    let Some(p) = p else {
        let _ = writeln!(out, "| {what} | {} | none | | | | | |", mhz(ramp));
        return;
    };
    let all = Cond::all();
    let lo = pick::below(p.vdd).unwrap_or(0.0);
    let per: Vec<String> = cells
        .iter()
        .map(|&c| {
            format!(
                "{} {}",
                c.name(),
                both(r, &[c], &all, p.flavor, p.vdd, ramp)
            )
        })
        .collect();
    let worst = worst_energy(r, cells[0], p.flavor, p.vdd, ramp)
        .map_or("?".into(), |(e, c)| format!("{} ({})", aj(e), c.label()));
    let _ = writeln!(
        out,
        "| {what} | {} | **{} {:.2} V** | {} | {worst} | {} | {} at {lo:.2} V | {} |",
        mhz(ramp),
        p.flavor.lib(),
        p.vdd,
        aj(p.energy),
        both(r, cells, &all, p.flavor, p.vdd, ramp),
        both(r, cells, &all, p.flavor, lo, ramp),
        per.join("; ")
    );
}

const CHEAP: &[Cell] = &[Cell::Buffer, Cell::And, Cell::Latch];

/// The picks: point, the cells it passed, ramp, and whether it is the
/// full rule's pick (else provisional: the CSWAP runs are not complete).
fn picks(r: &Results) -> Vec<(Pick, &'static [Cell], f64, bool)> {
    let mut v: Vec<(Pick, &'static [Cell], f64, bool)> = PICK_RAMPS
        .iter()
        .filter_map(|&x| match pick::datapath(r, x) {
            Some(p) => Some((p, &DATAPATH_CELLS[..], x, true)),
            None => pick::provisional(r, x).map(|p| (p, CHEAP, x, false)),
        })
        .collect();
    if let Some(p) = pick::latch_pair(r) {
        v.push((p, &[Cell::Latch], LATCH_RAMP, true));
    }
    v
}

/// The CSWAP runs of `p` at `ramp` (at the point and the droop step, all
/// 15 pairs): finished or errored, expected, and the worst margin used
/// among the finished ones (window, whole run).
pub fn cswap_coverage(r: &Results, p: &Pick, ramp: f64) -> (usize, usize, f64, f64) {
    let vdds: Vec<f64> = [Some(p.vdd), pick::below(p.vdd)]
        .into_iter()
        .flatten()
        .collect();
    let all = Cond::all();
    let runs: Vec<_> = vdds
        .iter()
        .flat_map(|&v| all.iter().map(move |&c| (v, c)))
        .filter_map(|(v, c)| r.run(Cell::Cswap, p.flavor, c, v, ramp))
        .collect();
    let w = runs.iter().map(|x| pick::used(Some(x))).fold(0.0, f64::max);
    let a = runs
        .iter()
        .map(|x| pick::used_whole(Some(x)))
        .fold(0.0, f64::max);
    (runs.len(), vdds.len() * all.len(), w, a)
}

/// The largest whole-run margin used at the picks, and where.
pub fn parked_worst(r: &Results) -> Option<(f64, String)> {
    let mut best: Option<(f64, String)> = None;
    for (p, cells, ramp, _) in picks(r) {
        for &cell in cells {
            for c in Cond::all() {
                let u = pick::used_whole(r.run(cell, p.flavor, c, p.vdd, ramp));
                if best.as_ref().is_none_or(|b| u > b.0) {
                    let at = format!(
                        "{} {} {:.2} V, {}, {}",
                        cell.name(),
                        p.flavor.lib(),
                        p.vdd,
                        mhz(ramp),
                        c.label()
                    );
                    best = Some((u, at));
                }
            }
        }
    }
    best
}

fn summary(out: &mut String, r: &Results) {
    let _ = writeln!(
        out,
        "## Recommendation\n\nRule ([`vdd_flavor_pick`]): the lowest energy per operation at TT 25 °C among the points whose cells pass at every corner (TT, FF, SS) and every temperature ({}) using at most {:.0}% of the bench's tolerances (swing {:.0}% of Vdd at the sample times of every cycle; tracking {:.0}% over the measurement window, the bench's second pass), and that still pass, within the plain tolerances, one supply step ({} mV) lower. Datapath cells: {}; objective: the buffer. Clocked latch pair (the retention proxy, see its section): the latch pair at the slowest clock; objective: its energy per cycle. Entries `window / whole run`: the worst margin used (% of the tolerance) over all 15 pairs, with the tracking check over the measurement window / over the whole run (the warm-up pass and the DC operating point at t = 0 included).\n",
        temps(&TEMPS),
        MARGIN * 100.0,
        SWING_TOL * 100.0,
        TRACK_TOL * 100.0,
        step_mv(),
        DATAPATH_CELLS.map(|c| c.name()).join(", ")
    );
    let cols = [
        "domain",
        "clock",
        "pick",
        "E/op TT 25 °C (aJ)",
        "worst E/op (aJ; where)",
        "margin used, window / whole",
        "droop step: plain tolerance used, window / whole",
        "per cell, window / whole",
    ];
    header(out, &cols.map(String::from));
    let mut notes = Vec::new();
    for ramp in PICK_RAMPS {
        let fast = if ramp == GRID_RAMPS[0] {
            " (fast point)"
        } else {
            ""
        };
        if let Some(p) = pick::datapath(r, ramp) {
            pick_line(
                out,
                r,
                &format!("datapath{fast}"),
                Some(p),
                &DATAPATH_CELLS,
                ramp,
            );
            continue;
        }
        let p = pick::provisional(r, ramp);
        let what = format!("datapath{fast}, **provisional**");
        pick_line(out, r, &what, p, CHEAP, ramp);
        if let Some(p) = p {
            let (n, of, w, a) = cswap_coverage(r, &p, ramp);
            notes.push(format!(
                "- {} {} {:.2} V: CSWAP {n} of {of} runs done (15 pairs at the point and at the droop step); worst margin used among them {} / {} (window / whole run).",
                mhz(ramp),
                p.flavor.lib(),
                p.vdd,
                pct(w),
                pct(a)
            ));
        }
    }
    let l = pick::latch_pair(r);
    pick_line(out, r, "clocked latch pair", l, &[Cell::Latch], LATCH_RAMP);
    if !notes.is_empty() {
        let _ = writeln!(
            out,
            "\n**Provisional:** the rule includes the CSWAP at all 15 pairs and at the droop step; those runs are not complete (about 1.3–2.5 min each), so these picks pass buffer, AND and latch only. The cache resumes them.\n\n{}",
            notes.join("\n")
        );
    }
    if let Some((u, at)) = parked_worst(r) {
        let _ = writeln!(
            out,
            "\nThe {:.0}% margin is met in the clocked window; the DC level with the clocks parked (t = 0) uses up to {:.0}% of the tolerance ({at}), still a pass.",
            MARGIN * 100.0,
            u * 100.0
        );
    }
    out.push('\n');
}

fn functional(out: &mut String, r: &Results) {
    let finished = r.runs.iter().filter(|x| x.outcome.is_some()).count();
    let windowed = r.runs.iter().filter(|x| x.window.is_some()).count();
    let errors = r.runs.iter().filter(|x| x.error.is_some()).count();
    let _ = writeln!(
        out,
        "## Functional margin over corners and temperatures (grid)\n\nThe worst margin used over the grid's {} corner–temperature pairs (TT, FF, SS × {}; the candidates add the other temperatures), `window / whole run` as above; `fail`: outside a tolerance; `err`: a run that could not finish (a tool error, not a result). Pass with margin: window ≤ {:.0}. Finished runs: {finished}, of which {windowed} have the window value; runs that could not finish: {errors}.\n",
        Cond::grid().len(),
        temps(&GRID_TEMPS),
        MARGIN * 100.0
    );
    let mut cases: Vec<(Cell, f64)> = GRID_RAMPS.map(|x| (Cell::Buffer, x)).to_vec();
    cases.push((Cell::Latch, LATCH_RAMP));
    for (cell, ramp) in cases {
        let _ = writeln!(
            out,
            "### {} at {} (ramp {} ns)\n",
            cell.name(),
            mhz(ramp),
            ns(ramp)
        );
        grid(out, &|f, v| both(r, &[cell], &Cond::grid(), f, v, ramp));
    }
}

fn energy(out: &mut String, r: &Results) {
    let _ = writeln!(
        out,
        "## Energy per operation (buffer, 2LAL, 3-gate buffer load, no wire)\n\nTT 25 °C, aJ per operation (one cycle); `—`: no result.\n"
    );
    for ramp in GRID_RAMPS {
        let _ = writeln!(out, "### TT 25 °C, {} (ramp {} ns)\n", mhz(ramp), ns(ramp));
        grid(out, &|f, v| {
            pick::typical_energy(r, &Shape::Trapezoid, Cell::Buffer, f, v, ramp)
                .map_or("—".into(), aj)
        });
    }
    let ramp = GRID_RAMPS[2];
    let _ = writeln!(
        out,
        "### Worst over corners and temperatures, {}\n",
        mhz(ramp)
    );
    grid(out, &|f, v| {
        worst_energy(r, Cell::Buffer, f, v, ramp).map_or("—".into(), |(e, _)| aj(e))
    });
    let (fast, slow) = (SPLIT_RAMPS[0], SPLIT_RAMPS[SPLIT_RAMPS.len() - 1]);
    let _ = writeln!(
        out,
        "### Split at TT 25 °C\n\nFit `E = a/T + b·T` (T the cycle; weights 1/E²) through the buffer's energies at {} ns ramps: the adiabatic dynamic part falls as RC/T, the leakage part grows as P·T. Entry: dynamic part at {} (aJ) / leakage power `b` (pW) / leakage share of an operation at {} / at {} / largest relative residual of the fit.\n",
        SPLIT_RAMPS.map(ns).join(", "),
        mhz(fast),
        mhz(fast),
        mhz(slow)
    );
    grid(out, &|f, v| {
        let Some(l) = pick::split(r, f, v) else {
            return "—".into();
        };
        let share = |ramp: f64| {
            let t = Timing::new(v, ramp).cycle();
            let total = pick::typical_energy(r, &Shape::Trapezoid, Cell::Buffer, f, v, ramp)
                .unwrap_or(f64::NAN);
            pick::parts(&l, total, t).1 / total * 100.0
        };
        format!(
            "{} / {:.2} / {:.0}% / {:.0}% / {:.1}%",
            aj(l.a / Timing::new(v, fast).cycle()),
            l.b * 1e12,
            share(fast),
            share(slow),
            l.residual * 100.0
        )
    });
}

fn candidates(out: &mut String, r: &Results) {
    let _ = writeln!(
        out,
        "## Datapath candidates\n\nThe buffer-eligible points of each clock on the grid, best first (at most {CANDIDATES}), with each cell's worst margin used over all 15 pairs at the point, `window / whole run`; `fail` also where a pair was not run (the sweep stops at the first candidate that passes, and runs the CSWAP only where the other cells pass).\n"
    );
    let mut cols = vec![
        "clock".to_string(),
        "point".into(),
        "E/op TT 25 °C (aJ)".into(),
    ];
    cols.extend(DATAPATH_CELLS.map(|c| c.name().to_string()));
    header(out, &cols);
    let all = Cond::all();
    for ramp in PICK_RAMPS {
        let cands = pick::candidates(r, &[Cell::Buffer], ramp);
        for (f, vdd) in cands.into_iter().take(CANDIDATES) {
            let e = pick::typical_energy(r, &Shape::Trapezoid, Cell::Buffer, f, vdd, ramp)
                .map_or("—".into(), aj);
            let cells: Vec<String> = DATAPATH_CELLS
                .iter()
                .map(|&c| both(r, &[c], &all, f, vdd, ramp))
                .collect();
            let _ = writeln!(
                out,
                "| {} | {} {vdd:.2} V | {e} | {} |",
                mhz(ramp),
                f.lib(),
                cells.join(" | ")
            );
        }
    }
    out.push('\n');
}

fn latch_pair(out: &mut String, r: &Results) {
    let ramp = LATCH_RAMP;
    let _ = writeln!(
        out,
        "## Clocked latch pair at {} (ramp {} ns): the retention proxy\n\nOne 2LAL latch pair (the forward/reverse pair of #269) clocked at the slowest clock with **ideal neighbours**: its stored symbol is valid in ticks 1–5 of each cycle and the ideal drivers write its inputs again every cycle, so the bit lives in the drivers, not in the pair. A real 2LAL store is a recirculating ring of such stages; its cost per bit is a multiple of this pair's, plus the stages that regenerate the bit. That ring is not measured (open). Entry: energy per cycle at TT 25 °C (aJ) / worst over the grid's pairs (aJ) / margin used over the grid's pairs, `window / whole run`.\n",
        mhz(ramp),
        ns(ramp)
    );
    grid(out, &|f, v| {
        let e = pick::typical_energy(r, &Shape::Trapezoid, Cell::Latch, f, v, ramp)
            .map_or("—".into(), aj);
        let w = Cond::grid()
            .into_iter()
            .filter_map(|c| {
                Some(
                    r.run(Cell::Latch, f, c, v, ramp)?
                        .outcome
                        .as_ref()?
                        .per_op(),
                )
            })
            .fold(f64::NAN, f64::max);
        let m = both(r, &[Cell::Latch], &Cond::grid(), f, v, ramp);
        format!("{e} / {} / {m}", aj(w))
    });
    if r.leak.is_empty() {
        return;
    }
    let _ = writeln!(
        out,
        "### DC leakage at the picks (TT 25 °C)\n\nThe quasi-static leakage of [`s2lal_leakage`] (time-averaged over the cycle), and its energy per cycle at {} against the transient energy.\n",
        mhz(ramp)
    );
    let cols = [
        "cell",
        "point",
        "leakage (pW)",
        "× T (aJ)",
        "transient E/op (aJ)",
    ];
    header(out, &cols.map(String::from));
    for (cell, f, vdd, l) in &r.leak {
        let t = Timing::new(*vdd, ramp).cycle();
        let e = pick::typical_energy(r, &Shape::Trapezoid, *cell, *f, *vdd, ramp)
            .map_or("—".into(), aj);
        let _ = writeln!(
            out,
            "| {} | {} {vdd:.2} V | {:.2} | {} | {e} |",
            cell.name(),
            f.lib(),
            l.power * 1e12,
            aj(l.per_cycle(t))
        );
    }
    out.push('\n');
}

/// The report.
pub fn render(r: &Results) -> String {
    let mut out = String::from("# Vdd × Vt-flavor sweep of the 2LAL cells (issue #16)\n\n");
    let _ = writeln!(
        out,
        "Real ngspice runs on the calibrated ASAP7 cards (BSIM-CMG): the 2LAL (Q2LAL) cells of #269 on the #88 bench, 1-fin devices, a 3-gate buffer load, no wire capacitance (#17), ideal helper-clamp sources. **Trapezoid clocks only** (8 phases, ramp 0.8 tick): the harmonic waveform loss of #269 is not included, and the margins were not measured with the harmonic clock (a single check at the picks is below). Ramps {} ns are {}; the reference design's clocks (#142) are {} and {}, and {} is the fast point. Temperatures {} at every corner; the Liberty files are characterized only at TT 25, FF 0 and SS 100 °C, so the other pairs use the models outside their library's characterization.\n",
        GRID_RAMPS.map(ns).join(", "),
        GRID_RAMPS.map(mhz).join(", "),
        mhz(GRID_RAMPS[1]),
        mhz(GRID_RAMPS[2]),
        mhz(GRID_RAMPS[0]),
        temps(&TEMPS)
    );
    summary(&mut out, r);
    devices::calibration(&mut out, r);
    functional(&mut out, r);
    energy(&mut out, r);
    devices::conduction(&mut out, r);
    devices::chains(&mut out, r);
    crate::vdd_flavor_harmonic::report(&mut out, r);
    candidates(&mut out, r);
    latch_pair(&mut out, r);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn derived_prose() {
        assert_eq!(temps(&[-40.0, 25.0, 125.0]), "-40, 25 and 125 °C");
        assert_eq!(mhz(1e-8), "10 MHz");
        assert_eq!(mhz(1e-7), "1 MHz");
        assert_eq!(step_mv(), 50.0);
        assert_eq!(pct(0.255), "26");
        assert_eq!(pct(1.01), "fail");
        assert_eq!(pct(f64::INFINITY), "fail");
    }
}
