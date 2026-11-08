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
}
