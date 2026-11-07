//! Markdown report of the Vdd × flavor sweep (issue #16,
//! [`crate::vdd_flavor`]), in the style of the #88 and #269 reports.

use std::fmt::Write;

use crate::asap7::Flavor;
use crate::clocks::Timing;
use crate::lal2_report::{aj, header, ns};
use crate::s2lal::Cell;
use crate::s2lal_bench::{SWING_TOL, TRACK_TOL};
use crate::tgate_sweep::VDDS;
use crate::vdd_flavor::{
    self as vf, CHAIN_CONDS, CHAIN_RAMPS, Cond, FLAVORS, GRID_RAMPS, RETENTION_RAMP,
};
use crate::vdd_flavor_chain::{self as chain, Chain};
use crate::vdd_flavor_pick::{self as pick, MARGIN, PICK_RAMPS, Pick};
use crate::vdd_flavor_results::Results;

/// Whether a datapath point was picked at every ramp and a retention point.
pub fn picked(r: &Results) -> bool {
    PICK_RAMPS.iter().all(|&x| pick::datapath(r, x).is_some()) && pick::retention(r).is_some()
}

fn mhz(ramp: f64) -> String {
    format!(
        "{} MHz",
        (1e-6 / Timing::new(0.7, ramp).cycle() * 100.0).round() / 100.0
    )
}

fn vdd_cols(first: &[&str]) -> Vec<String> {
    let mut c: Vec<String> = first.iter().map(|s| s.to_string()).collect();
    c.extend(VDDS.map(|v| format!("{v:.2} V")));
    c
}

/// A flavor × supply table with `cell(f, vdd)` in each entry.
fn grid(out: &mut String, first: &str, cell: &dyn Fn(Flavor, f64) -> String) {
    header(out, &vdd_cols(&[first]));
    for f in FLAVORS {
        let row: Vec<String> = VDDS.iter().map(|&v| cell(f, v)).collect();
        let _ = writeln!(out, "| {} | {} |", f.lib(), row.join(" | "));
    }
    out.push('\n');
}

/// The worst [`pick::used`] as a percentage, or `fail`.
fn used_entry(u: f64) -> String {
    if u.is_finite() && u <= 1.0 {
        format!("{:.0}", u * 100.0)
    } else {
        "fail".into()
    }
}

fn worst_energy(r: &Results, cell: Cell, f: Flavor, vdd: f64, ramp: f64) -> Option<(f64, Cond)> {
    Cond::all()
        .into_iter()
        .filter_map(|c| {
            let o = r.run(cell, f, c, vdd, ramp)?.outcome.as_ref()?;
            Some((o.per_op(), c))
        })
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
        let _ = writeln!(out, "| {what} | {} | none | | | | |", mhz(ramp));
        return;
    };
    let all = Cond::all();
    let used = cells
        .iter()
        .map(|&c| pick::worst_used(r, c, &all, p.flavor, p.vdd, ramp))
        .fold(0.0, f64::max);
    let lo = pick::below(p.vdd);
    let lo_used = lo.map_or(f64::INFINITY, |lo| {
        cells
            .iter()
            .map(|&c| pick::worst_used(r, c, &all, p.flavor, lo, ramp))
            .fold(0.0, f64::max)
    });
    let objective = cells[0];
    let worst = worst_energy(r, objective, p.flavor, p.vdd, ramp)
        .map_or("?".into(), |(e, c)| format!("{} ({})", aj(e), c.label()));
    let _ = writeln!(
        out,
        "| {what} | {} | **{} {:.2} V** | {} | {worst} | {:.0}% | {} at {:.2} V |",
        mhz(ramp),
        p.flavor.lib(),
        p.vdd,
        aj(p.energy),
        used * 100.0,
        used_entry(lo_used),
        lo.unwrap_or(0.0)
    );
}

fn summary(out: &mut String, r: &Results) {
    let _ = writeln!(
        out,
        "## Recommendation\n\nRule ([`vdd_flavor_pick`]): the lowest energy per operation at TT 25 °C among the points whose cells pass at every corner (TT, FF, SS) and every temperature (−40, 0, 25, 100, 125 °C) using at most {:.0}% of the bench's tolerances (swing {:.0}% of Vdd at the sample times, tracking {:.0}% over the run), and that still pass at the next lower supply (a 50 mV droop margin). Datapath cells: buffer, AND, latch pair; objective: the buffer. Retention: the latch pair at the slowest clock; objective: the latch pair's energy per held bit per cycle. Margin used: the worst deviation over all corners and temperatures, as % of its tolerance.\n",
        MARGIN * 100.0,
        SWING_TOL * 100.0,
        TRACK_TOL * 100.0
    );
    header(
        out,
        &[
            "domain",
            "clock",
            "pick",
            "E/op TT 25 °C (aJ)",
            "worst E/op (aJ; where)",
            "margin used",
            "droop step: margin used",
        ]
        .map(String::from),
    );
    for ramp in PICK_RAMPS {
        let what = if ramp == GRID_RAMPS[0] {
            "datapath (fast point)"
        } else {
            "datapath"
        };
        pick_line(
            out,
            r,
            what,
            pick::datapath(r, ramp),
            &pick::DATAPATH_CELLS,
            ramp,
        );
    }
    pick_line(
        out,
        r,
        "retention (per bit)",
        pick::retention(r),
        &[Cell::Latch],
        RETENTION_RAMP,
    );
    out.push('\n');
}

fn functional(out: &mut String, r: &Results) {
    let _ = writeln!(
        out,
        "## Functional margin over corners and temperatures (grid)\n\nThe worst deviation over the grid's 9 corner–temperature pairs (TT, FF, SS × −40, 25, 125 °C; the candidates in the next sections add 0 and 100 °C) as % of its tolerance (the larger of swing and tracking); `fail`: a run outside a tolerance, or one ngspice could not finish. Pass with margin: ≤ {:.0}.\n",
        MARGIN * 100.0
    );
    let windows = r.runs.iter().filter(|x| x.window.is_some()).count();
    let _ = writeln!(
        out,
        "{windows} runs had their worst tracking deviation in the warm-up pass (the DC operating point at t = 0 included) and beyond the margin; they were run again and judged on the measurement window only (see `vdd_flavor`, warm-up). Every other run keeps its whole-run value.\n"
    );
    let mut cases: Vec<(Cell, f64)> = GRID_RAMPS.map(|x| (Cell::Buffer, x)).to_vec();
    cases.push((Cell::Latch, RETENTION_RAMP));
    for (cell, ramp) in cases {
        let _ = writeln!(
            out,
            "### {} at {} (ramp {} ns)\n",
            cell.name(),
            mhz(ramp),
            ns(ramp)
        );
        grid(out, "flavor", &|f, v| {
            used_entry(pick::worst_used(r, cell, &Cond::grid(), f, v, ramp))
        });
    }
}

fn energy(out: &mut String, r: &Results) {
    let _ = writeln!(
        out,
        "## Energy per operation (buffer, 2LAL, 3-gate buffer load, no wire)\n\nTT 25 °C, aJ per operation (one cycle); `—`: the run failed.\n"
    );
    for ramp in GRID_RAMPS {
        let _ = writeln!(out, "### TT 25 °C, {} (ramp {} ns)\n", mhz(ramp), ns(ramp));
        grid(out, "flavor", &|f, v| {
            pick::typical_energy(r, Cell::Buffer, f, v, ramp).map_or("—".into(), aj)
        });
    }
    let ramp = GRID_RAMPS[2];
    let _ = writeln!(
        out,
        "### Worst over corners and temperatures, {}\n",
        mhz(ramp)
    );
    grid(out, "flavor", &|f, v| {
        worst_energy(r, Cell::Buffer, f, v, ramp).map_or("—".into(), |(e, _)| aj(e))
    });
    let _ = writeln!(
        out,
        "### Split at TT 25 °C\n\nLine `E = a + b·T_cycle` through the buffer's energies at 10, 30 and 100 ns ramps: `a` dynamic per operation (aJ), `b` leakage power (pW); the leakage share of an operation at 10 MHz / 1 MHz. Entry: `a / b / share10 / share1`. `unsettled`: the fit's leakage slope is not positive, because the cell's dynamic part still changes over these ramps (it has not settled at 10 ns), so the line does not split it.\n"
    );
    grid(out, "flavor", &|f, v| {
        let Some(l) = pick::split(r, f, v) else {
            return "—".into();
        };
        if l.b <= 0.0 {
            return format!("unsettled ({} / {:.1})", aj(l.a), l.b * 1e12);
        }
        let share = |ramp: f64| {
            let t = Timing::new(v, ramp).cycle();
            let total = pick::typical_energy(r, Cell::Buffer, f, v, ramp).unwrap_or(f64::NAN);
            pick::parts(&l, total, t).1 / total * 100.0
        };
        format!(
            "{} / {:.1} / {:.0}% / {:.0}%",
            aj(l.a),
            l.b * 1e12,
            share(GRID_RAMPS[1]),
            share(GRID_RAMPS[2])
        )
    });
}

fn conduction(out: &mut String, r: &Results) {
    let _ = writeln!(
        out,
        "## T-gate conduction against Vdd ≳ 2|Vt|\n\nDC sweep of #86 on the cell devices (bare 1-fin T-gate, the case's fitted shifts). Entry: worst over the grid's corners and temperatures of the mid-swing on-resistance (kΩ) / `2·max(Vtn, |Vtp|)` (V, constant-current threshold, worst case); `✓` where Vdd ≥ that; `*`: the DC sweep failed its current-balance check (#86, relative 1e-5) at some corner–temperature pair, so the worst is over the others only.\n"
    );
    grid(out, "flavor", &|f, v| {
        let ts: Vec<_> = Cond::all()
            .into_iter()
            .filter_map(|c| r.tgate_at(f, c, v))
            .collect();
        if ts.is_empty() {
            return "—".into();
        }
        let rm = ts.iter().map(|t| t.r_mid).fold(0.0, f64::max);
        let vt2 = ts
            .iter()
            .map(|t| 2.0 * t.vt.0.max(t.vt.1))
            .fold(0.0, f64::max);
        let ok = if v >= vt2 { " ✓" } else { "" };
        let part = if ts.len() < Cond::grid().len() {
            "*"
        } else {
            ""
        };
        format!("{:.1}{part} / {vt2:.3}{ok}", rm * 1e-3)
    });
    let _ = writeln!(
        out,
        "Worst-point on-resistance of 1 / 2 / 3 T-gates in series (kΩ), worst over the grid's corners and temperatures (the `*` pairs above omitted):\n"
    );
    grid(out, "flavor", &|f, v| {
        let w = |k: usize| {
            Cond::all()
                .into_iter()
                .filter_map(|c| r.tgate_at(f, c, v))
                .map(|t| t.r_worst[k])
                .fold(0.0, f64::max)
        };
        format!(
            "{:.1} / {:.1} / {:.1}",
            w(0) * 1e-3,
            w(1) * 1e-3,
            w(2) * 1e-3
        )
    });
}

fn chains(out: &mut String, r: &Results) {
    let _ = writeln!(
        out,
        "## Series depth and fan-out (transient)\n\nThe clock through `d` T-gates in series into `n` downstream buffers ([`vdd_flavor_chain`]). Entry: phase lag (ps) / amplitude loss (% of Vdd), worst over {}; `—`: the clock did not arrive or the run failed.\n",
        CHAIN_CONDS.map(|c| c.label()).join(", ")
    );
    for ramp in CHAIN_RAMPS {
        let mut cols = vec!["flavor".to_string(), "Vdd (V)".to_string()];
        cols.extend(
            chain::configurations()
                .iter()
                .map(|c| format!("d={} n={}", c.depth, c.fanout)),
        );
        let _ = writeln!(out, "### Ramp {} ns ({})\n", ns(ramp), mhz(ramp));
        header(out, &cols);
        for f in FLAVORS {
            for v in VDDS {
                let e: Vec<String> = chain::configurations()
                    .into_iter()
                    .map(|c| chain_entry(r, f, v, ramp, c))
                    .collect();
                let _ = writeln!(out, "| {} | {v:.2} | {} |", f.lib(), e.join(" | "));
            }
        }
        out.push('\n');
    }
}

fn chain_entry(r: &Results, f: Flavor, v: f64, ramp: f64, c: Chain) -> String {
    let runs: Vec<_> = r
        .chain
        .iter()
        .filter(|x| x.flavor == f && x.timing.vdd == v && x.timing.ramp == ramp && x.chain == c)
        .collect();
    if runs.is_empty() || runs.iter().any(|x| x.arrival.is_none()) {
        return "—".into();
    }
    let lag = runs
        .iter()
        .filter_map(|x| x.arrival)
        .map(|a| a.lag)
        .fold(0.0, f64::max);
    let loss = runs
        .iter()
        .filter_map(|x| x.arrival)
        .map(|a| a.loss)
        .fold(0.0, f64::max);
    format!("{:.1} / {:.2}", lag * 1e12, loss * 100.0)
}

fn candidates(out: &mut String, r: &Results) {
    let _ = writeln!(
        out,
        "## Datapath candidates\n\nThe buffer-eligible points of each clock on the grid, best first, with the worst margin used (%) of each datapath cell over all 15 corner–temperature pairs (`fail` also where a pair was not run: the sweep stops at the first candidate that passes), at the point and at the droop step below; the sweep runs the AND and latch until one passes. CSWAP (picks only): {}.\n",
        CHAIN_CONDS.map(|c| c.label()).join(", ")
    );
    header(
        out,
        &[
            "clock",
            "point",
            "E/op TT 25 °C (aJ)",
            "buffer",
            "AND",
            "latch",
            "CSWAP",
        ]
        .map(String::from),
    );
    for ramp in PICK_RAMPS {
        let all = Cond::all();
        for (f, vdd) in pick::candidates(r, &[Cell::Buffer], ramp)
            .into_iter()
            .take(vf::CANDIDATES)
        {
            let lo = pick::below(vdd).unwrap_or(0.0);
            let entry = |cell: Cell| {
                format!(
                    "{} / {}",
                    used_entry(pick::worst_used(r, cell, &all, f, vdd, ramp)),
                    used_entry(pick::worst_used(r, cell, &all, f, lo, ramp))
                )
            };
            let cswap: Vec<String> = CHAIN_CONDS
                .iter()
                .filter_map(|&c| r.run(Cell::Cswap, f, c, vdd, ramp))
                .map(|x| used_entry(pick::used(Some(x))))
                .collect();
            let e = pick::typical_energy(r, Cell::Buffer, f, vdd, ramp).map_or("—".into(), aj);
            let _ = writeln!(
                out,
                "| {} | {} {vdd:.2} V | {e} | {} | {} | {} | {} |",
                mhz(ramp),
                f.lib(),
                entry(Cell::Buffer),
                entry(Cell::And),
                entry(Cell::Latch),
                if cswap.is_empty() {
                    "—".into()
                } else {
                    cswap.join(", ")
                }
            );
        }
    }
    out.push('\n');
}

fn retention(out: &mut String, r: &Results) {
    let ramp = RETENTION_RAMP;
    let _ = writeln!(
        out,
        "## Retention: the latch pair at {} (ramp {} ns)\n\nEntry: energy per held bit per cycle at TT 25 °C (aJ) / worst over corners and temperatures (aJ) / hold margin (100% minus the worst margin used, over the grid's corners and temperatures; `fail` if a run fails). The pick in the summary is checked at all 15 pairs.\n",
        mhz(ramp),
        ns(ramp)
    );
    grid(out, "flavor", &|f, v| {
        let e = pick::typical_energy(r, Cell::Latch, f, v, ramp).map_or("—".into(), aj);
        let w = worst_energy(r, Cell::Latch, f, v, ramp).map_or("—".into(), |x| aj(x.0));
        let u = pick::worst_used(r, Cell::Latch, &Cond::grid(), f, v, ramp);
        let m = if u <= 1.0 {
            format!("{:.0}%", (1.0 - u) * 100.0)
        } else {
            "fail".into()
        };
        format!("{e} / {w} / {m}")
    });
    if r.leak.is_empty() {
        return;
    }
    let _ = writeln!(
        out,
        "### DC leakage at the picks (TT 25 °C)\n\nThe quasi-static leakage of [`s2lal_leakage`] (time-averaged over the cycle), and its energy per cycle at 1 MHz against the transient energy.\n"
    );
    header(
        out,
        &[
            "cell",
            "point",
            "leakage (pW)",
            "× T at 1 MHz (aJ)",
            "transient E/op (aJ)",
        ]
        .map(String::from),
    );
    for (cell, f, vdd, l) in &r.leak {
        let t = Timing::new(*vdd, ramp).cycle();
        let e = pick::typical_energy(r, *cell, *f, *vdd, ramp).map_or("—".into(), aj);
        let _ = writeln!(
            out,
            "| {} | {} {vdd:.2} V | {:.1} | {} | {e} |",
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
    let mut out = String::from(
        "# Vdd × Vt-flavor sweep of the 2LAL cells (issue #16)\n\nReal ngspice runs on the calibrated ASAP7 cards (BSIM-CMG), the 2LAL (Q2LAL) cells of #269 on the #88 bench, 1-fin devices, a 3-gate buffer load, no wire capacitance (#17). Each flavor and corner has its own fitted `dvtshift` pair (#94); SRAM has a Liberty file only at TT, so its SS and FF runs use the SS and FF cards with the TT shift. Clocks: the 8-phase trapezoid, ramp 0.8 tick; 10 and 100 ns ramps are the reference design's 10 and 1 MHz (#142), 1 ns is the fast point. Temperatures −40…125 °C at every corner; the Liberty files are characterized only at TT 25, FF 0 and SS 100 °C, so the other pairs use the models outside their library's characterization.\n\n",
    );
    summary(&mut out, r);
    functional(&mut out, r);
    energy(&mut out, r);
    conduction(&mut out, r);
    chains(&mut out, r);
    candidates(&mut out, r);
    retention(&mut out, r);
    out
}
