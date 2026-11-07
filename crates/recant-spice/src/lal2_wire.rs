//! The 2LAL stage's wire load (issue #17): the mapping from Baseline A's
//! routed CMOS nets ([`crate::wire_nets`]) to a 2LAL stage and the wire
//! capacitance ratio `k_C,wire` ([`k_c_wire`]); the bench deck with the
//! wires is [`crate::lal2_wire_deck`], the total `k_C` [`crate::kc_total`].
//!
//! **Mapping** (the assumptions, stated once):
//!
//! 1. A 2LAL stage drives one downstream stage ([`Fanout::Buffer`]), so its
//!    nets are the routed CMOS data nets of the same fan-out
//!    ([`STAGE_FANOUT`]); the range is the median and 90th-percentile net
//!    ([`Quantile`]), each its own SPEF wire capacitance and resistance.
//!    The margin applies to the worst stage, not to these: the routed data
//!    nets reach a 90th percentile of 8.2 µm over all fan-outs and a median
//!    of 47 µm at fan-out 9 or more (the net summary).
//! 2. A 2LAL signal is [`WIRES_PER_SIGNAL`] wires routed side by side, each
//!    as long as the CMOS net times the length scale `s`.
//! 3. Wire length scales with the linear size of the placement: `s =
//!    √(W_2LAL / W_CMOS)`, the cell widths at the same row height. The rule
//!    `⌈N/2⌉ + `[`CELL_BREAKS`] poly columns of [`CPP_UM`] (`N` the
//!    transistors; an NMOS and a PMOS share a column) gives the LEF widths
//!    of the CMOS cells ([`CMOS_CELLS`], checked by the real-tool tests) but
//!    is a LOWER bound: it matches 129 of the 208 RVT cells and every miss
//!    is narrower than the LEF, worst for the T-gate and wide-stack cells
//!    ([`WIDE_CELLS`]). The 2LAL cell (a T-gate cell) takes the rule's
//!    width times the range of those cells' LEF-over-rule factors: the low
//!    factor with the median net, the high with the 90th percentile
//!    ([`Mapping::scale`]).
//! 4. Rows by phase: a gate sits under the clock rails it uses (its
//!    netlist's clock nodes, here `φ̂` of its stage) and its helper rail
//!    `č`; each rail is a minimum-width [`RAIL_LAYER`] wire, of which one
//!    gate carries its own width ([`crate::wire::Rc`] values). The helper
//!    generator (one per ~10 gates, #274) and the 8 phase trunks that feed
//!    the rows are not counted (the CMOS clock share of [`crate::kc_total`]
//!    does include its whole clock tree).
//! 5. Coupling counts once (Miller factor 1), as in the SPEF total. About
//!    half of the routed wire capacitance is coupling (the net summary's
//!    `c_coupling_f`); between the two wires of one signal (one rests while
//!    the other pulses) and to quiet neighbours 1 is right, but a neighbour
//!    on another phase moving opposite can double its part, so the wire C is
//!    up to `1 + coupling share` (about 1.5) times the value used.
//!
//! **k_C,wire** of a cell: its 2LAL wire capacitance per logic function
//! (both output wires and its rail shares) over the CMOS cell's (one output
//! net of the same statistics); [`k_c_wire`] also takes a CMOS extra (the
//! CMOS design's clock wire per data net).

use std::collections::BTreeSet;

use crate::clocks::{self, TICKS};
use crate::devices::{Device, Pair};
use crate::lal2::{self, Family};
use crate::s2lal::Cell;
use crate::s2lal_gates::Netlist;
#[cfg(doc)]
use crate::s2lal_load::Fanout;
use crate::wire::{Rc, Wire};
use crate::wire_nets::{self, DATA, Row};

/// Wires per 2LAL signal (Q2LAL: one per symbol).
pub const WIRES_PER_SIGNAL: usize = 2;

/// ASAP7 contacted poly pitch, µm (the `asap7sc7p5t` site width).
pub const CPP_UM: f64 = 0.054;

/// Extra poly columns of a cell (one at each edge).
pub const CELL_BREAKS: usize = 2;

/// The layer of the clock and helper rails.
pub const RAIL_LAYER: &str = "M2";

/// The fan-out bucket of a 2LAL stage's nets.
pub const STAGE_FANOUT: &str = "1";

/// The CMOS cell of the same function (base name, without the flavor
/// suffix) and its transistors (PEX netlist).
pub const CMOS_CELLS: [(Cell, &str, usize); 2] =
    [(Cell::Buffer, "BUFx2", 6), (Cell::And, "AND2x2", 8)];

/// The cell whose output wire the cells without a CMOS cell of their own
/// take ([`Mapping::like`]): the AND, the longer of the two mapped stage
/// wires (issue #20).
pub const WIRE_LIKE: Cell = Cell::And;

/// The cells the width rule misses most (the T-gate flip-flop and latch,
/// the 5-input AND): base name, transistors (PEX) and LEF width (µm), RVT.
pub const WIDE_CELLS: [(&str, usize, f64); 3] = [
    ("DFFHQNx1", 24, 1.08),
    ("DHLx1", 16, 0.81),
    ("AND5x2", 19, 1.08),
];

/// The routed net of the range.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Quantile {
    /// The median net (with the low width factor).
    Median,
    /// The 90th-percentile net (with the high width factor).
    P90,
}

impl Quantile {
    /// Both, median first.
    pub const ALL: [Quantile; 2] = [Quantile::Median, Quantile::P90];

    /// Short name.
    pub fn name(self) -> &'static str {
        match self {
            Quantile::Median => "median",
            Quantile::P90 => "p90",
        }
    }

    /// The net's `(capacitance, resistance)` in `row`, farads and ohms.
    pub fn of(self, row: &Row) -> Result<(f64, f64), String> {
        let (c, r) = match self {
            Quantile::Median => ("c_med_f", "r_med_ohm"),
            Quantile::P90 => ("c_p90_f", "r_p90_ohm"),
        };
        Ok((row.num(c)?, row.num(r)?))
    }
}

/// The width of a cell of `transistors` by the rule (a lower bound; see
/// the module notes), µm.
pub fn cell_width_um(transistors: usize) -> f64 {
    (transistors.div_ceil(2) + CELL_BREAKS) as f64 * CPP_UM
}

/// The lowest and highest LEF-over-rule width factor of [`WIDE_CELLS`].
pub fn width_factors() -> (f64, f64) {
    WIDE_CELLS
        .iter()
        .map(|&(_, n, w)| w / cell_width_um(n))
        .fold((f64::INFINITY, 0.0), |(lo, hi), f| (lo.min(f), hi.max(f)))
}

/// The mapping of one 2LAL cell onto its CMOS cell.
#[derive(Debug, Clone, PartialEq)]
pub struct Mapping {
    /// The cell.
    pub cell: Cell,
    /// Transistors of the 2LAL cell.
    pub lal2_transistors: usize,
    /// The CMOS cell (base name) and its transistors.
    pub cmos: (&'static str, usize),
    /// Rule widths `(2LAL, CMOS)`, µm.
    pub widths_um: (f64, f64),
    /// The clock and helper nodes the 2LAL cell uses.
    pub rails: Vec<String>,
}

impl Mapping {
    /// The 2LAL cell `cell` against its CMOS cell (the netlist's topology
    /// only: the devices' models do not matter here).
    pub fn of(cell: Cell) -> Result<Mapping, String> {
        let &(_, name, n) = CMOS_CELLS
            .iter()
            .find(|c| c.0 == cell)
            .ok_or(format!("no CMOS cell for the {}", cell.name()))?;
        Ok(Mapping::topology(cell, (name, n)))
    }

    /// The 2LAL cell `cell` (its own transistors, width and rails) against
    /// the CMOS cell of `like` ([`CMOS_CELLS`]): for the cells without a
    /// CMOS cell of the same function (the latch pair and the CSWAP, issue
    /// #20), whose output wire is `like`'s ([`WIRE_LIKE`]).
    pub fn like(cell: Cell, like: Cell) -> Result<Mapping, String> {
        Ok(Mapping::topology(cell, Mapping::of(like)?.cmos))
    }

    fn topology(cell: Cell, (name, n): (&'static str, usize)) -> Mapping {
        let d = |model: &str| Device {
            model: model.into(),
            l: 0.0,
            nfin: 1,
        };
        let pair = Pair {
            nmos: d("nmos"),
            pmos: d("pmos"),
        };
        let mut net = Netlist::new(&pair, false).of_family(Family::Lal2);
        cell.build(&mut net);
        let rail_names: Vec<String> = (0..TICKS)
            .flat_map(|i| [clocks::hat(i), lal2::clamp(i)])
            .collect();
        let rails: BTreeSet<String> = net
            .devices()
            .iter()
            .flatten()
            .filter(|x| rail_names.contains(x))
            .cloned()
            .collect();
        let k = net.transistors();
        Mapping {
            cell,
            lal2_transistors: k,
            cmos: (name, n),
            widths_um: (cell_width_um(k), cell_width_um(n)),
            rails: rails.into_iter().collect(),
        }
    }

    /// The width factor of the 2LAL cell with quantile `q`.
    pub fn factor(q: Quantile) -> f64 {
        let (lo, hi) = width_factors();
        match q {
            Quantile::Median => lo,
            Quantile::P90 => hi,
        }
    }

    /// The 2LAL cell's width with quantile `q`, µm.
    pub fn width_um(&self, q: Quantile) -> f64 {
        self.widths_um.0 * Mapping::factor(q)
    }

    /// The length scale `s` by the rule widths alone (a lower bound).
    pub fn rule_scale(&self) -> f64 {
        (self.widths_um.0 / self.widths_um.1).sqrt()
    }

    /// The length scale `s` of the 2LAL wires with quantile `q`.
    pub fn scale(&self, q: Quantile) -> f64 {
        (self.width_um(q) / self.widths_um.1).sqrt()
    }

    /// One rail's share at the 2LAL cell with quantile `q` under `rc`.
    pub fn rail(&self, rc: &Rc, q: Quantile) -> Result<Wire, String> {
        Ok(rail_wire(rc.layer(RAIL_LAYER)?, self.lal2_transistors, q))
    }
}

/// One rail's share at a 2LAL cell of `transistors` with quantile `q` on
/// `layer` (the rail runs the cell's width: the rule width times the
/// quantile's factor).
pub fn rail_wire(layer: &crate::wire::Layer, transistors: usize, q: Quantile) -> Wire {
    Wire::on(layer, cell_width_um(transistors) * Mapping::factor(q))
}

/// The wires of one 2LAL stage.
#[derive(Debug, Clone, PartialEq)]
pub struct StageLoad {
    /// Each output wire.
    pub out: Wire,
    /// Each rail's share.
    pub rail: Wire,
    /// The extracted in-cell capacitance at each output, farads (at the
    /// near end of its wire).
    pub cell_c: f64,
    /// The quantile.
    pub q: Quantile,
    /// The mapping.
    pub mapping: Mapping,
}

/// The CMOS stage net of quantile `q` in the net summary `rows`.
pub fn cmos_net(rows: &[Row], q: Quantile) -> Result<Wire, String> {
    let (c, r) = q.of(wire_nets::find(rows, DATA, STAGE_FANOUT)?)?;
    Ok(Wire { r, c })
}

/// The stage load of `m` with the CMOS net of quantile `q` from `rows`
/// and the in-cell capacitance `cell_c` at each output.
pub fn stage_load(
    rows: &[Row],
    m: &Mapping,
    q: Quantile,
    rc: &Rc,
    cell_c: f64,
) -> Result<StageLoad, String> {
    let net = cmos_net(rows, q)?;
    let s = m.scale(q);
    Ok(StageLoad {
        out: Wire {
            r: net.r * s,
            c: net.c * s,
        },
        rail: m.rail(rc, q)?,
        cell_c,
        q,
        mapping: m.clone(),
    })
}

/// The 2LAL wire capacitance of one logic function: every output wire and
/// every rail share, farads.
pub fn lal2_wire_c(l: &StageLoad, outputs: usize) -> f64 {
    (outputs * WIRES_PER_SIGNAL) as f64 * l.out.c + l.mapping.rails.len() as f64 * l.rail.c
}

/// `k_C,wire`: [`lal2_wire_c`] over the CMOS function's wire capacitance
/// (its `outputs` nets of `c_net` each, plus `cmos_extra`).
pub fn k_c_wire(l: &StageLoad, outputs: usize, c_net: f64, cmos_extra: f64) -> f64 {
    lal2_wire_c(l, outputs) / (outputs as f64 * c_net + cmos_extra)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A net summary of ten fan-out-1 nets of 0.1 … 1.0 fF and 50 … 500 Ω.
    pub(crate) fn rows() -> Vec<Row> {
        let nets: Vec<wire_nets::Net> = (1..=10)
            .map(|k| wire_nets::Net {
                loads: 1,
                len_um: k as f64,
                c: k as f64 * 0.1e-15,
                r: k as f64 * 50.0,
                ..Default::default()
            })
            .collect();
        wire_nets::rows(DATA, &nets)
    }

    #[test]
    fn mapping_and_k_c_wire() {
        // the rule gives the LEF widths of the CMOS cells
        assert!((cell_width_um(6) - 0.27).abs() < 1e-12);
        assert!((cell_width_um(8) - 0.324).abs() < 1e-12);
        assert!((cell_width_um(2) - 0.162).abs() < 1e-12);
        // DFFHQNx1 1.08/0.756, AND5x2 1.08/0.648
        let (lo, hi) = width_factors();
        assert!((lo - 1.08 / 0.756).abs() < 1e-12 && (hi - 1.08 / 0.648).abs() < 1e-12);
        let m = Mapping::of(Cell::Buffer).expect("mapping");
        assert_eq!(m.cmos, ("BUFx2", 6));
        assert_eq!(m.rails, ["cl1", "ph1"]);
        let w = cell_width_um(m.lal2_transistors);
        assert!((m.rule_scale() - (w / 0.27).sqrt()).abs() < 1e-12);
        assert!((m.scale(Quantile::P90) - (w * hi / 0.27).sqrt()).abs() < 1e-12);
        assert!(m.rule_scale() < m.scale(Quantile::Median));
        assert!(Mapping::of(Cell::Latch).is_err());
        let latch = Mapping::like(Cell::Latch, WIRE_LIKE).expect("latch");
        assert_eq!(latch.cmos, ("AND2x2", 8));
        assert_eq!(latch.rails, ["cl1", "cl3", "ph0", "ph1", "ph3", "ph4"]);
        assert!(latch.lal2_transistors > m.lal2_transistors);
        let rc = Rc::asap7();
        let l = stage_load(&rows(), &m, Quantile::Median, &rc, 4e-16).expect("load");
        let s = m.scale(Quantile::Median);
        // median of 0.1 … 1.0 fF is 0.5 fF
        assert!((l.out.c - 0.5e-15 * s).abs() < 1e-27);
        assert!((l.out.r - 250.0 * s).abs() < 1e-9);
        let m2 = rc.layer("M2").unwrap().c_per_um;
        assert!((l.rail.c - w * lo * m2).abs() < 1e-27);
        // two output wires and two rail shares over one CMOS net
        let want = (2.0 * l.out.c + 2.0 * l.rail.c) / 0.5e-15;
        assert!((k_c_wire(&l, 1, 0.5e-15, 0.0) - want).abs() < 1e-12);
        let with_clock = (2.0 * l.out.c + 2.0 * l.rail.c) / 0.8e-15;
        assert!((k_c_wire(&l, 1, 0.5e-15, 0.3e-15) - with_clock).abs() < 1e-12);
        let p90 = stage_load(&rows(), &m, Quantile::P90, &rc, 0.0).unwrap();
        assert!((p90.out.c - 0.9e-15 * m.scale(Quantile::P90)).abs() < 1e-27);
    }
}
