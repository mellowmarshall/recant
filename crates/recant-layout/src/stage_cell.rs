//! The placed latch-pair stage cell of an [`Op`] (issues #1013, #1055; #39
//! slices 3 and 4): the devices [`lal2_chain_stage::emit`] adds for one
//! stage of level [`ACT`], so the cell is the chain's own stage transistor
//! for transistor: the forward gate on `φ_1`, the reverse gate of the same
//! function on `φ_3`, and the four enable T-gates on `φ_0` and `φ_4`.
//!
//! - [`Op::And`]: the AND of the 1 wires and the OR of the 0 wires (Figs.
//!   8–9), 46 FETs, against the latch's 24 ([`Cell::Latch`]).
//! - [`Op::Xor`] and [`Op::Mux`] (the Fredkin select): a mux gate per wire
//!   and side ([`recant_spice::s2lal_gates::Netlist::mux`]), 96 FETs. The
//!   XOR's mux selects on `a`'s two wires; the mux's on `a` (`s`) between
//!   `b` (`x`) and `c` (`y`).
//!
//! **Ports.** The forward inputs are `a`, `b`, `c` (as many as the op's
//! arity), the reverse inputs (the Bennett copies) `r`, `s`, `t`, the
//! output `q`; the gates' outputs are `qf` and `qv`
//! ([`internals`](recant_spice::lal2_chain::internals)) and the gates'
//! inner nodes their wire with `_x`, `_y` (AND, OR) or `_p`, `_r`, `_m`
//! (mux). Its phase ports are the latch's (`ph0`, `ph1`, `ph3`, `ph4`,
//! `cl1`, `cl3`), so a slice rotates it as the latch.
//!
//! The cell is on the latch's 4-row VSS–VDD–VSS–VDD–VSS template (its
//! height and rails, and the slice grid's 22 M4 tracks). The AND's and
//! the latch's ([`Op::Buf`]) are placed in two bands ([`crate::place_dual`],
//! issues #1072, #1079): their first bisection's halves (the forward gate
//! and the reverse gate, the enables joining `q` to one of them) one in
//! rows 0–1 and one in rows 2–3, 24 CPP against 40 in one band (the AND)
//! and 12 against 20 (the latch, [`Cell::Latch`] placed by
//! [`crate::generate_placed`]).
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
use crate::template::Template;
use crate::{Generated, draw, draw_placed, place, place_dual, place_schematic_in, route};

/// The stage's output signal.
pub const OUT: &str = "q";
/// The forward inputs, in [`Op::eval`] order.
pub const FWD: [&str; 3] = ["a", "b", "c"];
/// The reverse inputs (the Bennett copies of [`FWD`]).
pub const REV: [&str; 3] = ["r", "s", "t"];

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

/// The schematic of the latch-pair stage of `op` (an [`Op::Buf`],
/// [`Op::And`], [`Op::Xor`] or [`Op::Mux`]) in `flavor`.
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

/// Whether the stage cell of `op` is placed in two bands (module notes).
pub fn dual(op: Op) -> bool {
    matches!(op, Op::And | Op::Buf | Op::Xor | Op::Mux)
}

/// The placed stage cell of `op` in `flavor` under `r`, [`ROWS`] tall.
pub fn generate(r: &Rules, op: Op, flavor: Flavor) -> Result<Generated, String> {
    let s = schematic(r, op, flavor);
    match op {
        Op::Xor | Op::Mux => {
            let shape = (op == Op::Mux).then(|| schematic(r, Op::Xor, flavor));
            compact(r, s, shape.as_ref())
        }
        Op::Buf | Op::And => place_dual(r, &s),
        Op::Select(_) => place_schematic_in(r, &s, ROWS),
    }
}

fn compact(r: &Rules, s: Schematic, shape: Option<&Schematic>) -> Result<Generated, String> {
    let t = Template::dual(r);
    let plan = place::compact_dual(shape.unwrap_or(&s), &s, r.break_cols())?;
    let w = draw::width(&t, &plan);
    let routing = route::route_compact(&t, &s, &plan, w)?;
    Ok(draw_placed(&t, s, plan, routing))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::template::Stack;
    use recant_spice::lal2_chain::internals;

    fn nets(s: &Schematic) -> Vec<&str> {
        (s.fets.iter())
            .flat_map(|f| [f.d.as_str(), f.g.as_str(), f.s.as_str()])
            .collect()
    }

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
        for n in ["qf1h_x", "qf0h_y", "qv1h_x", "qv0h_y", "qf0h", "qv1h"] {
            assert!(nets(&s).contains(&n), "{n}");
        }
        let b = schematic(&r, Op::Buf, Flavor::Sram);
        assert_eq!(b.fets.len(), 24);
        assert_eq!(internals(OUT), ["qf", "qv"]);
    }

    /// The XOR and mux stages are 96 FETs each: a mux gate of 22 per wire
    /// and side (8 T-gates, 2 hold NMOS, 4 clamps) and the 8 enable FETs;
    /// the XOR reads both wires of `a` and `b` (and `r`, `s`), the mux
    /// adds `c` and `t`; each mux has its three inner nodes.
    #[test]
    fn xor_and_mux_stages_are_the_emitted_stages() {
        let r = Rules::asap7();
        let x = schematic(&r, Op::Xor, Flavor::Sram);
        let m = schematic(&r, Op::Mux, Flavor::Sram);
        for s in [&x, &m] {
            assert_eq!(s.fets.len(), 96, "{}", s.name);
            assert_eq!(s.fets.iter().filter(|f| !f.nmos).count(), 36, "{}", s.name);
            for n in ["qf1h_p", "qf0h_r", "qv1h_m", "qv0h_p"] {
                assert!(nets(s).contains(&n), "{} {n}", s.name);
            }
        }
        assert_eq!(x.name, "lal2_xor_stage_sram");
        assert_eq!(x.ports.len(), 8 + 2 + 6 + 2);
        assert_eq!(
            m.ports,
            [
                "a0h", "a1h", "b0h", "b1h", "c0h", "c1h", "r0h", "r1h", "s0h", "s1h", "t0h", "t1h",
                "q0h", "q1h", "ph0", "ph1", "ph3", "ph4", "cl1", "cl3", "vss", "vdd"
            ]
        );
        for p in m.ports.iter().filter(|p| *p != VDD) {
            assert!(nets(&m).contains(&p.as_str()), "{p}");
        }
    }

    /// Each kernel of `recant-netlist` placed as 4 stage cells of its
    /// function (#1013 AND, #1055 XOR and mux; their text forms) is its
    /// chain's own netlist: every FET of [`Chain::build`] (its rail taps
    /// back on the rails), and the flat ports are its wires, the 6 grid
    /// nets and the rails.
    #[test]
    fn stage_cells_give_the_kernels_netlists() {
        let r = Rules::asap7();
        for (op, text, fets, wires) in [
            (
                Op::And,
                include_str!("../../recant-netlist/kernels/and4.chain"),
                184,
                10,
            ),
            (
                Op::Xor,
                include_str!("../../recant-netlist/kernels/xor4.chain"),
                384,
                10,
            ),
            (
                Op::Mux,
                include_str!("../../recant-netlist/kernels/mux4.chain"),
                384,
                14,
            ),
        ] {
            let c = recant_spice::lal2_chain_text::parse(text).expect("chain");
            let st = crate::slice_stage::stages(&c).expect("stages");
            assert!(st.iter().all(|s| s.op == op), "{op:?}");
            let cell = schematic(&r, op, Flavor::Sram);
            let flat = crate::slice::flat(&[(op, &cell)], &st, Flavor::Sram);
            assert_eq!(flat.fets.len(), fets, "{op:?}");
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
            assert_eq!(got, want, "{op:?}");
            assert_eq!(flat.ports.len(), 4 * wires + 6 + 2, "{op:?}");
        }
    }

    /// The dual-band AND stage cell routes in 24 CPP: each net one piece,
    /// the spacing model kept on every routed layer, clear of the M2
    /// followpins.
    #[test]
    fn and_stage_cell_routes_in_two_bands() {
        let r = Rules::asap7();
        let g = generate(&r, Op::And, Flavor::Sram).expect("routed");
        assert_eq!((g.stack, g.layout.width / r.cpp), (Stack::Dual, 24));
        assert!(!g.routing.bridges.is_empty());
        assert_eq!(g.clashes(&r), []);
        assert_eq!(g.near_followpins(&r), []);
        assert_eq!(g.connected(&r), Ok(()));
    }

    /// The dual-band latch stage cell routes in 12 CPP (the one-band
    /// latch: 20): the reverse gate in rows 2–3, the forward gate and the
    /// enables in rows 0–1 under it, each net one piece, the spacing model
    /// kept, clear of the M2 followpins.
    #[test]
    fn latch_stage_cell_routes_in_two_bands() {
        use crate::place::{Band, Row};
        let r = Rules::asap7();
        let g = generate(&r, Op::Buf, Flavor::Sram).expect("routed");
        assert_eq!((g.stack, g.layout.width / r.cpp), (Stack::Dual, 12));
        let gates = |band: Band| -> Vec<String> {
            [Row::N, Row::P]
                .iter()
                .flat_map(|&row| g.plan.row(band, row).iter().flatten())
                .map(|d| d.gate.clone())
                .collect()
        };
        let (lo, hi) = (gates(Band::Lower), gates(Band::Upper));
        assert_eq!((lo.len(), hi.len()), (16, 8));
        assert!(
            hi.iter()
                .all(|n| ["r0h", "r1h", "cl3"].contains(&n.as_str()))
        );
        assert!(lo.iter().any(|n| n == "a0h") && lo.iter().any(|n| n == "ph0"));
        assert_eq!(g.clashes(&r), []);
        assert_eq!(g.near_followpins(&r), []);
        assert_eq!(g.connected(&r), Ok(()));
    }
}
