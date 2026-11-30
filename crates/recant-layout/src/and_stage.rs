//! The placed latch-pair stage cell of a 2-input [`Op`] (issue #1013, #39
//! slice 3): the devices [`lal2_chain_stage::emit`] adds for one stage of
//! level [`ACT`], so the cell is the chain's own stage transistor for
//! transistor. For [`Op::And`] that is the forward gate on `φ_1` (the AND
//! of the 1 wires and the OR of the 0 wires, Figs. 8–9), the reverse gate
//! of the same function on `φ_3`, and the four enable T-gates on `φ_0`
//! and `φ_4`: 46 FETs, against the latch's 24 ([`Cell::Latch`]).
//!
//! **Ports.** The forward inputs are `a` and `b`, the reverse inputs (the
//! Bennett copies) `r` and `s`, the output `q`; the gates' outputs are
//! `qf` and `qv` ([`internals`](recant_spice::lal2_chain::internals)) and the gates' inner nodes their wire
//! with `_x` or `_y` ([`recant_spice::s2lal_gates::Netlist::and2`],
//! `or2`). Its phase ports are the latch's (`ph0`, `ph1`, `ph3`, `ph4`,
//! `cl1`, `cl3`), so a slice rotates it as the latch.
//!
//! The cell is placed as the latch ([`crate::place_schematic_in`]): on
//! the VSS–VDD–VSS template, 4 rows tall (the latch's height and rails, and
//! the slice grid's 22 M4 tracks; the AND stage routes in 40 CPP).
//!
//! [`Cell::Latch`]: recant_spice::s2lal::Cell::Latch

use recant_spice::asap7::Flavor;
use recant_spice::lal2::{self, Family};
use recant_spice::lal2_chain::{Chain, Kind, Op, Signal};
use recant_spice::lal2_chain_stage;
use recant_spice::s2lal::ACT;
use recant_spice::s2lal_gates::Netlist;

use crate::rules::Rules;
use crate::schematic::{Schematic, VDD, VSS, fets, pair, phases};
use crate::{Generated, place_schematic_in};

/// The stage's output signal.
pub const OUT: &str = "q";
/// The forward inputs, in [`Op::eval`] order.
pub const FWD: [&str; 2] = ["a", "b"];
/// The reverse inputs (the Bennett copies of [`FWD`]).
pub const REV: [&str; 2] = ["r", "s"];

/// The one-stage chain whose stage the cell is.
fn chain(op: Op) -> Chain {
    let k = op.arity();
    let names = |x: &[&str]| x[..k].iter().map(|s| s.to_string()).collect();
    Chain {
        signals: vec![Signal {
            name: OUT.into(),
            level: ACT as isize,
            kind: Kind::Stage {
                op,
                fwd: names(&FWD),
                rev: names(&REV),
                gated: None,
            },
            values: Vec::new(),
        }],
        ..Chain::default()
    }
}

/// The schematic of the latch-pair stage of `op` (an [`Op::Buf`] or a
/// 2-input op) in `flavor`.
pub fn schematic(r: &Rules, op: Op, flavor: Flavor) -> Schematic {
    let c = chain(op);
    let mut n = Netlist::new(&pair(r, flavor), false).of_family(Family::Lal2);
    lal2_chain_stage::emit(&c, &mut n, &c.signals[0], &|x| x.to_string());
    let k = op.arity();
    let mut ports = Vec::new();
    for s in FWD[..k].iter().chain(&REV[..k]).chain([&OUT]) {
        for l in 0..2 {
            ports.extend(Family::Lal2.wires(s, l).into_iter().map(|w| w.0));
        }
    }
    ports.extend(phases(&n));
    ports.extend([ACT, ACT + 2].map(lal2::clamp));
    ports.extend([VSS.to_string(), VDD.to_string()]);
    let name = format!("{op:?}").to_ascii_lowercase();
    Schematic {
        name: format!("lal2_{name}_stage_{}", flavor.suffix().to_ascii_lowercase()),
        fets: fets(&n),
        ports,
        flavor,
    }
}

/// The rows of the placed stage cell (the latch's).
pub const ROWS: i64 = 4;

/// The placed stage cell of `op` in `flavor` under `r`, [`ROWS`] tall.
pub fn generate(r: &Rules, op: Op, flavor: Flavor) -> Result<Generated, String> {
    place_schematic_in(r, &schematic(r, op, flavor), ROWS)
}

#[cfg(test)]
mod tests {
    use super::*;
    use recant_spice::lal2_chain::internals;

    /// The AND stage is 46 FETs on the latch's phase ports; its OR of the
    /// 0 wires and AND of the 1 wires read `a` and `b` forward and the
    /// copies `r` and `s` in reverse; the buffer stage is the latch's 24.
    #[test]
    fn and_stage_is_the_emitted_stage() {
        let r = Rules::asap7();
        let s = schematic(&r, Op::And, Flavor::Sram);
        assert_eq!(s.fets.len(), 46);
        assert_eq!(s.fets.iter().filter(|f| !f.nmos).count(), 14);
        assert_eq!(
            s.ports,
            [
                "a0h", "a1h", "b0h", "b1h", "r0h", "r1h", "s0h", "s1h", "q0h", "q1h", "ph0", "ph1",
                "ph3", "ph4", "cl1", "cl3", "vss", "vdd"
            ]
        );
        let nets: Vec<&str> = (s.fets.iter())
            .flat_map(|f| [f.d.as_str(), f.g.as_str(), f.s.as_str()])
            .collect();
        for n in ["qf1h_x", "qf0h_y", "qv1h_x", "qv0h_y", "qf0h", "qv1h"] {
            assert!(nets.contains(&n), "{n}");
        }
        let b = schematic(&r, Op::Buf, Flavor::Sram);
        assert_eq!(b.fets.len(), 24);
        assert_eq!(internals(OUT), ["qf", "qv"]);
    }

    /// The AND kernel of `recant-netlist` (#1013, its text form) placed
    /// as 4 AND stage cells is its chain's own netlist: every FET of
    /// [`Chain::build`] (its rail taps back on the rails), 184 in all, and
    /// the flat ports are its 40 wires, the 6 grid nets and the rails.
    #[test]
    fn and_cells_give_the_kernels_netlist() {
        let r = Rules::asap7();
        let text = include_str!("../../recant-netlist/kernels/and4.chain");
        let c = recant_spice::lal2_chain_text::parse(text).expect("chain");
        let st = crate::slice_stage::stages(&c).expect("stages");
        let cell = schematic(&r, Op::And, Flavor::Sram);
        let flat = crate::slice::flat(&cell, &st, Flavor::Sram);
        assert_eq!(flat.fets.len(), 184);
        let b = c.build(&pair(&r, Flavor::Sram), None);
        let untap = |x: &str| {
            let x = st.iter().fold(x.to_string(), |x, s| {
                x.strip_suffix(&format!("_{}", s.name))
                    .map_or(x.clone(), String::from)
            });
            if x == "0" { VSS.to_string() } else { x }
        };
        let mut want: Vec<(bool, String, String, String)> = (b.netlist.devices().iter())
            .map(|[d, g, s, bd]| (bd == "0", untap(d), untap(g), untap(s)))
            .collect();
        let mut got: Vec<_> = (flat.fets.iter())
            .map(|f| (f.nmos, f.d.clone(), f.g.clone(), f.s.clone()))
            .collect();
        want.sort();
        got.sort();
        assert_eq!(got, want);
        assert_eq!(flat.ports.len(), 4 * 10 + 6 + 2);
    }
}
