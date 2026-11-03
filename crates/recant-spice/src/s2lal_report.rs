//! The markdown report of the S2LAL sweep (issue #88): checks, functional
//! tables, energy per operation against ramp time at both loads with the
//! conventional inverter beside it, measured leakage, fits, minima and the
//! energy each clock phase delivers and gets back.

use std::fmt::Write as _;

use crate::asap7::Flavor;
use crate::clocks::{FLAT_FRACTION, SETTLE_SPAN, SETTLE_STEP, Timing};
use crate::s2lal::Cell;
use crate::s2lal_bench::{STEPS_PER_RAMP, SWING_TOL, TRACK_TOL};
use crate::s2lal_fit::{self, FIT_MIN_RAMP, SLOPE_MIN_RAMP};
use crate::s2lal_load::{BUFFER_GATES, Fanout};
use crate::s2lal_reference::{CMOS_EDGE, RANDOM_ALPHA};
use crate::s2lal_report_clocks;
use crate::s2lal_sweep::{
    CONS_TOL, FLAVORS, FUNCTIONAL_RAMP, RAMPS, RC, RC_TOL, Results, SWEEP_VDDS, VDDS,
};

pub(crate) fn aj(e: f64) -> String {
    format!("{:.2}", e * 1e18)
}

pub(crate) fn ps(t: f64) -> String {
    format!("{}", (t * 1e12 * 1000.0).round() / 1000.0)
}

/// Whether the RC check and the conservation check passed.
pub fn checks_pass(r: &Results) -> bool {
    r.rc.iter()
        .all(|(_, f, e)| (f.net() / (2.0 * e) - 1.0).abs() <= RC_TOL)
        && r.cons.iter().all(|c| {
            let o = &c.3;
            (o.net() - o.devices.unwrap_or(f64::NAN) - o.loads).abs() <= CONS_TOL * o.net().abs()
        })
}

/// Whether every cell met the swing and tracking tolerances at
/// [`FUNCTIONAL_RAMP`], with and without null cycles.
pub fn functional_pass(r: &Results) -> bool {
    let at = r.points.iter().filter(|p| p.timing.ramp == FUNCTIONAL_RAMP);
    at.chain(&r.null)
        .all(|p| p.outcome.functional() && p.outcome.tracks())
}

fn header(out: &mut String, r: &Results) {
    let caps: Vec<String> = r
        .gate_cap
        .iter()
        .map(|(f, c)| format!("{} {:.4} fF", f.lib(), c * 1e15))
        .collect();
    let _ = writeln!(
        out,
        "# S2LAL cell library slice 1: energy per operation vs ramp time (issue #88)\n\n\
Real ngspice runs on the calibrated ASAP7 cards (#14 shifts), TT, 25 °C. Every FET is a 1-fin device of the \
flavor's INVx1 models (L = 20 nm). Clocks: 8-phase trapezoid, tick = ramp + {FLAT_FRACTION} × ramp, cycle = \
8 ticks; inputs from adiabatic drivers with the Fig. 7 timing. Energy: net of every source (8 clocks, input \
drivers, supply) over whole cycles after a warm-up pass of every input combination, one operation per cycle, \
step-mean integration of v·i on the simulator's points (largest step ramp/{STEPS_PER_RAMP}, at most {} ps for \
{} ps after every ramp corner). The input drivers' energy (the cell's own input gate charge and gate leakage) \
is included. A chained cell's input charge is paid by the cell driving it, through that cell's load: this \
holds only for the \"(own)\" columns, whose loads match an identical successor; the buffer-load columns (3 gates) \
understate AND/OR (successor rails of up to 5 gates) and CSWAP (up to 27). Before each run the netlist is checked on the \
switch graph at every tick: no floating node, no path between references at different levels.\n\n\
**Loads** (ideal capacitors, no wire): a 1-fin gate is the INVx1 pin capacitance / 6 ({}). *Buffer load*: \
{BUFFER_GATES} gates on every output rail (one downstream buffer). *Own load*: each output rail carries the \
gates of the matching input rail of an identical cell (AND/OR: the larger input; CSWAP: C′→C, A′→A, B′→B; \
latch: both inputs, as S_i feeds the next forward and the previous reverse stage).\n\n\
| cell | gates per input rail |\n|---|---|",
        SETTLE_STEP * 1e12,
        SETTLE_SPAN * 1e12,
        caps.join(", ")
    );
    for (cell, g) in &r.gates {
        let list: Vec<String> = g.iter().map(|(k, v)| format!("{k} {v}")).collect();
        let _ = writeln!(out, "| {} | {} |", cell.name(), list.join(", "));
    }
}

fn harness(out: &mut String, r: &Results) {
    let (v, tau) = (0.7, RC.0 * RC.1);
    let half = 0.5 * RC.1 * v * v;
    let _ = writeln!(
        out,
        "\n## Energy harness check: RC driven by the trapezoid\n\n\
R = {} kΩ, C = {} fF (τ = {:.1} ps), V = {v} V, flat 20 τ. Per ramp E = C V² (τ/T) [1 − (τ/T)(1 − e^(−T/τ))]; \
per cycle the net is 2E, delivered ½CV² + E, returned ½CV² − E. Tolerance on the net: {}%.\n\n\
| ramp (ps) | T/τ | net (aJ) | 2E (aJ) | error | delivered error | returned error |\n|---|---|---|---|---|---|---|",
        RC.0 * 1e-3,
        RC.1 * 1e15,
        tau * 1e12,
        RC_TOL * 100.0
    );
    for (ramp, f, e) in &r.rc {
        let _ = writeln!(
            out,
            "| {} | {:.2} | {} | {} | {:+.3}% | {:+.2e} | {:+.2e} |",
            ps(*ramp),
            ramp / tau,
            aj(f.net()),
            aj(2.0 * e),
            100.0 * (f.net() / (2.0 * e) - 1.0),
            f.delivered / (half + e) - 1.0,
            f.returned / (half - e) - 1.0
        );
    }
    let _ = writeln!(
        out,
        "\n## Energy conservation (0.7 V, buffer load, every transistor terminal and load metered)\n\n\
By Kirchhoff's laws (Tellegen) the sources' net equals the energy into all transistors and loads, by the same \
rule on the same points, whatever the integration error: this checks the bookkeeping (every source and \
terminal, signs, window), not accuracy, which the RC check bounds. Tolerance: {CONS_TOL:e} of the net.\n\n\
| flavor | cell | ramp (ps) | sources net (aJ) | residual / net |\n|---|---|---|---|---|"
    );
    for (f, cell, ramp, o) in &r.cons {
        let res = o.net() - o.devices.unwrap_or(f64::NAN) - o.loads;
        let _ = writeln!(
            out,
            "| {} | {} | {} | {} | {:.2e} |",
            f.lib(),
            cell.name(),
            ps(*ramp),
            aj(o.net()),
            res / o.net()
        );
    }
    let _ = writeln!(
        out,
        "\nChecks: **{}**",
        if checks_pass(r) { "pass" } else { "FAIL" }
    );
}

fn functional(out: &mut String, r: &Results) {
    let cols: Vec<(Flavor, f64)> = FLAVORS.iter().flat_map(|&f| VDDS.map(|v| (f, v))).collect();
    let heads: Vec<String> = cols
        .iter()
        .map(|(f, v)| format!("{} {v} V", f.lib()))
        .collect();
    let _ = writeln!(
        out,
        "\n## Functional check at {} ps ramps (buffer load)\n\n\
Each entry: worst deviation at the sample times / worst deviation from the expected waveform sampled 8 times \
per tick over the whole run (ramps included), % of Vdd; tolerances {}% and {}%. First table: every input \
combination; second: every combination followed by a null cycle.\n",
        ps(FUNCTIONAL_RAMP),
        SWING_TOL * 100.0,
        TRACK_TOL * 100.0
    );
    for (name, null) in [("combinations", false), ("with null cycles", true)] {
        let _ = writeln!(
            out,
            "| {name} | {} |\n|---|{}",
            heads.join(" | "),
            "---|".repeat(cols.len())
        );
        for cell in Cell::ALL {
            let mut row = format!("| {} |", cell.name());
            for (f, v) in &cols {
                let p = if null {
                    r.null
                        .iter()
                        .find(|p| p.cell == cell && p.flavor == *f && p.timing.vdd == *v)
                } else {
                    r.point(cell, *f, Fanout::Buffer, *v, FUNCTIONAL_RAMP)
                };
                let o = &p.expect("functional point").outcome;
                let tr = o.track.as_ref().map_or(f64::NAN, |t| t.0);
                let mark = if o.functional() && o.tracks() {
                    ""
                } else {
                    " FAIL"
                };
                let _ = write!(
                    row,
                    " {:.2} / {:.2}{mark} |",
                    100.0 * o.swing_error,
                    100.0 * tr
                );
            }
            let _ = writeln!(out, "{row}");
        }
        out.push('\n');
    }
    let short: Vec<String> = RAMPS
        .iter()
        .filter_map(|&ramp| {
            let all: Vec<_> = r.points.iter().filter(|p| p.timing.ramp == ramp).collect();
            let bad = all.iter().filter(|p| !p.outcome.functional()).count();
            (bad > 0).then(|| format!("{} ps: {bad} of {}", ps(ramp), all.len()))
        })
        .collect();
    let _ = writeln!(
        out,
        "Functional at {} ps: **{}**. Sweep points outside the swing tolerance (marked * below): {}.",
        ps(FUNCTIONAL_RAMP),
        if functional_pass(r) { "pass" } else { "FAIL" },
        if short.is_empty() {
            "none".into()
        } else {
            short.join(", ")
        }
    );
}

/// The (cell, load) pairs swept at every ramp at `vdd`.
fn columns(r: &Results, vdd: f64) -> Vec<(Cell, Fanout)> {
    let mut v = Vec::new();
    for cell in Cell::ALL {
        for l in [Fanout::Buffer, Fanout::Own] {
            let all = RAMPS.iter().all(|&t| {
                r.points.iter().any(|p| {
                    p.cell == cell && p.fanout == l && p.timing.vdd == vdd && p.timing.ramp == t
                })
            });
            if all {
                v.push((cell, l));
            }
        }
    }
    v
}

fn energy(out: &mut String, r: &Results) {
    let names = |cols: &[(Cell, Fanout)]| -> Vec<String> {
        cols.iter()
            .map(|(c, l)| {
                if *l == Fanout::Own {
                    format!("{} (own)", c.name())
                } else {
                    c.name().into()
                }
            })
            .collect()
    };
    let _ = writeln!(
        out,
        "\n## Energy per operation (aJ) vs ramp time\n\n\
Supplies {SWEEP_VDDS:?} V (0.6 V is in the functional and leakage tables only; the grid was cut to keep the \
run within the shared host's budget); own load at 0.7 V only. One operation = one cycle, averaged over every input combination. Columns without \"(own)\": buffer load; \
\"(own)\": own load (only where it differs; not run for the OR, the AND with every input complemented, whose \
energies equal the AND's). The inverter (the buffer circuit with its output symbols relabelled; equal energies) \
is run only in the functional table. Latch = the forward/reverse pair. CMOS = the conventional inverter of the same 1-fin devices, input edges {} ps, at the same \
cycle time: measured with one output rise and fall per cycle (α = 1) at fan-out 1 (2 gates) and at the buffer \
load (3 gates), and at α = 1/4 (random data, fan-out 1: α × switching + leakage over the cycle); C_L·V² is the \
analytic α = 1 value. A quad-rail S2LAL output has four loaded rails, two of which pulse per operation. \
* = outside the swing tolerance.",
        ps(CMOS_EDGE)
    );
    for f in FLAVORS {
        for vdd in SWEEP_VDDS {
            let cols = columns(r, vdd);
            let names = names(&cols);
            let cap = r
                .gate_cap
                .iter()
                .find(|c| c.0 == f)
                .map_or(f64::NAN, |c| c.1);
            let pl = r.cmos_leak_of(f, vdd).unwrap_or(f64::NAN);
            let _ = writeln!(
                out,
                "\n### {} {vdd} V\n\n| ramp (ps) | {} | CMOS FO1 α=1 | CMOS 3 gates α=1 | CMOS FO1 α=¼ | C_L·V² FO1 | C_L·V² 3 gates |\n|---|{}---|---|---|---|---|",
                f.lib(),
                names.join(" | "),
                "---|".repeat(cols.len())
            );
            for ramp in RAMPS {
                let mut row = format!("| {} |", ps(ramp));
                for (cell, l) in &cols {
                    let p = r.point(*cell, f, *l, vdd, ramp).expect("point");
                    let mark = if p.outcome.functional() { "" } else { "*" };
                    let _ = write!(row, " {}{mark} |", aj(p.outcome.per_op()));
                }
                let cyc = Timing::new(vdd, ramp).cycle();
                let (c1, c3) = (
                    r.cmos_at(f, vdd, ramp, 2).expect("cmos"),
                    r.cmos_at(f, vdd, ramp, 3).expect("cmos"),
                );
                let _ = writeln!(
                    out,
                    "{row} {} | {} | {} | {} | {} |",
                    aj(c1.per_cycle),
                    aj(c3.per_cycle),
                    aj(c1.at_activity(RANDOM_ALPHA, cyc, pl)),
                    aj(2.0 * cap * vdd * vdd),
                    aj(3.0 * cap * vdd * vdd)
                );
            }
        }
    }
}

fn fits(out: &mut String, r: &Results) {
    let _ = writeln!(
        out,
        "\n## Leakage, fits and minima\n\n\
P_leak: measured at DC, the quasi-static operating point at the plateau and 4 ramp midpoints of every tick \
of every input combination, time-averaged (min–max over the states); leak share = P_leak × cycle / E at \
the longest ramp (≈ 1 if the leakage measure explains the long-ramp floor). Fit: \
E − P_leak·T_cycle = A/T + C over functional points with T ≥ {} ps where P_leak·T_cycle ≤ E/2 (weights \
1/E²); C is shown as value ± standard error ± leakage uncertainty (the change of C for P_leak ± {}%; the \
measured leakage explains 93–99% of the longest-ramp energy, 81% for one case) and is \"not resolved\" when \
|C| is below twice its standard error or below its leakage uncertainty, or with only two points; it is not \
interpreted as a loss mechanism. Slope = log-log slope of E − P_leak·T_cycle over functional points with \
T ≥ {} ps where the leakage is at most half of E († = 3 points or fewer: weak). Minima: model (T* = \
√(A/(P_leak·{:.0})), E = 2√(A·P_leak·{:.0}) + C) and measured (smallest functional swept point). Ratios: \
measured minimum vs CMOS FO1 α=¼ at the same cycle time, per operation and per output (E_min divided by the \
cell's outputs: 3 for the CSWAP, 2 latching stages for the latch pair, 1 otherwise); and E(10 ps) vs CMOS 3 \
gates α=1 (upper-bound baseline) and vs CMOS FO1 α=¼ (random data). The baseline is one inverter operation: \
for the CSWAP (three outputs, two of them muxes) and the latch pair (two stages) the per-operation ratio is not \
like-for-like, and the per-output ratio is the closer comparison; even so these data do not decide the CSWAP \
against a CMOS Fredkin (two mux2 and a buffer), which is future work. All ratios assume an ideal clock supply; \
the efficiency a real supply needs is in the clock-supply section below.\n\n\
| cell | load | flavor | Vdd | P_leak (pW) | leak share | A (aJ·ns) | C (aJ) | slope (pts) | model min (aJ @ ns) | measured min (aJ @ ns) | CMOS FO1 α=¼ / min | min per output (aJ) | CMOS FO1 α=¼ / per-output min | E(10 ps) / CMOS 3g α=1 | E(10 ps) / CMOS FO1 α=¼ |\n\
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|",
        ps(FIT_MIN_RAMP),
        s2lal_fit::P_LEAK_UNC * 100.0,
        ps(SLOPE_MIN_RAMP),
        s2lal_fit::cycle_factor(),
        s2lal_fit::cycle_factor()
    );
    let mut rows: Vec<(Cell, Fanout, Flavor, f64)> = Vec::new();
    for (cell, l) in columns(r, SWEEP_VDDS[SWEEP_VDDS.len() - 1]) {
        for f in FLAVORS {
            for vdd in SWEEP_VDDS {
                if columns(r, vdd).contains(&(cell, l)) {
                    rows.push((cell, l, f, vdd));
                }
            }
        }
    }
    {
        for (cell, l, f, vdd) in rows {
            {
                let lk = r.leak_of(cell, f, vdd).expect("leak");
                let pts: Vec<_> = RAMPS
                    .iter()
                    .map(|&t| r.point(cell, f, l, vdd, t).expect("point"))
                    .collect();
                let (fr, fe): (Vec<f64>, Vec<f64>) = pts
                    .iter()
                    .filter(|p| p.outcome.functional())
                    .map(|p| (p.timing.ramp, p.outcome.per_op()))
                    .unzip();
                let last = pts.last().expect("points");
                let share = lk.per_cycle(last.timing.cycle()) / last.outcome.per_op();
                let pl = r.cmos_leak_of(f, vdd).unwrap_or(f64::NAN);
                let e10 = &pts[0].outcome;
                let mark = if e10.functional() { "" } else { "*" };
                let cyc0 = Timing::new(vdd, RAMPS[0]).cycle();
                let c3 = r.cmos_at(f, vdd, RAMPS[0], 3).expect("cmos").per_cycle;
                let c1 = r.cmos_at(f, vdd, RAMPS[0], 2).expect("cmos").at_activity(
                    RANDOM_ALPHA,
                    cyc0,
                    pl,
                );
                let fit = s2lal_fit::fit(&fr, &fe, lk.power);
                let body = match fit {
                    Some(fit) => {
                        let (mt, me) = fit.measured_min;
                        let cm = r.cmos_at(f, vdd, mt, 2).expect("cmos").at_activity(
                            RANDOM_ALPHA,
                            Timing::new(vdd, mt).cycle(),
                            pl,
                        );
                        let (a, c) = match fit.ac {
                            Some(ac) => {
                                let c = format!(
                                    "{} ± {} ± {}",
                                    aj(ac.c.0),
                                    ac.c.1.map_or("n/a".into(), aj),
                                    aj(ac.c_leak)
                                );
                                let c = if ac.c_resolved() {
                                    c
                                } else {
                                    format!("not resolved ({c})")
                                };
                                (format!("{:.3}", ac.a * 1e27), c)
                            }
                            None => ("n/a (< 2 points)".to_string(), "n/a".to_string()),
                        };
                        let n = outputs(cell);
                        format!(
                            "{a} | {c} | {}{} ({}) | {} | {} @ {:.2} | {:.1} | {} | {:.1}",
                            fit.slope.map_or("n/a".into(), |s| format!("{s:.3}")),
                            if fit.slope_points <= 3 { " †" } else { "" },
                            fit.slope_points,
                            fit.model_min.map_or("n/a".into(), |(t, e)| format!(
                                "{} @ {:.2}",
                                aj(e),
                                t * 1e9
                            )),
                            aj(me),
                            mt * 1e9,
                            cm / me,
                            aj(me / n),
                            cm / (me / n)
                        )
                    }
                    None => "n/a | n/a | n/a | n/a | n/a | n/a | n/a | n/a".into(),
                };
                let _ = writeln!(
                    out,
                    "| {} | {} | {} | {vdd} | {:.1} ({:.1}–{:.1}) | {:.2} | {body} | {:.2}{mark} | {:.2}{mark} |",
                    cell.name(),
                    if l == Fanout::Own { "own" } else { "buffer" },
                    f.lib(),
                    lk.power * 1e12,
                    lk.range.0 * 1e12,
                    lk.range.1 * 1e12,
                    share,
                    e10.per_op() / c3,
                    e10.per_op() / c1
                );
            }
        }
    }
}

/// Outputs per operation for the per-output comparison: the CSWAP's three
/// outputs, the latch pair's two latching stages, one otherwise.
pub(crate) fn outputs(cell: Cell) -> f64 {
    match cell {
        Cell::Cswap => 3.0,
        Cell::Latch => 2.0,
        _ => 1.0,
    }
}

fn sine(out: &mut String, r: &Results) {
    let _ = writeln!(
        out,
        "\n## Option: ω + 3ω flat-top sinusoidal clocks (buffer, LVT, 0.7 V)\n\n\
Same tick and cycle as the trapezoid at each ramp; the data drivers follow the same shapes (an input rises with \
the sinusoid one phase earlier and falls with the one a phase later). A sinusoid's transitions span about 4 \
ticks, so an input is still changing while the clock it gates has left its rest level: the T-gate and the hold \
device it replaces conduct together while the clock is between the rails, a crowbar current for a fixed \
fraction of each cycle. The energy then grows with the cycle time instead of falling as 1/T. S2LAL needs \
quasi-trapezoidal clocks (paper §II.C rule 4) or, with sinusoids, input timing that keeps every input still \
through the whole clock transition.\n\n| ramp (ps) | E/op sine (aJ) | E/op trapezoid (aJ) | swing error |\n|---|---|---|---|"
    );
    for (ramp, o) in &r.sine {
        let trap = r
            .point(Cell::Buffer, Flavor::Lvt, Fanout::Buffer, 0.7, *ramp)
            .map_or(f64::NAN, |p| p.outcome.per_op());
        let _ = writeln!(
            out,
            "| {} | {} | {} | {:.4} |",
            ps(*ramp),
            aj(o.per_op()),
            aj(trap),
            o.swing_error
        );
    }
}

/// The whole report.
pub fn render(r: &Results) -> String {
    let mut out = String::new();
    header(&mut out, r);
    harness(&mut out, r);
    functional(&mut out, r);
    energy(&mut out, r);
    fits(&mut out, r);
    s2lal_report_clocks::phases(&mut out, r);
    s2lal_report_clocks::supply(&mut out, r);
    sine(&mut out, r);
    out
}
