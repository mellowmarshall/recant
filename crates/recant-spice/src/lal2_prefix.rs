//! The 2LAL prefix bit-slice of issue #20: bit `i` of a 4-bit uniform
//! log-depth (Kogge–Stone) carry tree, the cells of Draper's P/G rounds,
//! as a [`crate::lal2_chain`] of 4 levels of latch-pair stages.
//!
//! - L1 (`φ1`): `g = a ∧ b`, `p = a ⊕ b`.
//! - L2 (`φ2`): `G1 = p ? g_{i−1} : g` (equal to `g ∨ p ∧ g_{i−1}` because
//!   `g` and `p` exclude each other), `P1 = p ∧ p_{i−1}`, `p′ = p`.
//! - L3 (`φ3`): `G2 = P1 ? G1_{i−2} : G1`, `P2 = P1 ∧ P1_{i−2}`, `p″ = p′`.
//! - L4 (`φ4`): `s = p″ ⊕ G2_{i−1}` (`G2_{i−1}` is the carry into bit `i`:
//!   in 4 bits it covers every lower bit).
//!
//! **Ideal drivers.** The inputs `a`, `b` and the neighbour signals
//! ([`NEIGHBOURS`]) are ideal latched drivers; so are the reverse gates'
//! copies that are not in the slice ([`COPIES`]). Each slice output that
//! leaves the bit carries one more stage load ([`LOADED`]); the loads of
//! the copy stages an array adds on `g`, `p`, `G1`, `P1` and `G2` are not
//! in the deck, so they are not in the margins either.
//!
//! **Copies in an array.** Each copy sits two levels after its original,
//! so a bit makes two buffer stages per copied signal, shared with the
//! neighbours that read them: [`COPY_STAGES_PER_BIT`].
//!
//! **Inputs.** The runs apply [`combos`]: every `(a, b)` with every
//! neighbour tuple in which `(g, p)` and `(G1, P1)` of a lower bit are not
//! both 1 ([`neighbour_pairs`]). That is a superset of the tuples a bit can
//! see in an adder ([`reachable`]).

use crate::asap7::Flavor;
use crate::lal2_chain::{Chain, Kind, Load, Op, Signal};
use crate::lal2_wire::Quantile;

/// One of the picks of #290 (issue #20 slice 1, the #16 pick rule with
/// #17's wires): clock, flavor, supply, ramp, the wires it holds with.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pick {
    /// Clock frequency, Hz.
    pub hz: f64,
    /// The device flavor.
    pub flavor: Flavor,
    /// Supply, volts.
    pub vdd: f64,
    /// Ramp, seconds.
    pub ramp: f64,
    /// The wire quantiles the pick passes with.
    pub wires: &'static [Quantile],
}

/// The picks with wires: 10 MHz SRAM 0.70 V and 1 MHz SRAM 0.60 V for
/// the median and the p90 wire; 100 MHz LVT 0.65 V for the median wire
/// only (no swept point passes with the p90 wire there). These are the
/// results of the `recant-s2lal --pick-wires` run of #290 (PR #292, its
/// report in the #20 comment of 2026-11-07), copied here as constants: the
/// pick rule needs its full run cache to compute them, and this is the one
/// place in the code they are written.
pub const PICKS: [Pick; 3] = [
    Pick {
        hz: 10e6,
        flavor: Flavor::Sram,
        vdd: 0.70,
        ramp: 10e-9,
        wires: &Quantile::ALL,
    },
    Pick {
        hz: 1e6,
        flavor: Flavor::Sram,
        vdd: 0.60,
        ramp: 100e-9,
        wires: &Quantile::ALL,
    },
    Pick {
        hz: 100e6,
        flavor: Flavor::Lvt,
        vdd: 0.65,
        ramp: 1e-9,
        wires: &[Quantile::Median],
    },
];

/// The slice's inputs.
pub const INPUTS: [&str; 2] = ["a_", "b_"];

/// The neighbour signals and their levels: `g_{i−1}`, `p_{i−1}`,
/// `G1_{i−2}`, `P1_{i−2}`, `G2_{i−1}`.
pub const NEIGHBOURS: [(&str, isize); 5] =
    [("gn_", 1), ("pn_", 1), ("ggn_", 2), ("ppn_", 2), ("hn_", 3)];

/// The reverse gates' copies from ideal drivers: `(copy, original,
/// level)`.
pub const COPIES: [(&str, &str, isize); 12] = [
    ("a2_", "a_", 2),
    ("b2_", "b_", 2),
    ("g3_", "g_", 3),
    ("gn3_", "gn_", 3),
    ("pn3_", "pn_", 3),
    ("pp4_", "pp_", 4),
    ("gg4_", "gg_", 4),
    ("ggn4_", "ggn_", 4),
    ("ppn4_", "ppn_", 4),
    ("pa4_", "pa_", 4),
    ("pb5_", "pb_", 5),
    ("hn5_", "hn_", 5),
];

/// A stage of the slice: name, level, function, forward and reverse inputs.
pub type StageSpec = (
    &'static str,
    isize,
    Op,
    &'static [&'static str],
    &'static [&'static str],
);

/// The slice's stages.
pub const STAGES: [StageSpec; 9] = [
    ("g_", 1, Op::And, &["a_", "b_"], &["a2_", "b2_"]),
    ("p_", 1, Op::Xor, &["a_", "b_"], &["a2_", "b2_"]),
    (
        "gg_",
        2,
        Op::Mux,
        &["p_", "gn_", "g_"],
        &["pb_", "gn3_", "g3_"],
    ),
    ("pp_", 2, Op::And, &["p_", "pn_"], &["pb_", "pn3_"]),
    ("pa_", 2, Op::Buf, &["p_"], &["pb_"]),
    (
        "hh_",
        3,
        Op::Mux,
        &["pp_", "ggn_", "gg_"],
        &["pp4_", "ggn4_", "gg4_"],
    ),
    ("qq_", 3, Op::And, &["pp_", "ppn_"], &["pp4_", "ppn4_"]),
    ("pb_", 3, Op::Buf, &["pa_"], &["pa4_"]),
    ("s_", 4, Op::Xor, &["pb_", "hn_"], &["pb5_", "hn5_"]),
];

/// The outputs that leave the bit, each with one more stage load: `g`,
/// `p` (bit `i+1`'s L2), `G1`, `P1` (bit `i+2`'s L3), `G2` (bit `i+1`'s
/// sum), `P2` (the next round) and `s`.
pub const LOADED: [&str; 7] = ["g_", "p_", "gg_", "pp_", "hh_", "qq_", "s_"];

/// The report names of the stages.
pub const NAMES: [(&str, &str); 9] = [
    ("g_", "g"),
    ("p_", "p"),
    ("gg_", "G1"),
    ("pp_", "P1"),
    ("pa_", "p′"),
    ("hh_", "G2"),
    ("qq_", "P2"),
    ("pb_", "p″"),
    ("s_", "s"),
];

/// The reachable `(G, P)` pairs of a lower bit (never both 1).
pub fn neighbour_pairs() -> [(bool, bool); 3] {
    [(false, false), (true, false), (false, true)]
}

/// One wave's inputs: `a`, `b` and the neighbour values in
/// [`NEIGHBOURS`] order.
pub type Combo = [bool; 7];

/// The buffer stages per bit that the copies need in an array: two per
/// copied signal (each copy is two levels after its original), shared
/// between bits: `a` and `b` 4, `g` 2, `P1` 2, `G1` 2, `p` at L4 and L5 2,
/// `G2` 2. The slice's ideal reverse copies ([`COPIES`]) stand for these.
pub const COPY_STAGES_PER_BIT: usize = 14;

/// The applied combinations of the slice's inputs (see the module notes).
pub fn combos() -> Vec<Combo> {
    let mut v = Vec::new();
    for ab in 0..4u8 {
        for (gn, pn) in neighbour_pairs() {
            for (ggn, ppn) in neighbour_pairs() {
                for hn in [false, true] {
                    v.push([ab & 1 == 1, ab & 2 == 2, gn, pn, ggn, ppn, hn]);
                }
            }
        }
    }
    v
}

/// The neighbour tuples (in [`NEIGHBOURS`] order) a bit can see in an
/// adder: from every value of the 4 bits below it (`G2_{i−1}` spans them;
/// lower bits do not change the tuple), by the prefix definitions.
pub fn reachable() -> Vec<[bool; 5]> {
    let mut v = Vec::new();
    for x in 0..256u16 {
        // bit j = 3 is i − 1, … j = 0 is i − 4; a in the low nibble
        let gp = |j: i32| {
            if j < 0 {
                (false, false)
            } else {
                let (a, b) = (x >> j & 1 == 1, x >> (j + 4) & 1 == 1);
                (a && b, a != b)
            }
        };
        let l2 = |j: i32| {
            let ((g, p), (gn, pn)) = (gp(j), gp(j - 1));
            (g || p && gn, p && pn)
        };
        let (g, p) = gp(3);
        let ((gg2, pp2), (gg3, pp3), (gg1, _)) = (l2(2), l2(3), l2(1));
        let t = [g, p, gg2, pp2, gg3 || pp3 && gg1];
        if !v.contains(&t) {
            v.push(t);
        }
    }
    v
}

/// The reference values of one wave (the prefix definitions, not the
/// stages' functions): every input, neighbour and stage signal.
pub fn reference(x: &Combo) -> Vec<(&'static str, bool)> {
    let [a, b, gn, pn, ggn, ppn, hn] = *x;
    let (g, p) = (a && b, a != b);
    let (gg, pp) = (g || p && gn, p && pn);
    let (hh, qq) = (gg || pp && ggn, pp && ppn);
    let mut v = vec![("a_", a), ("b_", b)];
    for (k, (n, _)) in NEIGHBOURS.iter().enumerate() {
        v.push((n, x[2 + k]));
    }
    v.extend([("g_", g), ("p_", p), ("gg_", gg), ("pp_", pp), ("pa_", p)]);
    v.extend([("hh_", hh), ("qq_", qq), ("pb_", p), ("s_", p != hn)]);
    v
}

/// The waves of a run: a warm-up wave, every combination, and a trailing
/// wave so the last combination's L4 pulse ends inside the run; wave −1
/// repeats the warm-up.
pub fn waves() -> Vec<Combo> {
    let c = combos();
    let mut v = vec![c[c.len() - 1], c[c.len() - 1]];
    v.extend(c.iter().copied());
    v.push(c[0]);
    v
}

/// The slice over the waves `w` (wave −1 first).
pub fn chain(w: &[Combo]) -> Chain {
    let refs: Vec<Vec<(&str, bool)>> = w.iter().map(reference).collect();
    let values = |n: &str| -> Vec<Option<bool>> {
        refs.iter()
            .map(|r| r.iter().find(|x| x.0 == n).map(|x| x.1))
            .collect()
    };
    let mut signals = Vec::new();
    let driven = |name: &str, of: &str, level: isize| Signal {
        name: name.into(),
        level,
        kind: Kind::Driven,
        values: values(of),
    };
    for i in INPUTS {
        signals.push(driven(i, i, 0));
    }
    for (n, lv) in NEIGHBOURS {
        signals.push(driven(n, n, lv));
    }
    for (c, of, lv) in COPIES {
        signals.push(driven(c, of, lv));
    }
    for (name, level, op, fwd, rev) in STAGES {
        let s = |x: &[&str]| x.iter().map(|y| y.to_string()).collect();
        signals.push(Signal {
            name: name.into(),
            level,
            kind: Kind::Stage {
                op,
                fwd: s(fwd),
                rev: s(rev),
                gated: None,
            },
            values: values(name),
        });
    }
    let loads = LOADED
        .iter()
        .map(|n| {
            let lv = STAGES.iter().find(|s| s.0 == *n).map_or(0, |s| s.1);
            Load {
                from: n.to_string(),
                ph: (lv + 1) as usize,
            }
        })
        .collect();
    Chain {
        signals,
        loads,
        extras: Vec::new(),
        cycles: w.len() - 1,
        domain: String::new(),
        balanced: false,
        symtree: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::devices::{Device, Pair};

    /// A 4-bit add from the slice's reference: every bit `i` takes its
    /// neighbours from the lower bits (0 below bit 0).
    fn add4(a: u8, b: u8) -> u8 {
        let mut gp: Vec<(bool, bool)> = Vec::new();
        let mut l2: Vec<(bool, bool)> = Vec::new();
        let mut g2 = Vec::new();
        let mut s = 0u8;
        let at =
            |v: &Vec<(bool, bool)>, i: isize| if i < 0 { (false, false) } else { v[i as usize] };
        for i in 0..4isize {
            let (ai, bi) = (a >> i & 1 == 1, b >> i & 1 == 1);
            gp.push((ai && bi, ai != bi));
            let (gn, pn) = at(&gp, i - 1);
            let (g, p) = gp[i as usize];
            l2.push((g || p && gn, p && pn));
        }
        for i in 0..4isize {
            let (ggn, ppn) = at(&l2, i - 2);
            let (gn, pn) = at(&gp, i - 1);
            let (ai, bi) = (a >> i & 1 == 1, b >> i & 1 == 1);
            let hn = if i == 0 { false } else { g2[i as usize - 1] };
            let r = reference(&[ai, bi, gn, pn, ggn, ppn, hn]);
            let get = |n: &str| r.iter().find(|x| x.0 == n).unwrap().1;
            g2.push(get("hh_"));
            s |= (get("s_") as u8) << i;
        }
        s
    }

    #[test]
    fn the_slice_adds() {
        for a in 0..16u8 {
            for b in 0..16u8 {
                assert_eq!(add4(a, b), (a + b) & 15, "{a} + {b}");
            }
        }
        assert_eq!(combos().len(), 72);
        assert_eq!(waves().len(), 75);
        // the applied combinations cover every reachable one
        let r = reachable();
        assert_eq!(r.len(), 10);
        let c = combos();
        for t in &r {
            for ab in 0..4u8 {
                let x = [ab & 1 == 1, ab & 2 == 2, t[0], t[1], t[2], t[3], t[4]];
                assert!(c.contains(&x), "{x:?}");
            }
        }
    }

    #[test]
    fn the_stages_follow_the_timing_rule_and_the_reference() {
        let c = chain(&waves());
        c.check().unwrap();
        assert_eq!(c.waves(), 74);
        // G2's mux arms swapped: its function no longer matches
        let mut bad = c.clone();
        let g2 = bad.signals.iter_mut().find(|s| s.name == "hh_").unwrap();
        if let Kind::Stage { fwd, .. } = &mut g2.kind {
            fwd.swap(1, 2);
        }
        assert!(bad.check().unwrap_err().contains("hh_: forward value"));
        // a Bennett copy missing: G1's reverse gate reads the live p
        let mut bad = c.clone();
        let g1 = bad.signals.iter_mut().find(|s| s.name == "gg_").unwrap();
        if let Kind::Stage { rev, .. } = &mut g1.kind {
            rev[0] = "p_".into();
        }
        assert!(
            bad.check()
                .unwrap_err()
                .contains("reverse input p_ at level 1, not 3")
        );
    }

    #[test]
    fn every_output_is_wired_and_loaded() {
        let d = |m: &str| Device {
            model: m.into(),
            l: 2e-8,
            nfin: 1,
        };
        let pair = Pair {
            nmos: d("nmos_sram"),
            pmos: d("pmos_sram"),
        };
        let w = crate::lal2_chain_jobs::wiring(Quantile::Median).unwrap();
        let c = chain(&waves());
        let b = c.build(&pair, Some(&w));
        for (s, ..) in STAGES {
            for l in 0..2 {
                let x = crate::lal2_chain::wire(s, l);
                assert!(
                    b.wires.contains(&format!("Cn{x} {x}_n 0 ")),
                    "{x} near-end C"
                );
                assert!(b.wires.contains(&format!("Rw{x}_0 {x}_n ")), "{x} wire");
            }
        }
        for n in LOADED {
            assert!(b.netlist.text().contains(&format!(" {n}d0h ")), "{n} load");
        }
        // every unit's rails are tapped, none reached directly
        for line in b.netlist.text().lines() {
            for w in line.split(' ').skip(1).take(4) {
                assert!(
                    !(w.starts_with("ph") || w.starts_with("cl")) || w.contains('_'),
                    "{line}"
                );
            }
        }
        // a slice of 9 stages: 2 mux pairs of 22 per wire, 2 xor, 3 and/or
        // pairs (9 + 10), 2 buffers, enables 2 per gate wire
        let gates: usize = STAGES
            .iter()
            .map(|s| match s.2 {
                Op::Buf => 2 * 4,
                Op::And => 9 + 10,
                Op::Xor | Op::Mux => 2 * 22,
                Op::Select(_) => unreachable!(),
            })
            .sum();
        assert_eq!(
            b.netlist.transistors(),
            2 * gates + 9 * 8 + LOADED.len() * 8
        );
    }
}
