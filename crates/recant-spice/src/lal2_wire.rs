//! The 2LAL stage's wire load (issue #17): the mapping from Baseline A's
//! routed CMOS nets ([`crate::wire_nets`]) to a 2LAL stage, the bench deck
//! with π-model wires ([`wired`]), the stage time constant measured on it
//! ([`lag`]) and the wire capacitance ratio `k_C` ([`k_c`]).
//!
//! **Mapping** (the assumptions, stated once):
//!
//! 1. A 2LAL stage drives one downstream stage ([`Fanout::Buffer`]), so its
//!    nets are the routed CMOS data nets of the same fan-out
//!    ([`STAGE_FANOUT`]); the range is the median and 90th-percentile net
//!    ([`Quantile`]), each its own SPEF wire capacitance and resistance.
//! 2. A 2LAL signal is [`WIRES_PER_SIGNAL`] wires routed side by side, each
//!    as long as the CMOS net times the length scale `s`.
//! 3. Wire length scales with the linear size of the placement: `s =
//!    √(W_2LAL / W_CMOS)`, the cell widths at the same row height. A cell
//!    is `⌈N/2⌉ + `[`CELL_BREAKS`] poly columns of [`CPP_UM`] (an NMOS and a
//!    PMOS share a column of the 7.5-track row; one column at each edge),
//!    `N` its transistors: the 2LAL cell's from its netlist, the CMOS
//!    cell's ([`CMOS_CELLS`]) from the ASAP7 PEX netlist (the rule gives
//!    the LEF widths of BUFx2, AND2x2 and INVx1; checked by the real-tool
//!    tests).
//! 4. Rows by phase: a gate sits under the clock rails it uses (its
//!    netlist's clock nodes, here `φ̂` of its stage) and its helper rail
//!    `č`; each rail is a minimum-width [`RAIL_LAYER`] wire, of which one
//!    gate carries its own width ([`crate::wire::Rc`] values). The helper
//!    generator itself (one per ~10 gates, #274) is not wiring.
//!
//! **k_C** of a cell: its 2LAL wire capacitance per logic function (both
//! output wires and its rail shares) over the CMOS cell's (one output net
//! of the same statistics); [`k_c`] also takes a CMOS extra (e.g. one
//! flip-flop's share of the clock-net wire per stage).

use std::collections::BTreeSet;

use crate::clocks::{self, TICKS, Timing};
use crate::devices::{Device, Pair};
use crate::energy::Table;
use crate::lal2::{self, Family};
use crate::s2lal::Cell;
use crate::s2lal_bench::Deck;
use crate::s2lal_gates::Netlist;
#[cfg(doc)]
use crate::s2lal_load::Fanout;
use crate::s2lal_tran::col;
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

/// The CMOS cell of the same function and its transistors (PEX netlist).
pub const CMOS_CELLS: [(Cell, &str, usize); 2] = [
    (Cell::Buffer, "BUFx2_ASAP7_75t_R", 6),
    (Cell::And, "AND2x2_ASAP7_75t_R", 8),
];

/// The routed net of the range.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Quantile {
    /// The median net.
    Median,
    /// The 90th-percentile net.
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

/// The width of a cell of `transistors` (see the module notes), µm.
pub fn cell_width_um(transistors: usize) -> f64 {
    (transistors.div_ceil(2) + CELL_BREAKS) as f64 * CPP_UM
}

/// The mapping of one 2LAL cell onto its CMOS cell.
#[derive(Debug, Clone, PartialEq)]
pub struct Mapping {
    /// The cell.
    pub cell: Cell,
    /// Transistors of the 2LAL cell.
    pub lal2_transistors: usize,
    /// The CMOS cell and its transistors.
    pub cmos: (&'static str, usize),
    /// Widths `(2LAL, CMOS)`, µm.
    pub widths_um: (f64, f64),
    /// The clock and helper nodes the 2LAL cell uses.
    pub rails: Vec<String>,
}

impl Mapping {
    /// The 2LAL cell `cell` against its CMOS cell (the netlist's topology
    /// only: the devices' models do not matter here).
    pub fn of(cell: Cell) -> Result<Mapping, String> {
        let d = |model: &str| Device {
            model: model.into(),
            l: 0.0,
            nfin: 1,
        };
        let pair = Pair {
            nmos: d("nmos"),
            pmos: d("pmos"),
        };
        let &(_, name, n) = CMOS_CELLS
            .iter()
            .find(|c| c.0 == cell)
            .ok_or(format!("no CMOS cell for the {}", cell.name()))?;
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
        Ok(Mapping {
            cell,
            lal2_transistors: k,
            cmos: (name, n),
            widths_um: (cell_width_um(k), cell_width_um(n)),
            rails: rails.into_iter().collect(),
        })
    }

    /// The length scale `s` of the 2LAL wires.
    pub fn scale(&self) -> f64 {
        (self.widths_um.0 / self.widths_um.1).sqrt()
    }

    /// One rail's share at the 2LAL cell under the values `rc`.
    pub fn rail(&self, rc: &Rc) -> Result<Wire, String> {
        Ok(Wire::on(rc.layer(RAIL_LAYER)?, self.widths_um.0))
    }
}

/// The wires of one 2LAL stage.
#[derive(Debug, Clone, PartialEq)]
pub struct StageLoad {
    /// Each output wire.
    pub out: Wire,
    /// Each rail's share.
    pub rail: Wire,
    /// The mapping.
    pub mapping: Mapping,
}

/// The CMOS stage net of quantile `q` in the net summary `rows`.
pub fn cmos_net(rows: &[Row], q: Quantile) -> Result<Wire, String> {
    let (c, r) = q.of(wire_nets::find(rows, DATA, STAGE_FANOUT)?)?;
    Ok(Wire { r, c })
}

/// The stage load of `m` with the CMOS net of quantile `q` from `rows`.
pub fn stage_load(rows: &[Row], m: &Mapping, q: Quantile, rc: &Rc) -> Result<StageLoad, String> {
    let net = cmos_net(rows, q)?;
    let s = m.scale();
    Ok(StageLoad {
        out: Wire {
            r: net.r * s,
            c: net.c * s,
        },
        rail: m.rail(rc)?,
        mapping: m.clone(),
    })
}

/// The 2LAL wire capacitance of one logic function: every output wire and
/// every rail share, farads.
pub fn lal2_wire_c(l: &StageLoad, outputs: usize) -> f64 {
    (outputs * WIRES_PER_SIGNAL) as f64 * l.out.c + l.mapping.rails.len() as f64 * l.rail.c
}

/// `k_C`: [`lal2_wire_c`] over the CMOS function's wire capacitance (its
/// `outputs` nets of `c_net` each, plus `cmos_extra`).
pub fn k_c(l: &StageLoad, outputs: usize, c_net: f64, cmos_extra: f64) -> f64 {
    lal2_wire_c(l, outputs) / (outputs as f64 * c_net + cmos_extra)
}

/// The far end of the wire of output node `x`.
pub fn far(x: &str) -> String {
    format!("{x}_f")
}

/// The cell-side node of rail `x`.
fn tap(x: &str) -> String {
    format!("{x}_w")
}

/// The deck `d` of `cell` with the wires of `l`: each output load moved to
/// the far end of a π-model wire, and each rail the cell uses fed through
/// its share (the sources and the metered nodes stay where they were).
pub fn wired(d: &Deck, l: &StageLoad) -> Result<Deck, String> {
    let cell_text = d.netlist.text();
    let at = d
        .text
        .find(cell_text)
        .ok_or("the cell is not in the deck")?;
    let rails = &l.mapping.rails;
    let renamed: String = cell_text
        .lines()
        .map(|line| {
            let t: Vec<String> = line
                .split_whitespace()
                .map(|w| {
                    if rails.iter().any(|r| r == w) {
                        tap(w)
                    } else {
                        w.to_string()
                    }
                })
                .collect();
            t.join(" ") + "\n"
        })
        .collect();
    let mut wires = String::new();
    for (k, r) in rails.iter().enumerate() {
        wires += &l.rail.pi(&format!("r{k}"), r, &tap(r)).0;
    }
    let mut nodeset = Vec::new();
    let mut body = String::new();
    for line in d.text[..at]
        .lines()
        .chain(d.text[at + cell_text.len()..].lines())
    {
        let f: Vec<&str> = line.split_whitespace().collect();
        match f.as_slice() {
            [c, x, "0", v] if d.loads.contains_key(*x) && *c == format!("C{x}") => {
                let (text, nodes) = l.out.pi(x, x, &far(x));
                wires += &text;
                body += &format!("{c} {} 0 {v}\n", far(x));
                nodeset.push((x.to_string(), nodes));
            }
            [".nodeset", ..] => {
                let mut extra = Vec::new();
                for (x, nodes) in &nodeset {
                    let key = format!("v({x})=");
                    if let Some(v) = f.iter().find_map(|e| e.strip_prefix(&key)) {
                        extra.extend(nodes.iter().map(|n| format!("v({n})={v}")));
                    }
                }
                body += &format!("{line} {}\n", extra.join(" "));
            }
            _ => body += &format!("{line}\n"),
        }
    }
    if nodeset.len() != d.loads.len() {
        return Err(format!(
            "{} of {} loads wired",
            nodeset.len(),
            d.loads.len()
        ));
    }
    let mut out = d.clone();
    out.text = format!("{renamed}{wires}{body}");
    Ok(out)
}

/// The output nodes of `d` whose waveform is the stage's output: the far
/// ends when `wired`.
pub fn outputs(d: &Deck, wired: bool) -> Vec<String> {
    d.loads
        .keys()
        .map(|x| if wired { far(x) } else { x.clone() })
        .collect()
}

/// Mean delay at half swing from the stage's clock `φ̂` (its source node)
/// to each node of `outs` (crossings linearly interpolated between
/// samples), over the edges in `[t0, t1]` where the output
/// follows within one ramp, seconds; `None` without such an edge.
pub fn lag(
    tab: &Table,
    t: &Timing,
    outs: &[String],
    t0: f64,
    t1: f64,
) -> Result<Option<f64>, String> {
    let time = col(tab, "time")?;
    let half = 0.5 * t.vdd;
    let crossings = |v: &[f64]| -> Vec<(f64, bool)> {
        let mut out = Vec::new();
        for k in 1..time.len() {
            let (a, b) = (v[k - 1] - half, v[k] - half);
            if a * b < 0.0 || (b == 0.0 && a != 0.0) {
                let x = time[k - 1] + (time[k] - time[k - 1]) * a / (a - b);
                if (t0..=t1).contains(&x) {
                    out.push((x, b > a));
                }
            }
        }
        out
    };
    let clock = crossings(col(tab, &format!("v({})", clocks::hat(crate::s2lal::ACT)))?);
    let (mut sum, mut n) = (0.0, 0);
    for o in outs {
        for (x, up) in crossings(col(tab, &format!("v({o})"))?) {
            let before = clock
                .iter()
                .filter(|(c, u)| *u == up && *c <= x && x - *c < t.ramp)
                .map(|(c, _)| x - c)
                .fold(f64::INFINITY, f64::min);
            if before.is_finite() {
                sum += before;
                n += 1;
            }
        }
    }
    Ok((n > 0).then(|| sum / n as f64))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::s2lal_bench::{Setup, deck};
    use crate::s2lal_load::Fanout;

    fn pair() -> Pair {
        let d = |m: &str| Device {
            model: m.into(),
            l: 2e-8,
            nfin: 1,
        };
        Pair {
            nmos: d("nmos_lvt"),
            pmos: d("pmos_lvt"),
        }
    }

    fn rows() -> Vec<Row> {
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
    fn mapping_and_k_c() {
        // the rule gives the LEF widths of the CMOS cells
        assert!((cell_width_um(6) - 0.27).abs() < 1e-12);
        assert!((cell_width_um(8) - 0.324).abs() < 1e-12);
        assert!((cell_width_um(2) - 0.162).abs() < 1e-12);
        let m = Mapping::of(Cell::Buffer).expect("mapping");
        assert_eq!(m.cmos, ("BUFx2_ASAP7_75t_R", 6));
        assert_eq!(m.rails, ["cl1", "ph1"]);
        let w = cell_width_um(m.lal2_transistors);
        assert!((m.scale() - (w / 0.27).sqrt()).abs() < 1e-12);
        assert!(Mapping::of(Cell::Latch).is_err());
        let rc = Rc::asap7();
        let l = stage_load(&rows(), &m, Quantile::Median, &rc).expect("load");
        // median of 0.1 … 1.0 fF is 0.5 fF
        assert!((l.out.c - 0.5e-15 * m.scale()).abs() < 1e-27);
        assert!((l.out.r - 250.0 * m.scale()).abs() < 1e-9);
        assert!((l.rail.c - w * rc.layer("M2").unwrap().c_per_um).abs() < 1e-27);
        // two output wires and two rail shares over one CMOS net
        let want = (2.0 * l.out.c + 2.0 * l.rail.c) / 0.5e-15;
        assert!((k_c(&l, 1, 0.5e-15, 0.0) - want).abs() < 1e-12);
        let with_clock = (2.0 * l.out.c + 2.0 * l.rail.c) / 0.8e-15;
        assert!((k_c(&l, 1, 0.5e-15, 0.3e-15) - with_clock).abs() < 1e-12);
        let p90 = stage_load(&rows(), &m, Quantile::P90, &rc).unwrap();
        assert!((p90.out.c - 0.9e-15 * m.scale()).abs() < 1e-27);
    }

    #[test]
    fn wired_deck() {
        let s = Setup {
            pair: pair(),
            temp: 25.0,
            gate_cap: 1e-16,
            fanout: Fanout::Buffer,
            family: Family::Lal2,
        };
        let t = Timing::new(0.7, 1e-9);
        let d = deck(&s, Cell::Buffer, &t, false, false);
        let m = Mapping::of(Cell::Buffer).unwrap();
        let l = stage_load(&rows(), &m, Quantile::P90, &Rc::asap7()).unwrap();
        let w = wired(&d, &l).expect("wired");
        let text = &w.text;
        assert!(text.contains("Cq0h q0h_f 0 3e-16\n") && text.contains("Cq1h q1h_f 0 3e-16\n"));
        assert!(!text.contains("Cq0h q0h 0"));
        assert!(text.contains("Rwq0h_0 q0h q0h_f_p1 "));
        assert!(text.contains("Rwr1_0 ph1 ph1_w_p1 ") && text.contains("Rwr0_3 cl1_w_p3 cl1_w "));
        assert!(text.contains("Vph1 ph1 0 PWL("));
        // the cell taps the rails only through their shares
        let cell: Vec<&str> = text.lines().take_while(|l| !l.starts_with("Rw")).collect();
        assert!(cell.iter().any(|l| l.contains(" ph1_w ")));
        assert!(
            !cell
                .iter()
                .any(|l| l.split_whitespace().any(|x| x == "ph1" || x == "cl1"))
        );
        assert!(text.contains("v(q0h_f)=0"));
        assert_eq!(outputs(&w, true), ["q0h_f", "q1h_f"]);
        let mut broken = d.clone();
        broken.text = broken.text.replace("Cq1h q1h 0", "Cq1h q1h 1");
        assert!(wired(&broken, &l).is_err());
    }
}
