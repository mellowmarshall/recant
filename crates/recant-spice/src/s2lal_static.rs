//! Static conduction check of an S2LAL netlist (issue #88): the paper's
//! fully static rules (§II.C, §III.F) checked on the switch graph, with no
//! simulation.
//!
//! At the flat part of every tick of every cycle, every clock and data rail
//! is at 0 or `Vdd`, so each transistor is either on (NMOS gate high, PMOS
//! gate low) or off. Joining the channel terminals of the on devices gives
//! the conducting components. The check requires, at every such instant:
//!
//! - **no floating node:** every component holds at least one reference
//!   (ground, the supply, a clock rail or a data rail);
//! - **no short:** the references of a component are all at the same level.
//!
//! A missing hold-inactive device, a missing internal-node tie, or a latch
//! without its reverse stage leaves a node floating at some tick; a wrong
//! hold network joins a high clock to ground. The voltage samples of the
//! transient cannot see these: a floating node keeps its last level on its
//! capacitance. The input pattern is every combination, each followed by a
//! null cycle (no symbol active; [`s2lal::pattern`]) in S2LAL; 2LAL signals
//! have no null state (issue #269), and its helper clamps `č` count as
//! references ([`s2lal_checks::input_levels`]).

use std::collections::BTreeMap;

use crate::clocks::{self, TICKS, Timing};
use crate::lal2::Family;
use crate::s2lal::{self, Cell, Inputs};
use crate::s2lal_checks;

/// Find with path halving.
fn root(parent: &mut [usize], mut x: usize) -> usize {
    while parent[x] != x {
        parent[x] = parent[parent[x]];
        x = parent[x];
    }
    x
}

/// The levels (`true` = `Vdd`) of every reference node of `cell`'s bench at
/// time `x`, for the input pattern `pat` repeated over `cycles` cycles.
/// Fails if a rail is not at 0 or `Vdd` (within 1e-9 of `Vdd`).
fn levels(
    fam: Family,
    cell: Cell,
    t: &Timing,
    pat: &[Inputs],
    cycles: usize,
    x: f64,
) -> Result<BTreeMap<String, bool>, String> {
    let mut out = BTreeMap::from([("0".to_string(), false), ("vdd".to_string(), true)]);
    let clocks = (0..TICKS).map(|i| (clocks::hat(i), t.hat_at(i, x)));
    for (node, v) in clocks.chain(s2lal_checks::input_levels(fam, cell, t, pat, cycles, x)) {
        let hi = v > 0.5 * t.vdd;
        if (v - if hi { t.vdd } else { 0.0 }).abs() > 1e-9 * t.vdd {
            return Err(format!("{node} at {v} V at {x:e} s, not at a level"));
        }
        out.insert(node, hi);
    }
    Ok(out)
}

/// Check the devices `devices` (`[d, g, s, b]` per device; the body tells
/// the type: `0` NMOS, `vdd` PMOS) of `cell` in `fam` at every tick plateau
/// of every cycle of the pattern (see the module notes) with the
/// trapezoidal clocks `t`. Returns the number of instants checked.
pub fn check(
    fam: Family,
    cell: Cell,
    t: &Timing,
    devices: &[[String; 4]],
) -> Result<usize, String> {
    let pat = s2lal::pattern(cell, fam.has_null());
    let mut index: BTreeMap<&str, usize> = BTreeMap::new();
    for d in devices {
        for node in [&d[0], &d[2]] {
            let n = index.len();
            index.entry(node.as_str()).or_insert(n);
        }
    }
    let names: Vec<&str> = {
        let mut v = vec![""; index.len()];
        for (k, &i) in &index {
            v[i] = k;
        }
        v
    };
    let mut checked = 0;
    // two passes over the pattern: the first cycle's rails depend on the
    // last cycle of the previous pass only through pulses that end in it
    for c in 0..2 * pat.len() {
        for k in 0..TICKS {
            let x = c as f64 * t.cycle() + k as f64 * t.tick() + t.ramp + 0.5 * t.flat;
            let lv = levels(fam, cell, t, &pat, 2 * pat.len(), x)?;
            let mut parent: Vec<usize> = (0..names.len()).collect();
            for d in devices {
                let nmos = d[3] == "0";
                let g = *lv
                    .get(&d[1])
                    .ok_or(format!("gate {} is not a rail", d[1]))?;
                if g == nmos {
                    let (a, b) = (
                        root(&mut parent, index[d[0].as_str()]),
                        root(&mut parent, index[d[2].as_str()]),
                    );
                    parent[a] = b;
                }
            }
            let mut refs: BTreeMap<usize, Vec<(&str, bool)>> = BTreeMap::new();
            for (i, name) in names.iter().enumerate() {
                let r = root(&mut parent, i);
                let e = refs.entry(r).or_default();
                if let Some(&v) = lv.get(*name) {
                    e.push((name, v));
                }
            }
            for (i, name) in names.iter().enumerate() {
                let r = &refs[&root(&mut parent, i)];
                let when = format!("tick {k} of cycle {c} (inputs {:?})", pat[c % pat.len()]);
                if r.is_empty() {
                    return Err(format!("{}: node {name} floats at {when}", cell.name()));
                }
                if r.iter().any(|x| x.1 != r[0].1) {
                    return Err(format!(
                        "{}: node {name} joins {r:?} at {when}",
                        cell.name()
                    ));
                }
            }
            checked += 1;
        }
    }
    Ok(checked)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::devices::{Device, Pair};
    use crate::s2lal_gates::Netlist;

    fn devices(cell: Cell) -> Vec<[String; 4]> {
        devices_of(Family::S2lal, cell)
    }

    fn devices_of(fam: Family, cell: Cell) -> Vec<[String; 4]> {
        let d = |m: &str| Device {
            model: m.into(),
            l: 2e-8,
            nfin: 1,
        };
        let mut n = Netlist::new(
            &Pair {
                nmos: d("nmos_lvt"),
                pmos: d("pmos_lvt"),
            },
            false,
        )
        .of_family(fam);
        cell.build(&mut n);
        n.devices().to_vec()
    }

    #[test]
    fn every_cell_is_fully_static() {
        for t in [
            Timing::new(0.7, 1e-10),
            Timing {
                flat: 0.0,
                ..Timing::new(0.5, 1e-9)
            },
        ] {
            for cell in Cell::ALL {
                let n = check(Family::S2lal, cell, &t, &devices(cell))
                    .unwrap_or_else(|e| panic!("{e}"));
                assert_eq!(n, 2 * TICKS * 2 * s2lal::combinations(cell.arity()).len());
                let d2 = devices_of(Family::Lal2, cell);
                let n2 = check(Family::Lal2, cell, &t, &d2).unwrap_or_else(|e| panic!("2LAL {e}"));
                assert_eq!(n2, 2 * TICKS * s2lal::combinations(cell.arity()).len());
            }
        }
    }

    #[test]
    fn lal2_needs_its_holds() {
        // without the buffer's hold on the other wire (device 2) the inactive
        // output floats while the input is valid. (Removing a helper clamp č
        // passes this switch-level check: between pulses the pass PMOSes,
        // gated by wires at 0, tie the node to the low clock; but a PMOS
        // cannot hold a node below |V_tp|, which only the transient sees.)
        let t = Timing::new(0.7, 1e-10);
        let mut d = devices_of(Family::Lal2, Cell::Buffer);
        d.remove(2);
        let e = check(Family::Lal2, Cell::Buffer, &t, &d).unwrap_err();
        assert!(e.contains("q0h floats"), "{e}");
        // a hold on the symbol's own wire instead joins φ̂_1 to ground
        let mut d = devices_of(Family::Lal2, Cell::Buffer);
        d[2][1] = "a0h".into();
        let e = check(Family::Lal2, Cell::Buffer, &t, &d).unwrap_err();
        assert!(e.contains("joins"), "{e}");
    }

    #[test]
    fn broken_netlists_fail() {
        let t = Timing::new(0.7, 1e-10);
        let without = |cell: Cell, k: usize| {
            let mut d = devices(cell);
            d.remove(k);
            check(Family::S2lal, cell, &t, &d).unwrap_err()
        };
        // buffer device 2: the NMOS hold of q0h
        assert!(without(Cell::Buffer, 2).contains("node q0h floats"));
        // AND device 4: the NMOS tie of the internal node x to q1h
        assert!(without(Cell::And, 4).contains("floats"));
        // the latch without its reverse stage's enable (devices 16..19 are
        // R's enable of symbol 0): q0h floats after F's enable turns off
        let mut d = devices(Cell::Latch);
        d.drain(16..20);
        assert!(
            check(Family::S2lal, Cell::Latch, &t, &d)
                .unwrap_err()
                .contains("q0")
        );
        // a hold NMOS on the active-high rail instead of the active-low one
        // of A: q0h joins φ̂_1 to ground when A^0 is active
        let mut d = devices(Cell::Buffer);
        d[2][1] = "a0h".into();
        assert!(
            check(Family::S2lal, Cell::Buffer, &t, &d)
                .unwrap_err()
                .contains("joins")
        );
        // the CSWAP without any one switch (a T-gate or a single FET)
        let full = devices(Cell::Cswap);
        let mut k = 0;
        while k < full.len() {
            let tg = k + 1 < full.len()
                && full[k][3] == "0"
                && full[k + 1][3] == "vdd"
                && full[k][0] == full[k + 1][0]
                && full[k][2] == full[k + 1][2];
            let w = if tg { 2 } else { 1 };
            let mut d = full.clone();
            d.drain(k..k + w);
            assert!(
                check(Family::S2lal, Cell::Cswap, &t, &d).is_err(),
                "CSWAP still static without device {k}"
            );
            k += w;
        }
    }
}
