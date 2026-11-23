//! Issue #752 Tier 1: the shared-tree symmetric 2LAL gates
//! ([`recant_spice::lal2_symtree`]) at switch level, on every AND, XOR and
//! mux stage of the prefix slice (forward and reverse gates) and on
//! standalone gates with complemented inputs: the truth table, no short
//! and no floating node, the same charged nodes, conducting T-gates,
//! charged junctions and input gate load for every input tuple, and the
//! idle clamps.

use recant_spice::devices::{Device, Pair};
use recant_spice::lal2::Family;
use recant_spice::lal2_chain::{Chain, Kind, Op, polarity};
use recant_spice::lal2_prefix as px;
use recant_spice::lal2_symtree as st;
use recant_spice::s2lal_gates::Netlist;
use std::collections::HashMap;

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

fn is_n(d: &[String; 4]) -> bool {
    d[3] == "0"
}

/// The connected components of the conducting channels of `devs`, with a
/// device's gate level from `level` (`vdd` high, ground low).
fn components(devs: &[[String; 4]], level: &dyn Fn(&str) -> bool) -> HashMap<String, usize> {
    let mut id: HashMap<String, usize> = HashMap::new();
    let mut parent: Vec<usize> = Vec::new();
    let get = |x: &str, id: &mut HashMap<String, usize>, parent: &mut Vec<usize>| {
        *id.entry(x.to_string()).or_insert_with(|| {
            parent.push(parent.len());
            parent.len() - 1
        })
    };
    fn root(p: &mut [usize], mut x: usize) -> usize {
        while p[x] != x {
            p[x] = p[p[x]];
            x = p[x];
        }
        x
    }
    for d in devs {
        let (a, b) = (
            get(&d[0], &mut id, &mut parent),
            get(&d[2], &mut id, &mut parent),
        );
        let g = match d[1].as_str() {
            "vdd" => true,
            "0" => false,
            x => level(x),
        };
        if g == is_n(d) {
            let (ra, rb) = (root(&mut parent, a), root(&mut parent, b));
            parent[ra] = rb;
        }
    }
    id.iter()
        .map(|(k, &v)| (k.clone(), root(&mut parent, v)))
        .collect()
}

/// What one input tuple gives at switch level.
#[derive(Debug, PartialEq)]
struct Tuple {
    charged: usize,
    tgs: usize,
    junctions: (usize, usize),
}

/// Exhaust the input tuples of the shared-tree gate of `op` with inputs
/// `ins` and output base `base`, its clock node `clk` and clamp `cl`, in
/// `all` (the netlist's devices, enables included): every tuple's truth
/// value, no short, no floating node; the tuples' counts, which must agree.
fn exhaust(all: &[[String; 4]], op: Op, ins: &[String], base: &str, clk: &str, cl: &str) -> Tuple {
    let nodes = st::nodes(base);
    let gate: Vec<[String; 4]> = all
        .iter()
        .filter(|d| (nodes.contains(&d[0]) || nodes.contains(&d[2])) && !d[1].starts_with("ph"))
        .cloned()
        .collect();
    let mut names: Vec<&str> = ins.iter().map(|i| polarity(i).0).collect();
    names.dedup();
    let mut seen: Option<Tuple> = None;
    for t in 0..1usize << names.len() {
        let val = |n: &str| {
            names
                .iter()
                .position(|x| *x == n)
                .is_some_and(|b| t >> b & 1 == 1)
        };
        let x: Vec<bool> = ins
            .iter()
            .map(|i| val(polarity(i).0) != polarity(i).1)
            .collect();
        let level = |w: &str| {
            if w == cl {
                return false;
            }
            let (s, l) = w.split_at(w.len() - 2);
            match l {
                "1h" => val(s),
                "0h" => !val(s),
                _ => panic!("unexpected gate wire {w}"),
            }
        };
        let comp = components(&gate, &level);
        let (c, g) = (comp[clk], comp["0"]);
        assert_ne!(c, g, "{base} {x:?}: clock shorted to ground");
        for n in &nodes {
            let k = comp[n.as_str()];
            assert!(k == c || k == g, "{base} {x:?}: {n} floats");
        }
        let want = op.eval(&x);
        assert_eq!(comp[nodes[5].as_str()] == c, want, "{base} {x:?}: q1");
        assert_eq!(comp[nodes[4].as_str()] == c, !want, "{base} {x:?}: q0");
        let charged: Vec<&String> = nodes.iter().filter(|n| comp[n.as_str()] == c).collect();
        let tgs = gate
            .iter()
            .filter(|d| is_n(d) && d[1] != cl && level_on(&d[1], &level))
            .filter(|d| comp[d[0].as_str()] == c && comp[d[2].as_str()] == c)
            .count();
        let mut junctions = (0, 0);
        for d in all {
            let k = [&d[0], &d[2]]
                .iter()
                .filter(|x| charged.contains(x))
                .count();
            if is_n(d) {
                junctions.0 += k
            } else {
                junctions.1 += k
            }
        }
        let now = Tuple {
            charged: charged.len(),
            tgs,
            junctions,
        };
        match &seen {
            None => seen = Some(now),
            Some(s) => assert_eq!(*s, now, "{base} {x:?}"),
        }
    }
    seen.expect("a tuple")
}

fn level_on(g: &str, level: &dyn Fn(&str) -> bool) -> bool {
    g == "vdd" || (g != "0" && level(g))
}

/// The NMOS and PMOS gates on wire `w` among the devices of the gate of
/// base `base`.
fn load(all: &[[String; 4]], base: &str, w: &str) -> (usize, usize) {
    let nodes = st::nodes(base);
    let on = |d: &&[String; 4]| (nodes.contains(&d[0]) || nodes.contains(&d[2])) && d[1] == w;
    let n = all.iter().filter(on).filter(|d| is_n(d)).count();
    (n, all.iter().filter(on).count() - n)
}

/// The idle state (`č` high, clock and every input wire low): every node
/// clamped to ground, and no device channel tied to `vdd`.
fn idle(all: &[[String; 4]], base: &str, cl: &str) {
    let nodes = st::nodes(base);
    let comp = components(all, &|w| w == cl);
    for d in all {
        assert!(d[0] != "vdd" && d[2] != "vdd", "{base}: channel on vdd");
    }
    for n in &nodes {
        assert_eq!(comp[n.as_str()], comp["0"], "{n} idle");
    }
}

fn slice(symtree: bool, balanced: bool) -> Chain {
    let mut c = px::chain(&px::waves());
    (c.symtree, c.balanced) = (symtree, balanced);
    c
}

#[test]
fn symtree_fet_counts() {
    for (op, fets) in st::FETS {
        let mut n = Netlist::new(&pair(), false).of_family(Family::Lal2);
        let ins: Vec<String> = ["a_", "b_", "c_"][..op.arity()]
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert!(st::build(op, &mut n, 1, &ins, "q_"));
        assert_eq!(n.transistors(), fets, "{op:?}");
    }
    let mut n = Netlist::new(&pair(), false).of_family(Family::Lal2);
    assert!(!st::build(Op::Buf, &mut n, 1, &["a_".into()], "q_"));
    assert_eq!(n.transistors(), 0);
    let count = |s, b| slice(s, b).build(&pair(), None).netlist.transistors();
    assert_eq!((count(true, false), count(false, false)), (556, 626));
    assert_eq!(count(false, true), 1092);
}

#[test]
fn symtree_prefix_stages_are_exact_and_balanced_for_every_tuple() {
    let c = slice(true, false);
    let b = c.build(&pair(), None);
    let all = b.netlist.devices();
    let mut gates = 0;
    for s in &c.signals {
        let Kind::Stage { op, fwd, rev, .. } = &s.kind else {
            continue;
        };
        if !st::shared(*op) {
            continue;
        }
        let k = s.level.rem_euclid(8) as usize;
        let [f, v] = recant_spice::lal2_chain::internals(&s.name);
        for (ph, ins, base) in [(k, fwd, &f), (k + 2, rev, &v)] {
            let clk = format!("ph{}_{}", ph % 8, s.name);
            let cl = format!("cl{}_{}", ph % 8, s.name);
            let got = exhaust(all, *op, ins, base, &clk, &cl);
            let junctions = if *op == Op::And { (12, 9) } else { (14, 11) };
            let want = Tuple {
                charged: 3,
                tgs: 3,
                junctions,
            };
            assert_eq!(got, want, "{base}");
            for (i, x) in ins.iter().enumerate() {
                let one = load(all, base, &format!("{x}1h"));
                assert_eq!(one, load(all, base, &format!("{x}0h")), "{base} {x}");
                let wide = *op == Op::Xor && i == 1;
                assert_eq!(one, if wide { (4, 4) } else { (2, 2) }, "{base} {x}");
            }
            idle(all, base, &cl);
            gates += 1;
        }
    }
    assert_eq!(gates, 14, "7 combinational stages, both sides");
}

#[test]
fn symtree_gates_with_complemented_inputs() {
    for (op, ins) in [
        (Op::And, vec!["~a_", "b_"]),
        (Op::And, vec!["a_", "~b_"]),
        (Op::Xor, vec!["~a_", "~b_"]),
        (Op::Xor, vec!["a_", "~b_"]),
        (Op::Mux, vec!["~a_", "b_", "~c_"]),
        (Op::Mux, vec!["a_", "~b_", "c_"]),
    ] {
        let ins: Vec<String> = ins.iter().map(|s| s.to_string()).collect();
        let mut n = Netlist::new(&pair(), false).of_family(Family::Lal2);
        assert!(st::build(op, &mut n, 2, &ins, "q_"));
        let got = exhaust(n.devices(), op, &ins, "q_", "ph2", "cl2");
        assert_eq!((got.charged, got.tgs), (3, 3), "{op:?} {ins:?}");
        for x in &ins {
            let x = polarity(x).0;
            let one = load(n.devices(), "q_", &format!("{x}1h"));
            assert_eq!(one, load(n.devices(), "q_", &format!("{x}0h")));
        }
        idle(n.devices(), "q_", "cl2");
    }
}

#[test]
fn symtree_chain_refuses_null_inputs() {
    let c = slice(true, false);
    c.check().unwrap();
    let mut bad = c.clone();
    let a = bad.signals.iter_mut().find(|s| s.name == "pn_").unwrap();
    a.values[3] = None;
    let e = bad.check().unwrap_err();
    assert!(
        e.contains("symtree input pn_ has no value in wave 2"),
        "{e}"
    );
    // the plain chain reports the value instead
    bad.symtree = false;
    assert!(!bad.check().unwrap_err().contains("symtree"));
}

#[test]
#[should_panic(expected = "chain cannot enable both balanced dummies and symtree")]
fn symtree_and_balanced_are_exclusive() {
    let _ = slice(true, true).build(&pair(), None);
}

#[test]
#[should_panic(expected = "symtree chain has null input")]
fn symtree_build_refuses_null_inputs() {
    let mut bad = slice(true, false);
    bad.signals
        .iter_mut()
        .find(|s| s.name == "pn_")
        .unwrap()
        .values[3] = None;
    let _ = bad.build(&pair(), None);
}
