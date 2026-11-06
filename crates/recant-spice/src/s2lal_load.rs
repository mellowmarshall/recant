//! Output load model of the S2LAL benches (issue #88).
//!
//! Every output rail is loaded by ideal capacitors to ground, a whole
//! number of 1-fin device gates. A 1-fin gate is the ASAP7 INVx1 input pin
//! capacitance (Liberty, the flavor's TT file) divided by the fins of its
//! two devices: `C_gate = C_pin / (2 nfin_INVx1)`. Wire capacitance is not
//! included (#17). Two fan-outs ([`Fanout`]):
//!
//! - [`Fanout::Buffer`]: one downstream buffer of the same family,
//!   [`BUFFER_GATES`] gates on every rail (an S2LAL input rail drives the
//!   NMOS or PMOS of both T-gates and one hold device; a 2LAL input wire
//!   drives its own pass NMOS, the other wire's pass PMOS and the other
//!   wire's clamp; issue #269).
//! - [`Fanout::Own`]: the cell's own input load, the cost when it drives an
//!   identical cell: each output rail carries as many gates as the matching
//!   input rail of the same cell ([`input_gates`]); for the AND and OR the
//!   larger of the two inputs, for the CSWAP `C' → C`, `A' → A`, `B' → B`,
//!   and for the latch the sum of its two inputs (in the Fig. 6 pipeline
//!   `S_i` feeds the next forward stage and the previous reverse stage).

use std::collections::BTreeMap;
use std::path::Path;

use crate::asap7::Flavor;
use crate::devices::Pair;
use crate::lal2::Family;
use crate::liberty;
use crate::s2lal::Cell;
use crate::s2lal_gates::{Netlist, Rails};

/// Gates on every output rail with [`Fanout::Buffer`].
pub const BUFFER_GATES: usize = 3;

/// Which load the outputs drive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fanout {
    /// One downstream buffer: [`BUFFER_GATES`] on every rail.
    Buffer,
    /// The cell's own input load (see the module notes).
    Own,
}

impl Fanout {
    /// Short name.
    pub fn name(self) -> &'static str {
        match self {
            Fanout::Buffer => "buffer load",
            Fanout::Own => "own load",
        }
    }
}

/// The 1-fin gate capacitance (F) for `flavor` from the INVx1 pin
/// capacitance in the tools directory `t`, for INVx1 devices of `nfin` fins.
pub fn gate_cap(t: &Path, flavor: Flavor, nfin: u32) -> Result<f64, String> {
    let path = t.join(format!(
        "asap7-lib/asap7sc7p5t_INVBUF_{}_TT_nldm_220122.lib",
        flavor.lib()
    ));
    let lib = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    gate_cap_from_lib(&lib, flavor, nfin)
}

/// [`gate_cap`] from the Liberty text `lib`.
pub fn gate_cap_from_lib(lib: &str, flavor: Flavor, nfin: u32) -> Result<f64, String> {
    if !lib.contains("capacitive_load_unit (1,ff);") {
        return Err("the Liberty capacitance unit is not 1 fF".into());
    }
    let name = format!("INVx1_ASAP7_75t_{}", flavor.suffix());
    let c: f64 = liberty::pin_capacitance(lib, &name, "A")
        .ok_or(format!("no pin A capacitance of {name}"))?
        .parse()
        .map_err(|e| format!("{name} pin capacitance: {e}"))?;
    Ok(c * 1e-15 / (2.0 * nfin as f64))
}

/// The number of device gates on each input rail of `cell` in `fam` (every
/// rail of every input, including those with no gate).
pub fn input_gates(fam: Family, cell: Cell, pair: &Pair) -> BTreeMap<String, usize> {
    let mut n = Netlist::new(pair, false).of_family(fam);
    cell.build(&mut n);
    let mut out = BTreeMap::new();
    for inp in cell.inputs() {
        for l in 0..2 {
            for (x, _) in fam.wires(inp.name, l) {
                let k = n.devices().iter().filter(|d| d[1] == x).count();
                out.insert(x, k);
            }
        }
    }
    out
}

/// The inputs of the next identical cell that output `o` drives, and
/// whether their loads add (else the larger counts).
fn feeds(cell: Cell, o: &str) -> (&'static [&'static str], bool) {
    match (cell, o) {
        (Cell::Latch, _) => (&["a", "r"], true),
        (Cell::And | Cell::Or, _) => (&["a", "b"], false),
        (Cell::Cswap, "co") => (&["c"], false),
        (Cell::Cswap, "ao") => (&["a"], false),
        (Cell::Cswap, _) => (&["b"], false),
        _ => (&["a"], false),
    }
}

/// The load capacitance (F) of every output rail of `cell` in `fam`.
pub fn rail_loads(
    fam: Family,
    cell: Cell,
    pair: &Pair,
    gate_cap: f64,
    f: Fanout,
) -> BTreeMap<String, f64> {
    let counts = input_gates(fam, cell, pair);
    let mut out = BTreeMap::new();
    for o in cell.outputs() {
        for l in 0..2u8 {
            for (x, hat) in fam.wires(o, l) {
                let gates = match f {
                    Fanout::Buffer => BUFFER_GATES,
                    Fanout::Own => {
                        let (ins, sum) = feeds(cell, o);
                        let k = ins.iter().map(|i| {
                            let ri = Rails::of(i, l);
                            counts[if hat { &ri.hat } else { &ri.cup }]
                        });
                        if sum { k.sum() } else { k.max().unwrap_or(0) }
                    }
                };
                out.insert(x, gates as f64 * gate_cap);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::devices::Device;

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

    #[test]
    fn gate_cap_from_the_recorded_liberty() {
        // the recorded LVT TT Liberty excerpt: INVx1 pin A is 0.643178 fF
        let lib = include_str!("../tests/data/invx1_lvt_tt.lib");
        let c = gate_cap_from_lib(lib, Flavor::Lvt, 3).expect("cap");
        assert!((c - 0.643178e-15 / 6.0).abs() < 1e-24);
        assert!(gate_cap_from_lib(lib, Flavor::Slvt, 3).is_err());
        assert!(
            gate_cap_from_lib("", Flavor::Lvt, 3)
                .unwrap_err()
                .contains("unit")
        );
    }

    #[test]
    fn gate_counts_and_loads() {
        let g = input_gates(Family::S2lal, Cell::Buffer, &pair());
        assert!(g.values().all(|&k| k == 3), "{g:?}");
        // 2LAL: the same 3 gates per input wire, half the wires
        let g2 = input_gates(Family::Lal2, Cell::Buffer, &pair());
        assert!(
            g2.len() == 2 && g2.values().all(|&k| k == BUFFER_GATES),
            "{g2:?}"
        );
        let l2 = rail_loads(Family::Lal2, Cell::And, &pair(), 1.0, Fanout::Own);
        assert_eq!(l2.len(), 2);
        // AND^1 = and2(A^1, B^1): Â^1 drives TG(A) on both sides plus two
        // PMOS (hold and tie) = 4
        let g = input_gates(Family::S2lal, Cell::And, &pair());
        // and AND^0 = or2(A^0, B^0): B̂^0 drives two T-gates from the clock
        // side, the T-gate of the hold node, the PMOS hold and the active-low
        // T-gate = 5
        assert_eq!(
            (g["a1h"], g["a1c"], g["b1h"], g["a0h"], g["b0h"]),
            (4, 4, 3, 3, 5)
        );
        let g = input_gates(Family::S2lal, Cell::Cswap, &pair());
        assert!(g["c0h"] > 20 && g["a1h"] < 10, "{g:?}");
        let own = rail_loads(Family::S2lal, Cell::And, &pair(), 1.0, Fanout::Own);
        assert_eq!((own["q1h"], own["q0h"]), (4.0, 5.0));
        let latch = rail_loads(Family::S2lal, Cell::Latch, &pair(), 1.0, Fanout::Own);
        assert_eq!(latch["q0h"], 6.0);
        let buf = rail_loads(Family::S2lal, Cell::Cswap, &pair(), 2.0, Fanout::Buffer);
        assert_eq!(buf.len(), 12);
        assert!(buf.values().all(|&c| c == 6.0));
        let cs = rail_loads(Family::S2lal, Cell::Cswap, &pair(), 1.0, Fanout::Own);
        assert_eq!(cs["co1h"], g["c1h"] as f64);
    }
}
