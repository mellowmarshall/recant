//! The issue #17 report (`recant-s2lal --wires`): the run-free tables of
//! [`crate::wire_tables`], then the loaded stages at the #16 picks (energy,
//! margin and lag, read at the far end of the wires) and the margin over
//! every corner and temperature. The report states the margins; it does
//! not fail on them.

use std::fmt::Write as _;

use crate::lal2_wire::Quantile;
use crate::lal2_wire_run::{CELLS, WireResults};
use crate::vdd_flavor_pick as pick;
use crate::wire::Rc;
use crate::{tgate_tau, wire_nets, wire_preset, wire_tables};

/// The committed routed-net summary (`recant-baseline wires`).
pub const NETS: &str = include_str!("../tests/data/wire_nets.tsv");

/// The committed τ_stage summary (`recant-tgate --tau`).
pub const TAU: &str = include_str!("../tests/data/tgate_tau.tsv");

/// The committed CMOS cell capacitance summary (`recant-s2lal --cmos-caps`).
pub const CAPS: &str = include_str!("../tests/data/cmos_caps.tsv");

fn ps(x: Option<f64>) -> String {
    x.map_or("–".into(), |v| format!("{:.2}", v * 1e12))
}

fn runs(out: &mut String, x: &WireResults, wire_tau: (f64, f64)) {
    out.push_str(
        "| point | flavor / Vdd / ramp | cell | energy none / median / p90 (aJ/op) | \
energy wired (× none) | margin used none / median / p90 | lag none / median / p90 (ps) | \
wire lag median / p90 (ps) | #16 cache energy (aJ/op) |\n|---|---|---|---|---|---|---|---|---|\n",
    );
    for (p, pt) in x.points.iter().enumerate() {
        for cell in CELLS {
            let r = |w| x.run(p, cell, w);
            let qs = [None, Some(Quantile::Median), Some(Quantile::P90)];
            let e: Vec<Option<f64>> = qs
                .iter()
                .map(|&w| r(w).map(|r| r.outcome.per_op()))
                .collect();
            let f = |v: Option<f64>, k: f64| v.map_or("–".into(), |v| format!("{:.4}", v * k));
            let ratio = |i: usize| match (e[0], e[i]) {
                (Some(a), Some(b)) => format!("{:.3}", b / a),
                _ => "–".into(),
            };
            let used = |w| r(w).map_or("–".into(), |r| format!("{:.3}", r.used));
            let lag = |w| r(w).and_then(|r| r.lag);
            let wl = |w| match (lag(None), lag(w)) {
                (Some(a), Some(b)) => Some(b - a),
                _ => None,
            };
            let cached = if cell == CELLS[0] {
                f(pt.cached, 1e18)
            } else {
                "–".into()
            };
            let _ = writeln!(
                out,
                "| {} | {} {:.2} V {} ns | {} | {} / {} / {} | {} / {} | {} / {} / {} | {} / {} / {} | {} / {} | {cached} |",
                pt.label,
                pt.flavor.lib(),
                pt.vdd,
                pt.ramp * 1e9,
                cell.name(),
                f(e[0], 1e18),
                f(e[1], 1e18),
                f(e[2], 1e18),
                ratio(1),
                ratio(2),
                used(qs[0]),
                used(qs[1]),
                used(qs[2]),
                ps(lag(qs[0])),
                ps(lag(qs[1])),
                ps(lag(qs[2])),
                ps(wl(qs[1])),
                ps(wl(qs[2])),
            );
        }
    }
    let _ = writeln!(
        out,
        "\nThe preset's wire term (Elmore, LVT TT {} V R_on min with the median wire, max with the p90 wire): {}–{} ps.",
        tgate_tau::VDD,
        ps(Some(wire_tau.0)),
        ps(Some(wire_tau.1))
    );
}

fn corners(out: &mut String, x: &WireResults) {
    let _ = writeln!(
        out,
        "| point | wires | conditions | worst margin used (cell, corner, °C) | within the rule's {} |\n|---|---|---|---|---|",
        pick::MARGIN
    );
    for (p, pt) in x.points.iter().enumerate().filter(|(_, pt)| pt.corners) {
        for q in Quantile::ALL {
            let Some(w) = x.worst(p, Some(q)) else {
                continue;
            };
            let _ = writeln!(
                out,
                "| {} {:.2} V {} ns | {} | {} | {:.3} ({}, {}, {}) | {} |",
                pt.flavor.lib(),
                pt.vdd,
                pt.ramp * 1e9,
                q.name(),
                x.conds(p, Some(q)),
                w.used,
                w.cell.name(),
                w.cond.corner,
                w.cond.temp,
                if w.used <= pick::MARGIN { "yes" } else { "NO" }
            );
        }
    }
}

/// The report of `x` with the committed summaries and layer values.
pub fn render(x: &WireResults) -> Result<String, String> {
    let rows = wire_nets::parse(NETS)?;
    let rc = Rc::asap7();
    let r = wire_preset::tau_row(TAU)?;
    let wire_tau = wire_preset::wire_tau(&r, &rows, &rc)?;
    let mut out = String::from("### Layer values (ORFS asap7 setRC.tcl)\n\n");
    wire_tables::layers(&mut out, &rc)?;
    out.push_str("\n### Routed nets of Baseline A (DEF lengths, OpenRCX SPEF)\n\n");
    wire_tables::nets(&mut out, &rows)?;
    out.push_str("\n### 2LAL stage wires and k_C,wire\n\n");
    wire_tables::wire_kc(&mut out, &r, &rows, &rc)?;
    out.push_str("\n### Total k_C (data path, LVT TT 0.70 V)\n\n");
    wire_tables::total_kc(&mut out, &r, CAPS, &rows, &rc)?;
    out.push_str(
        "\n### Loaded stages (TT 25 °C; wired = the wire plus the in-cell C at its near end; \
margin and lag at the far end)\n\n",
    );
    runs(&mut out, x, wire_tau);
    out.push_str(
        "\n### Margin with the wires at the picks and the next supply (buffer and AND only, \
every corner and temperature)\n\n",
    );
    corners(&mut out, x);
    Ok(out)
}
