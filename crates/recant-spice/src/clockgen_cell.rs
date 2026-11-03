//! The flying-inductor resonant-transition cell of [`crate::clockgen`]
//! (issue #105) for any pair of complementary rails and any move times
//! (issue #130): the clock generator's cell ([`MAIN`]) and the resonant
//! gate drive of its transfer gate ([`crate::breakeven_gate`]) are both
//! built here.
//!
//! **Names.** Every element of a cell carries its prefix `p`: the
//! inductor `L<p>` from rail `a` to `<p>l`, its series resistance `R<p>l`
//! to `<p>r`, the sense source `V<p>i` to `<p>x` ([`sense`]), the transfer
//! gate `<p>tn`/`<p>tp` from `<p>x` to rail `b` with gates `<p>gtn`/`<p>gtp`
//! ([`transfer_gates`]), and per rail and level the clamp `<p>c<rail><lvl>`
//! with gate `<p>g<rail><lvl>`. The PMOS sources and bodies go to the
//! cell's supply node.
//!
//! **Timing.** Rail `a` starts low and rises at `up`, falls at `down`; `b`
//! does the reverse. At every move the transfer gate is on for `t_on` (from
//! the move's start); the clamps release `edge` before the move and take
//! the rails back `hold` after its start. A PWL-driven transfer gate has
//! `hold = t_on` (its turn-off edge and the clamps' turn-on edge coincide);
//! a transfer gate driven by another circuit ([`Drive::External`]) turns
//! off more slowly, and its clamps wait for it.

use crate::clockgen::{Gate, Inductor, device, gate, holds};
use crate::devices::Pair;

/// The prefix of the clock generator's cell (`Lcg`, `cgx`, `cggtn`, …).
pub const MAIN: &str = "cg";

/// How the transfer gate of a cell is driven.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Drive {
    /// PWL gate sources (the ideal sources the chains are charged for).
    Pwl,
    /// Left to another circuit on the nodes of [`transfer_gates`].
    External,
}

/// The cell's placement: name prefix, supply node, the half period its
/// inductor is sized for, and the transfer gate's drive.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Place<'a> {
    /// The name prefix.
    pub prefix: &'a str,
    /// The supply node of the PMOS clamps (and of every PMOS body).
    pub supply: &'a str,
    /// The half period `T` of `L = 2 T² / (π² C)`, seconds.
    pub half: f64,
    /// How long after a move's start the clamps take the rails back,
    /// seconds.
    pub hold: f64,
    /// The transfer gate's drive.
    pub drive: Drive,
}

/// The inductor current's vector of the cell with prefix `p`.
pub fn sense(p: &str) -> String {
    format!("i(v{p}i)")
}

/// The node between the inductor and the transfer gate.
pub fn x_node(p: &str) -> String {
    format!("{p}x")
}

/// The transfer gate's gate nodes `[NMOS, PMOS]`.
pub fn transfer_gates(p: &str) -> [String; 2] {
    [format!("{p}gtn"), format!("{p}gtp")]
}

/// The cell of `g` placed at `at` on rails `[a, b]` with moves `up` and
/// `down` (see the module notes), gate edges of `edge` and gate levels of
/// `vdd`, up to `end`: its elements and its gate sources.
#[allow(clippy::too_many_arguments)]
pub fn cell(
    g: &Inductor,
    pair: &Pair,
    at: &Place,
    [a, b]: [&str; 2],
    up: &[f64],
    down: &[f64],
    end: f64,
    edge: f64,
    vdd: f64,
) -> (String, Vec<Gate>) {
    let p = at.prefix;
    let mut text = format!(
        "L{p} {a} {p}l {:e}\nR{p}l {p}l {p}r {:e}\nV{p}i {p}r {x} 0\n",
        g.l(at.half),
        g.r(at.half),
        x = x_node(p)
    );
    let mut gates = Vec::new();
    let x = x_node(p);
    let [gn, gp] = transfer_gates(p);
    for (name, node, pmos) in [
        (format!("{p}tn"), &gn, false),
        (format!("{p}tp"), &gp, true),
    ] {
        device(
            &mut text,
            pair,
            at.supply,
            &name,
            pmos,
            g.fins_t,
            [&x, node, b],
        );
    }
    if at.drive == Drive::Pwl {
        let mut on: Vec<(f64, f64)> = up.iter().chain(down).map(|&s| (s, s + g.t_on)).collect();
        on.sort_by(|x, y| x.0.total_cmp(&y.0));
        for (node, pmos) in [(&gn, false), (&gp, true)] {
            let gt = Gate {
                source: format!("V{node}"),
                node: node.clone(),
                fins: g.fins_t,
                pmos,
                on: on.clone(),
            };
            gate(&mut text, &mut gates, gt, vdd, edge);
        }
    }
    for (rail, u, d, hi) in [(a, up, down, false), (b, down, up, true)] {
        let [low, high] = holds(u, d, hi, at.hold, edge, end);
        for (lvl, on, pmos) in [(0, low, false), (1, high, true)] {
            let node = format!("{p}g{rail}{lvl}");
            let s = if pmos { at.supply } else { "0" };
            device(
                &mut text,
                pair,
                at.supply,
                &format!("{p}c{rail}{lvl}"),
                pmos,
                g.fins_c,
                [rail, &node, s],
            );
            let gt = Gate {
                source: format!("V{node}"),
                node,
                fins: g.fins_c,
                pmos,
                on,
            };
            gate(&mut text, &mut gates, gt, vdd, edge);
        }
    }
    (text, gates)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::devices::Device;

    #[test]
    fn external_drive_leaves_the_transfer_gate_to_its_driver() {
        let d = |m: &str| Device {
            model: m.into(),
            l: 2e-8,
            nfin: 1,
        };
        let pair = Pair {
            nmos: d("nmos_lvt"),
            pmos: d("pmos_lvt"),
        };
        let g = Inductor {
            c_nom: 1e-12,
            q: 10.0,
            fins_t: 300,
            fins_c: 100,
            t_on: 1e-10,
        };
        let at = Place {
            prefix: "gd",
            supply: "gdg",
            half: 1e-10,
            hold: 1.5e-10,
            drive: Drive::External,
        };
        let (text, gates) = cell(
            &g,
            &pair,
            &at,
            ["cggtn", "cggtp"],
            &[1e-9],
            &[2e-9],
            4e-9,
            1e-11,
            0.7,
        );
        // only the four clamps have sources
        assert_eq!(gates.len(), 4);
        assert!(text.starts_with("Lgd cggtn gdl "));
        assert!(text.contains("Vgdi gdr gdx 0\n"));
        assert!(text.contains("Ngdtp gdx gdgtp cggtp gdg pmos_lvt L=2e-8 nfin=300\n"));
        assert!(text.contains("Ngdccggtp1 cggtp gdgcggtp1 gdg gdg pmos_lvt"));
        assert!(!text.contains("Vgdgtn"));
        // the clamps take the rails back `hold` after the move
        let hi = gates
            .iter()
            .find(|g| g.node == "gdgcggtn1")
            .expect("high clamp of the NMOS gate");
        assert!((hi.on[0].0 - 1.15e-9).abs() < 1e-18);
        assert_eq!(sense("gd"), "i(vgdi)");
        assert_eq!(transfer_gates(MAIN), ["cggtn", "cggtp"]);
    }
}
