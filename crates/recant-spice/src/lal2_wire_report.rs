//! The issue #17 report (`recant-s2lal --wires`): the layer values, the
//! routed-net statistics, the 2LAL mapping, `k_C`, the loaded stage time
//! constant and the energy at the #16 picks with the wires. Every number is
//! read from the committed tool outputs ([`NETS`], [`TAU`],
//! [`crate::wire::SETRC`]) or from the runs.

use std::fmt::Write as _;

use crate::lal2_wire::{self, Quantile, STAGE_FANOUT, WIRES_PER_SIGNAL};
use crate::lal2_wire_run::{CELLS, WireResults};
use crate::pex_tg::REFERENCE_CELLS;
use crate::tgate_tau;
use crate::vdd_flavor_pick as pick;
use crate::wire::{Rc, Wire};
use crate::wire_nets::{self, BUCKETS, CLOCK, DATA, Row};

/// The committed routed-net summary (`recant-baseline wires`).
pub const NETS: &str = include_str!("../tests/data/wire_nets.tsv");

/// The committed τ_stage summary (`recant-tgate --tau`).
pub const TAU: &str = include_str!("../tests/data/tgate_tau.tsv");

/// The device term's row of [`TAU`] and the 2LAL buffer's output wires
/// `(median, p90)` of `rows`: what the preset's wire term is made of.
pub fn preset_parts(
    tau: &str,
    rows: &[Row],
    rc: &Rc,
) -> Result<(tgate_tau::Row, Wire, Wire), String> {
    let all = tgate_tau::parse(tau)?;
    let r = tgate_tau::find(&all, "LVT", "TT", tgate_tau::FIT, REFERENCE_CELLS[0].0)?.clone();
    let m = lal2_wire::Mapping::of(crate::s2lal::Cell::Buffer)?;
    let w = |q| lal2_wire::stage_load(rows, &m, q, rc).map(|l| l.out);
    Ok((r, w(Quantile::Median)?, w(Quantile::P90)?))
}

/// The wire part of τ_stage `(low, high)`: the lowest on-resistance with
/// the median wire, the highest with the 90th-percentile wire, each the
/// Elmore term the wire adds with the stage's gates at its far end.
pub fn preset_wire_tau(
    r: &tgate_tau::Row,
    median: &Wire,
    p90: &Wire,
) -> Result<(f64, f64), String> {
    let gates = r.num("c_gates_f")?;
    Ok((
        median.added_tau(r.num("r_on_min_ohm")?, gates),
        p90.added_tau(r.num("r_on_max_ohm")?, gates),
    ))
}

fn layers(out: &mut String, rc: &Rc) -> Result<(), String> {
    out.push_str("| layer | R (Ω/µm) | C (fF/µm) | setRC.tcl line |\n|---|---|---|---|\n");
    for name in ["M1", "M2", "M3"] {
        let l = rc.layer(name)?;
        let ff = l.c_per_um * 1e15;
        // a value this small is the file's placeholder for a layer it does
        // not route signals on (see crate::wire)
        let c = if ff < 1e-6 {
            format!("{ff:.0e} (placeholder: not a signal layer)")
        } else {
            format!("{ff:.4}")
        };
        let _ = writeln!(out, "| {name} | {:.2} | {c} | {} |", l.r_per_um, l.line);
    }
    for name in ["V1", "V2"] {
        let v = rc.via(name)?;
        let _ = writeln!(out, "| {name} | {:.1} Ω per via | | {} |", v.r, v.line);
    }
    Ok(())
}

fn nets(out: &mut String, rows: &[Row]) -> Result<(), String> {
    out.push_str(
        "| set | fan-out | nets | length median / p90 (µm) | C median / p90 (fF) | \
R median / p90 (Ω) | C per µm (fF) | SPEF / setRC C | SPEF / setRC R |\n\
|---|---|---|---|---|---|---|---|---|\n",
    );
    let names = BUCKETS
        .iter()
        .map(|b| (DATA, b.0))
        .chain([(DATA, wire_nets::ALL), (CLOCK, wire_nets::ALL)]);
    for (set, b) in names {
        let Ok(r) = wire_nets::find(rows, set, b) else {
            continue;
        };
        let g = |c| r.num(c);
        let _ = writeln!(
            out,
            "| {set} | {b} | {} | {:.3} / {:.3} | {:.3} / {:.3} | {:.0} / {:.0} | {:.4} | {:.3} | {:.3} |",
            g("nets")?,
            g("len_med_um")?,
            g("len_p90_um")?,
            g("c_med_f")? * 1e15,
            g("c_p90_f")? * 1e15,
            g("r_med_ohm")?,
            g("r_p90_ohm")?,
            r.c_per_um()? * 1e15,
            g("c_total_f")? / g("c_setrc_f")?,
            g("r_total_ohm")? / g("r_setrc_ohm")?,
        );
    }
    Ok(())
}

/// The CMOS design's clock-network wire per data net of `rows`, farads:
/// the clock wiring one logic function carries on average.
pub fn clock_per_net(rows: &[Row]) -> Result<f64, String> {
    let c = wire_nets::find(rows, CLOCK, wire_nets::ALL)?.num("c_total_f")?;
    Ok(c / wire_nets::find(rows, DATA, wire_nets::ALL)?.num("nets")?)
}

fn mapping_and_kc(out: &mut String, x: &WireResults, rows: &[Row]) -> Result<(), String> {
    out.push_str(
        "| cell | 2LAL transistors / width (µm) | CMOS cell, transistors / width (µm) | s | rails | \
net | CMOS net C (fF) | 2LAL wire R / C each (Ω / fF) | rail share R / C (Ω / fF) | \
2LAL wire C per function (fF) | k_C | k_C with the CMOS clock share |\n\
|---|---|---|---|---|---|---|---|---|---|---|---|\n",
    );
    let clk = clock_per_net(rows)?;
    for cell in CELLS {
        for q in Quantile::ALL {
            let l = x.load(cell, q).ok_or("no stage load")?;
            let m = &l.mapping;
            let net = lal2_wire::cmos_net(rows, q)?;
            let outs = cell.outputs().len();
            let _ = writeln!(
                out,
                "| {} | {} / {:.3} | {} {} / {:.3} | {:.3} | {} | {} | {:.3} | {:.0} / {:.3} | {:.1} / {:.4} | {:.3} | {:.2} | {:.2} |",
                cell.name(),
                m.lal2_transistors,
                m.widths_um.0,
                m.cmos.0,
                m.cmos.1,
                m.widths_um.1,
                m.scale(),
                m.rails.join(" "),
                q.name(),
                net.c * 1e15,
                l.out.r,
                l.out.c * 1e15,
                l.rail.r,
                l.rail.c * 1e15,
                lal2_wire::lal2_wire_c(l, outs) * 1e15,
                lal2_wire::k_c(l, outs, net.c, 0.0),
                lal2_wire::k_c(l, outs, net.c, clk),
            );
        }
    }
    let _ = writeln!(
        out,
        "\nCMOS clock share: Baseline A's clock-network wire over its data nets, {:.3} fF per net. \
{WIRES_PER_SIGNAL} wires per 2LAL signal; nets of fan-out {STAGE_FANOUT}.",
        clk * 1e15
    );
    Ok(())
}

fn ps(x: Option<f64>) -> String {
    x.map_or("–".into(), |v| format!("{:.2}", v * 1e12))
}

fn runs(out: &mut String, x: &WireResults, wire_tau: (f64, f64)) {
    out.push_str(
        "| point | flavor / Vdd / ramp | cell | energy none / median / p90 (aJ/op) | \
energy with wires (× none) | margin used none / median / p90 | lag none / median / p90 (ps) | \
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

/// The report of `x` with the committed net summary and layer values.
pub fn render(x: &WireResults) -> Result<String, String> {
    let rows = wire_nets::parse(NETS)?;
    let rc = Rc::asap7();
    let (r, med, p90) = preset_parts(TAU, &rows, &rc)?;
    let wire_tau = preset_wire_tau(&r, &med, &p90)?;
    let mut out = String::from("### Layer values (ORFS asap7 setRC.tcl)\n\n");
    layers(&mut out, &rc)?;
    out.push_str("\n### Routed nets of Baseline A (DEF lengths, OpenRCX SPEF)\n\n");
    nets(&mut out, &rows)?;
    out.push_str("\n### 2LAL stage wires and k_C\n\n");
    mapping_and_kc(&mut out, x, &rows)?;
    out.push_str("\n### Loaded stages (TT 25 °C)\n\n");
    runs(&mut out, x, wire_tau);
    out.push_str("\n### Margin with the wires at the picks and the next supply (buffer and AND, every corner and temperature)\n\n");
    corners(&mut out, x);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layer_table_and_preset_parts() {
        let mut out = String::new();
        layers(&mut out, &Rc::asap7()).expect("layers");
        assert!(
            out.contains("| M1 | 70.42 | 1e-10 (placeholder: not a signal layer) | 1 |"),
            "{out}"
        );
        assert!(
            out.contains("| M2 | 29.71 | 0.1749 | 2 |\n| M3 | 31.29 | 0.1556 | 3 |"),
            "{out}"
        );
        assert!(out.contains("| V2 | 17.2 Ω per via | | 15 |"), "{out}");
        let rows = wire_nets::parse(NETS).expect("committed net summary");
        let (r, med, p90) = preset_parts(TAU, &rows, &Rc::asap7()).expect("parts");
        assert!(med.c < p90.c && med.r < p90.r);
        let (lo, hi) = preset_wire_tau(&r, &med, &p90).expect("wire term");
        assert!(0.0 < lo && lo < hi);
        // the clock share: Baseline A's clock wire over its data nets
        let clk = clock_per_net(&rows).expect("clock share");
        assert!(
            clk > 0.0
                && clk
                    < wire_nets::find(&rows, CLOCK, wire_nets::ALL)
                        .unwrap()
                        .num("c_total_f")
                        .unwrap()
        );
    }
}
