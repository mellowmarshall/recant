//! Data-balanced 2LAL cells (issue #370; the research note on #295): the
//! per-cycle clock load of a 2LAL gate depends on its data through its
//! internal nodes (the AND's series node, the OR's hold node, the mux's
//! branch nodes) and the T-gates that conduct. A dummy of each AND/OR and
//! mux network, reading every input's complement, makes the charged
//! internal nodes and channels the same in number for every input tuple
//! ([`dummy`]; [`crate::lal2_chain::Chain::balanced`] adds them to every
//! stage). Buffers are balanced already: one of their two wires conducts
//! in every cycle.

use crate::lal2_chain::wire;
use crate::s2lal_gates::Rails;

/// The dummy of a gate wire `l` with inputs `ins` and output base `base`
/// (issue #370): the same network reading every input's complement (in
/// 2LAL the other wire), driving its own output node `<base>b<l>h`, which
/// nothing reads (its hold network and helper clamp keep it from
/// floating). In every cycle the gate and its dummy see the input tuples
/// `x` and `¬x`: the select and input T-gates that conduct, and the
/// internal nodes they charge, are then the same in number for every `x`
/// (the AND's `x`, the OR's `y`, the mux's branch nodes), and each input
/// wire drives the same gates as its complement.
pub fn dummy(ins: &[String], base: &str, l: u8) -> (Vec<String>, Rails) {
    let flip = |x: &String| match x.strip_prefix('~') {
        Some(y) => y.to_string(),
        None => format!("~{x}"),
    };
    let out = Rails {
        hat: wire(&format!("{base}b"), l),
        cup: String::new(),
    };
    (ins.iter().map(flip).collect(), out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lal2_chain::{Op, control};

    #[test]
    fn the_dummy_reads_every_inputs_other_wire() {
        let ins = vec!["a_".to_string(), "~b_".to_string()];
        let (flipped, out) = dummy(&ins, "g_f", 1);
        assert_eq!(flipped, ["~a_", "b_"]);
        assert_eq!(out.hat, "g_fb1h");
        // the control pair of each dummy input is the real input's other
        // symbol
        for (x, y) in ins.iter().zip(&flipped) {
            for l in 0..2u8 {
                assert_eq!(control(y, l), control(x, 1 - l));
            }
        }
    }

    #[test]
    fn a_balanced_and_charges_one_series_node_for_every_tuple() {
        // the AND wire's series node conducts from the clock when `a` is
        // 1 (real) or 0 (dummy): one T-gate on `a`'s wire 1 and one on its
        // wire 0 between the clock and a series node
        use crate::devices::{Device, Pair};
        use crate::lal2::Family;
        use crate::s2lal_gates::Netlist;
        let d = |m: &str| Device {
            model: m.into(),
            l: 2e-8,
            nfin: 1,
        };
        let pair = Pair {
            nmos: d("nmos_lvt"),
            pmos: d("pmos_lvt"),
        };
        let mut n = Netlist::new(&pair, false).of_family(Family::Lal2);
        let ins = vec!["a_".to_string(), "b_".to_string()];
        let r = Rails::of("g_f", 1);
        Op::And.build(&mut n, 1, &ins, 1, &r);
        let (di, dr) = dummy(&ins, "g_f", 1);
        Op::And.build(&mut n, 1, &di, 1, &dr);
        let clk = crate::clocks::hat(1);
        let gates: Vec<&str> = n
            .devices()
            .iter()
            .filter(|d| (d[0] == clk || d[2] == clk) && d[1].starts_with("a_"))
            .map(|d| d[1].as_str())
            .collect();
        assert!(
            gates.contains(&"a_1h") && gates.contains(&"a_0h"),
            "{gates:?}"
        );
    }

    /// The nodes the clock of `unit`'s gate on phase `ph` charges, by
    /// switch level, with the input signals `ins` at the values `x`: the
    /// devices gated by those inputs' wires conduct (an NMOS on a high
    /// wire, a PMOS on a low one); the enables and clamps are left out.
    fn charged(devs: &[[String; 4]], unit: &str, ph: usize, ins: &[&str], x: &[bool]) -> usize {
        use crate::lal2_chain::wire;
        let high: Vec<String> = ins
            .iter()
            .zip(x)
            .map(|(s, v)| wire(s, u8::from(*v)))
            .collect();
        let gated: Vec<String> = ins.iter().flat_map(|s| [wire(s, 0), wire(s, 1)]).collect();
        let mut nodes: Vec<String> = vec![format!("{}_{unit}", crate::clocks::hat(ph))];
        // grow the clock's component over the conducting channels
        loop {
            let before = nodes.len();
            for d in devs.iter().filter(|d| gated.contains(&d[1])) {
                let on = (d[3] == "0") == high.contains(&d[1]);
                if !on {
                    continue;
                }
                for (a, b) in [(&d[0], &d[2]), (&d[2], &d[0])] {
                    if nodes.contains(a) && !nodes.contains(b) {
                        nodes.push(b.clone());
                    }
                }
            }
            if nodes.len() == before {
                break;
            }
        }
        assert!(!nodes.iter().any(|n| n == "0"), "{unit}: a path to ground");
        nodes.len() - 1
    }

    #[test]
    fn balanced_gates_charge_the_same_nodes_for_every_tuple_on_both_sides() {
        use crate::devices::{Device, Pair};
        use crate::lal2_chain::{Kind, Op, polarity};
        use crate::lal2_prefix as px;
        let d = |m: &str| Device {
            model: m.into(),
            l: 2e-8,
            nfin: 1,
        };
        let pair = Pair {
            nmos: d("nmos_lvt"),
            pmos: d("pmos_lvt"),
        };
        for balanced in [false, true] {
            let mut chain = px::chain(&[[false; 7]; 2]);
            chain.balanced = balanced;
            let built = chain.build(&pair, None);
            let devs = built.netlist.devices();
            let mut uneven = 0;
            let mut ops = Vec::new();
            for sig in &chain.signals {
                let Kind::Stage { op, fwd, rev, .. } = &sig.kind else {
                    continue;
                };
                if *op == Op::Buf {
                    continue;
                }
                ops.push(*op);
                let k = sig.level.rem_euclid(8) as usize;
                for (ph, ins) in [(k, fwd), (k + 2, rev)] {
                    let names: Vec<&str> = ins.iter().map(|i| polarity(i).0).collect();
                    let counts: Vec<usize> = (0..1usize << names.len())
                        .map(|t| {
                            let x: Vec<bool> = (0..names.len()).map(|b| t >> b & 1 == 1).collect();
                            charged(devs, &sig.name, ph, &names, &x)
                        })
                        .collect();
                    assert!(counts.iter().all(|c| *c > 0), "{}: {counts:?}", sig.name);
                    let same = counts.iter().all(|c| *c == counts[0]);
                    if balanced {
                        assert!(same, "{} on φ{ph}: {counts:?}", sig.name);
                    }
                    uneven += usize::from(!same);
                }
            }
            // the slice has AND/OR, XOR and mux stages; without the
            // dummies every one of them charges a tuple-dependent set
            assert!(ops.contains(&Op::And) && ops.contains(&Op::Xor) && ops.contains(&Op::Mux));
            if !balanced {
                assert_eq!(uneven, 2 * ops.len(), "plain gates");
            }
        }
    }
}
