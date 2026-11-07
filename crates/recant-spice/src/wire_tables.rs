//! The run-free tables of the issue #17 report: the layer values, the
//! routed-net statistics, the 2LAL wire mapping with `k_C,wire`, and the
//! total `k_C` ([`crate::wire_preset`]). Every number is read from the
//! committed tool outputs ([`crate::wire::SETRC`], the net, τ_stage and
//! CMOS capacitance summaries).

use std::fmt::Write as _;

use crate::lal2_wire::{self, Quantile, STAGE_FANOUT, WIRES_PER_SIGNAL, width_factors};
use crate::tgate_tau::Row as TauRow;
use crate::wire::Rc;
use crate::wire_nets::{self, BUCKETS, CLOCK, DATA, Row};
use crate::wire_preset::{self, CELLS, FLAVOR, cmos_cell};

/// The layer table: M1–M3 and V1–V2 with their `setRC.tcl` lines.
pub fn layers(out: &mut String, rc: &Rc) -> Result<(), String> {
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

/// The coupling share of the wire capacitance of the data nets.
pub fn coupling_share(rows: &[Row]) -> Result<f64, String> {
    let r = wire_nets::find(rows, DATA, wire_nets::ALL)?;
    Ok(r.num("c_coupling_f")? / r.num("c_total_f")?)
}

/// The net table: every data bucket, all data nets and the clock nets.
pub fn nets(out: &mut String, rows: &[Row]) -> Result<(), String> {
    out.push_str(
        "| set | fan-out | nets | length median / p90 (µm) | C median / p90 (fF) | \
R median / p90 (Ω) | C per µm (fF) | coupling share | SPEF / setRC C | SPEF / setRC R |\n\
|---|---|---|---|---|---|---|---|---|---|\n",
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
            "| {set} | {b} | {} | {:.3} / {:.3} | {:.3} / {:.3} | {:.0} / {:.0} | {:.4} | {:.3} | {:.3} | {:.3} |",
            g("nets")?,
            g("len_med_um")?,
            g("len_p90_um")?,
            g("c_med_f")? * 1e15,
            g("c_p90_f")? * 1e15,
            g("r_med_ohm")?,
            g("r_p90_ohm")?,
            r.c_per_um()? * 1e15,
            g("c_coupling_f")? / g("c_total_f")?,
            g("c_total_f")? / g("c_setrc_f")?,
            g("r_total_ohm")? / g("r_setrc_ohm")?,
        );
    }
    Ok(())
}

/// The CMOS design's clock-network wire per data net of `rows`, farads:
/// the clock wiring one logic function carries on average (the whole
/// clock tree, trunks included; the 2LAL side counts no rail trunks).
pub fn clock_per_net(rows: &[Row]) -> Result<f64, String> {
    let c = wire_nets::find(rows, CLOCK, wire_nets::ALL)?.num("c_total_f")?;
    Ok(c / wire_nets::find(rows, DATA, wire_nets::ALL)?.num("nets")?)
}

/// The mapping and `k_C,wire` table.
pub fn wire_kc(out: &mut String, r: &TauRow, rows: &[Row], rc: &Rc) -> Result<(), String> {
    out.push_str(
        "| cell | 2LAL transistors / rule width (µm) | CMOS cell, transistors / width (µm) | \
s rule (lower bound) / used | rails | net | CMOS net C (fF) | 2LAL wire R / C each (Ω / fF) | \
rail share R / C (Ω / fF) | 2LAL wire C per function (fF) | k_C,wire | k_C,wire with the CMOS clock share |\n\
|---|---|---|---|---|---|---|---|---|---|---|---|\n",
    );
    let clk = clock_per_net(rows)?;
    for cell in CELLS {
        for q in Quantile::ALL {
            let l = wire_preset::load(cell, q, r, rows, rc)?;
            let m = &l.mapping;
            let net = lal2_wire::cmos_net(rows, q)?;
            let outs = cell.outputs().len();
            let _ = writeln!(
                out,
                "| {} | {} / {:.3} | {} {} / {:.3} | {:.3} / {:.3} | {} | {} | {:.3} | {:.0} / {:.3} | {:.1} / {:.4} | {:.3} | {:.2} | {:.2} |",
                cell.name(),
                m.lal2_transistors,
                m.widths_um.0,
                m.cmos.0,
                m.cmos.1,
                m.widths_um.1,
                m.rule_scale(),
                m.scale(q),
                m.rails.join(" "),
                q.name(),
                net.c * 1e15,
                l.out.r,
                l.out.c * 1e15,
                l.rail.r,
                l.rail.c * 1e15,
                lal2_wire::lal2_wire_c(&l, outs) * 1e15,
                lal2_wire::k_c_wire(&l, outs, net.c, 0.0),
                lal2_wire::k_c_wire(&l, outs, net.c, clk),
            );
        }
    }
    let (flo, fhi) = width_factors();
    let share = coupling_share(rows)?;
    let _ = writeln!(
        out,
        "\nWidth: the rule times the LEF-over-rule factor of the T-gate and wide-stack cells, \
{flo:.3} with the median net and {fhi:.3} with the 90th percentile. CMOS clock share: Baseline A's \
clock-network wire over its data nets, {:.3} fF per net (the whole tree; the 2LAL rails count no \
phase trunks). {WIRES_PER_SIGNAL} wires per 2LAL signal; nets of fan-out {STAGE_FANOUT}. Coupling is \
{:.0}% of the data nets' wire C and counts once; a neighbour on another phase moving opposite \
doubles its part, so the wire C is up to {:.2}× the value used.",
        clk * 1e15,
        100.0 * share,
        1.0 + share
    );
    Ok(())
}

/// The total `k_C` table.
pub fn total_kc(
    out: &mut String,
    r: &TauRow,
    caps: &str,
    rows: &[Row],
    rc: &Rc,
) -> Result<(), String> {
    let g = |c| r.num(c).map(|v| v * 1e15);
    let _ = writeln!(
        out,
        "| cell | net | 2LAL per wire: gates / device / in-cell / wire (fF) | 2LAL per function (fF) | \
CMOS cell ({}): input / own output (fF) | CMOS net (fF) | CMOS per function (fF) | total k_C |\n\
|---|---|---|---|---|---|---|---|",
        FLAVOR.lib()
    );
    for cell in CELLS {
        for q in Quantile::ALL {
            let t = wire_preset::total(cell, q, r, caps, rows, rc)?;
            let name = cmos_cell(lal2_wire::Mapping::of(cell)?.cmos.0, FLAVOR);
            let (c_in, c_self) = crate::cmos_cap::find(caps, &name)?;
            let net = lal2_wire::cmos_net(rows, q)?;
            let _ = writeln!(
                out,
                "| {} | {} | {:.3} / {:.3} / {:.3} / {:.3} | {:.3} | {name}: {:.3} / {:.3} | {:.3} | {:.3} | {:.2} |",
                cell.name(),
                q.name(),
                g("c_gates_f")?,
                g("c_device_f")?,
                g("c_net_f")?,
                t.wire.c * 1e15,
                t.lal2 * 1e15,
                c_in * 1e15,
                c_self * 1e15,
                net.c * 1e15,
                t.cmos * 1e15,
                t.k_c(),
            );
        }
    }
    let (lo, hi) = wire_preset::k_c_range(r, caps, rows, rc)?;
    let _ = writeln!(
        out,
        "\nGenerated into recant-sim: k_C {lo:.2}–{hi:.2} (data path; the clocks are α_tank and α_CMOS)."
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layer_table_clock_share_and_coupling() {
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
        let rows = wire_nets::parse(crate::lal2_wire_report::NETS).expect("net summary");
        // the clock wire over the number of data nets (not their loads)
        let clock = wire_nets::find(&rows, CLOCK, wire_nets::ALL).unwrap();
        let data = wire_nets::find(&rows, DATA, wire_nets::ALL).unwrap();
        let want = clock.num("c_total_f").unwrap() / data.num("nets").unwrap();
        assert_eq!(clock_per_net(&rows).unwrap(), want);
        assert_ne!(data.num("nets").unwrap(), data.num("loads").unwrap());
        let share = coupling_share(&rows).unwrap();
        assert!(0.0 < share && share < 1.0);
    }
}
