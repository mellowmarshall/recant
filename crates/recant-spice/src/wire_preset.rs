//! The analytic model's interconnect terms (issue #17), generated into
//! `recant-sim`'s preset by `recant-tau` ([`block`]): the wire part of
//! τ_stage and the total `k_C`.
//!
//! **τ_stage wire part** ([`wire_tau`]): the Elmore term the 2LAL buffer's
//! output wire adds, `R_on C_w + R_w (C_w/2 + C_gates)`, low = the lowest
//! on-resistance with the median wire, high = the highest with the 90th
//! percentile wire ([`crate::lal2_wire`] mapping), on the #94 LVT TT row.
//!
//! **Total k_C** ([`total`]): the switched capacitance per logical bit of
//! the data path, 2LAL over CMOS, for one logic function:
//!
//! - 2LAL: [`WIRES_PER_SIGNAL`] wires per output, each the next stage's
//!   gates, the T-gate's own output capacitance, the in-cell extracted net
//!   (the #94 row: `c_gates_f`, `c_device_f`, `c_net_f`) and its wire;
//! - CMOS: one net per output, the same function's input pin (the next
//!   cell), the cell's own output capacitance (both measured on the PEX
//!   cell, [`crate::cmos_cap`]) and its routed net.
//!
//! The clocks are left out on both sides: the 2LAL clock and helper rails
//! are the tank's load (`α_tank` of the advantage formula) and the CMOS
//! clock tree is in `α_CMOS`.

use crate::asap7::Flavor;
use crate::cmos_cap;
use crate::lal2_wire::{self, Mapping, Quantile, WIRES_PER_SIGNAL};
use crate::pex_tg::REFERENCE_CELLS;
use crate::s2lal::Cell;
use crate::tgate_tau::{self, Row as TauRow};
use crate::wire::{Rc, Wire};
use crate::wire_nets::Row;

/// The cells of the total `k_C`.
pub const CELLS: [Cell; 2] = [Cell::Buffer, Cell::And];

/// The flavor of the preset (the #94 row's).
pub const FLAVOR: Flavor = Flavor::Lvt;

/// The PEX name of the CMOS cell `base` in `flavor`.
pub fn cmos_cell(base: &str, flavor: Flavor) -> String {
    format!("{base}_ASAP7_75t_{}", flavor.suffix())
}

/// The #94 LVT TT row of the 1-fin reference TG in the τ_stage summary.
pub fn tau_row(tau: &str) -> Result<TauRow, String> {
    let all = tgate_tau::parse(tau)?;
    Ok(tgate_tau::find(&all, "LVT", "TT", tgate_tau::FIT, REFERENCE_CELLS[0].0)?.clone())
}

/// The 2LAL stage load of `cell` at `q` with the in-cell net of `r`.
pub fn load(
    cell: Cell,
    q: Quantile,
    r: &TauRow,
    rows: &[Row],
    rc: &Rc,
) -> Result<lal2_wire::StageLoad, String> {
    lal2_wire::stage_load(rows, &Mapping::of(cell)?, q, rc, r.num("c_net_f")?)
}

/// The wire part of τ_stage `(low, high)` (see the module notes), seconds.
pub fn wire_tau(r: &TauRow, rows: &[Row], rc: &Rc) -> Result<(f64, f64), String> {
    let w = |q| load(Cell::Buffer, q, r, rows, rc).map(|l| l.out);
    let gates = r.num("c_gates_f")?;
    Ok((
        w(Quantile::Median)?.added_tau(r.num("r_on_min_ohm")?, gates),
        w(Quantile::P90)?.added_tau(r.num("r_on_max_ohm")?, gates),
    ))
}

/// One function's data-path capacitance.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Total {
    /// 2LAL, farads.
    pub lal2: f64,
    /// CMOS, farads.
    pub cmos: f64,
    /// The 2LAL output wire, each.
    pub wire: Wire,
}

impl Total {
    /// The total `k_C`.
    pub fn k_c(&self) -> f64 {
        self.lal2 / self.cmos
    }
}

/// The total of `cell` at `q` (see the module notes) from the #94 row `r`,
/// the CMOS capacitance summary `caps` and the net summary `rows`.
pub fn total(
    cell: Cell,
    q: Quantile,
    r: &TauRow,
    caps: &str,
    rows: &[Row],
    rc: &Rc,
) -> Result<Total, String> {
    let l = load(cell, q, r, rows, rc)?;
    let outs = cell.outputs().len() as f64;
    let per_wire = r.num("c_gates_f")? + r.num("c_device_f")? + r.num("c_net_f")? + l.out.c;
    let (c_in, c_self) = cmos_cap::find(caps, &cmos_cell(l.mapping.cmos.0, FLAVOR))?;
    let net = lal2_wire::cmos_net(rows, q)?;
    Ok(Total {
        lal2: outs * WIRES_PER_SIGNAL as f64 * per_wire,
        cmos: outs * (c_in + c_self + net.c),
        wire: l.out,
    })
}

/// The lowest and highest total `k_C` over [`CELLS`] and both quantiles.
pub fn k_c_range(r: &TauRow, caps: &str, rows: &[Row], rc: &Rc) -> Result<(f64, f64), String> {
    let mut v = Vec::new();
    for cell in CELLS {
        for q in Quantile::ALL {
            v.push(total(cell, q, r, caps, rows, rc)?.k_c());
        }
    }
    Ok(v.iter()
        .fold((f64::INFINITY, 0.0), |(lo, hi), &k| (lo.min(k), hi.max(k))))
}

/// The generated constants (Rust source) from the τ_stage summary `tau`,
/// the net summary `nets` and the CMOS capacitance summary `caps`.
pub fn block(tau: &str, nets: &str, caps: &str) -> Result<String, String> {
    let r = tau_row(tau)?;
    let rows = crate::wire_nets::parse(nets)?;
    let rc = Rc::asap7();
    let w = |q| load(Cell::Buffer, q, &r, &rows, &rc).map(|l| l.out);
    let (med, p90) = (w(Quantile::Median)?, w(Quantile::P90)?);
    let (lo, hi) = wire_tau(&r, &rows, &rc)?;
    let (klo, khi) = k_c_range(&r, caps, &rows, &rc)?;
    Ok(format!(
        "\n/// The 2LAL stage's output wire on the median routed net: capacitance (F).\n\
         pub const WIRE_MEDIAN_F: f64 = {:?};\n\
         \n\
         /// The same wire's resistance (Ω).\n\
         pub const WIRE_MEDIAN_OHM: f64 = {:?};\n\
         \n\
         /// The 2LAL stage's output wire on the 90th-percentile routed net: capacitance (F).\n\
         pub const WIRE_P90_F: f64 = {:?};\n\
         \n\
         /// The same wire's resistance (Ω).\n\
         pub const WIRE_P90_OHM: f64 = {:?};\n\
         \n\
         /// The wire part of τ_stage at the lowest on-resistance with the median wire (s):\n\
         /// the Elmore term the wire adds, `R_on C_w + R_w (C_w / 2 + C_gates)`.\n\
         pub const TAU_STAGE_WIRE_LOW_S: f64 = {lo:?};\n\
         \n\
         /// The wire part of τ_stage at the highest on-resistance with the 90th-percentile wire (s).\n\
         pub const TAU_STAGE_WIRE_HIGH_S: f64 = {hi:?};\n\
         \n\
         /// The lowest total k_C (2LAL over CMOS data-path capacitance per logical bit:\n\
         /// gates, device, in-cell and wire) over the buffer and the AND, median and\n\
         /// 90th-percentile nets (`recant_spice::wire_preset`).\n\
         pub const K_C_TOTAL_LOW: f64 = {klo:?};\n\
         \n\
         /// The highest total k_C over the same.\n\
         pub const K_C_TOTAL_HIGH: f64 = {khi:?};\n",
        med.c, med.r, p90.c, p90.r
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lal2_wire::tests::rows;

    const TAU: &str = include_str!("../tests/data/tgate_tau.tsv");

    #[test]
    fn totals_from_their_parts() {
        let r = tau_row(TAU).expect("row");
        let rc = Rc::asap7();
        let caps = cmos_cap::tsv(
            "h",
            &[
                cmos_cap::row("BUFx2_ASAP7_75t_L", "LVT", "TT", 25.0, 0.7, (4e-16, 6e-16)),
                cmos_cap::row("AND2x2_ASAP7_75t_L", "LVT", "TT", 25.0, 0.7, (5e-16, 7e-16)),
            ],
        );
        let t = total(Cell::Buffer, Quantile::Median, &r, &caps, &rows(), &rc).expect("total");
        let g = |c| r.num(c).unwrap();
        let per_wire = g("c_gates_f") + g("c_device_f") + g("c_net_f") + t.wire.c;
        // two 2LAL wires against one CMOS net of 0.5 fF (the median)
        assert!((t.lal2 - 2.0 * per_wire).abs() < 1e-27);
        assert!((t.cmos - (4e-16 + 6e-16 + 0.5e-15)).abs() < 1e-27);
        assert!((t.k_c() - t.lal2 / t.cmos).abs() < 1e-12);
        let (lo, hi) = k_c_range(&r, &caps, &rows(), &rc).unwrap();
        assert!(lo <= t.k_c() && t.k_c() <= hi && lo < hi);
        let (wlo, whi) = wire_tau(&r, &rows(), &rc).unwrap();
        let m = load(Cell::Buffer, Quantile::Median, &r, &rows(), &rc).unwrap();
        assert!((wlo - m.out.added_tau(g("r_on_min_ohm"), g("c_gates_f"))).abs() < 1e-24);
        assert!(wlo < whi);
        let b = block(TAU, crate::lal2_wire_report::NETS, &caps).expect("block");
        assert!(
            b.contains("pub const K_C_TOTAL_LOW: f64 = ") && b.contains("TAU_STAGE_WIRE_HIGH_S")
        );
        assert!(block(TAU, crate::lal2_wire_report::NETS, "").is_err());
    }
}
