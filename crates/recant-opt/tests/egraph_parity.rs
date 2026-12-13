//! The e-graph and equality saturation of #1972 against the code before
//! it, on the update operands of the real programs.

#[path = "support/egraph_corpus.rs"]
mod egraph_corpus;
#[path = "support/egraph_ref.rs"]
mod egraph_ref;
#[path = "support/saturate_ref.rs"]
mod saturate_ref;

use egraph_corpus::{operands, programs};
use egraph_ref::RefGraph;
use recant_ast::ast::Spelled;
use recant_meter::{Unit, measure};
use recant_mir::ir::{BinOp, Expr, ShiftOp};
use recant_opt::egraph::{EGraph, Node, OpIndex};
use recant_opt::pattern::{Pat, Rule};
use recant_opt::pipeline;
use recant_opt::rules::rules;
use recant_opt::saturate::{BOUNDS, Bounds, Stop, saturate_within, search};

fn same(g: &EGraph, r: &RefGraph, what: &str) {
    assert_eq!(g.size(), r.size(), "{what}: size");
    assert_eq!(g.conflict, r.conflict, "{what}: conflict");
    for a in 0..g.size() {
        assert_eq!(g.find(a), r.find(a), "{what}: class of {a}");
    }
    assert_eq!(g.classes(), r.classes(), "{what}: classes");
    for a in g.classes() {
        assert_eq!(g.nodes(a), r.nodes(a), "{what}: nodes of {a}");
        assert_eq!(g.facts(a), r.facts(a), "{what}: facts of {a}");
    }
}

fn both(e: &Expr, rs: &[Rule], b: &Bounds, what: &str) -> (EGraph, RefGraph, Stop) {
    let (mut g, mut r) = (EGraph::new(), RefGraph::default());
    assert_eq!(g.add_expr(e), r.add_expr(e), "{what}: root");
    let (stop, work) = measure(|| saturate_within(&mut g, rs, b));
    let (was, before) = measure(|| saturate_ref::saturate_within(&mut r, rs, b));
    assert_eq!(stop, was, "{what}: stop");
    assert_eq!(
        work.get(Unit::Egraph),
        before.get(Unit::Egraph),
        "{what}: meter"
    );
    same(&g, &r, what);
    (g, r, stop)
}

fn largest(n: usize) -> Vec<Expr> {
    let mut ops: Vec<(usize, Expr)> = operands(&programs())
        .into_iter()
        .map(|e| {
            let mut g = EGraph::new();
            g.add_expr(&e);
            saturate_within(&mut g, rules(), &BOUNDS);
            (g.size(), e)
        })
        .collect();
    ops.sort_by_key(|(size, _)| std::cmp::Reverse(*size));
    ops.into_iter().take(n).map(|(_, e)| e).collect()
}

fn fnv(h: u64, bytes: &[u8]) -> u64 {
    bytes.iter().fold(h, |h, b| {
        (h ^ u64::from(*b)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

#[test]
fn every_real_operand_saturates_as_before() {
    let ops = operands(&programs());
    assert!(ops.len() >= 600, "the operands: {}", ops.len());
    let stops: Vec<Stop> = ops
        .iter()
        .enumerate()
        .map(|(i, e)| both(e, rules(), &BOUNDS, &format!("operand {i}")).2)
        .collect();
    for s in [Stop::Saturated, Stop::Iterations, Stop::Nodes] {
        assert!(stops.contains(&s), "no operand stops by {s:?}");
    }
}

#[test]
fn each_bound_stops_as_before() {
    let wrong = Rule::parse(
        "wrong-mul-pow2",
        "(?x * $c)",
        "(?x << (ctz($c) + 1))",
        &["(($c & ($c - 1)) == 0)"],
    )
    .expect("a rule");
    let with_wrong: Vec<Rule> = rules().iter().cloned().chain([wrong]).collect();
    let bounds = [
        (0, 6000, 200_000),
        (1, 6000, 200_000),
        (2, 6000, 200_000),
        (8, 0, 200_000),
        (8, 300, 200_000),
        (8, 6000, 0),
        (8, 6000, 1),
        (8, 6000, 700),
    ];
    let mut stops = Vec::new();
    for (i, e) in largest(12).iter().enumerate() {
        for (iters, nodes, matches) in bounds {
            let b = Bounds {
                iters,
                nodes,
                matches,
            };
            let what = format!("operand {i} within {b:?}");
            stops.push(both(e, rules(), &b, &what).2);
            stops.push(both(e, &with_wrong, &b, &format!("{what}, wrong")).2);
        }
    }
    for s in [
        Stop::Saturated,
        Stop::Iterations,
        Stop::Nodes,
        Stop::Matches,
        Stop::Conflict,
    ] {
        assert!(stops.contains(&s), "no saturation stops by {s:?}");
    }
}

#[test]
fn search_finds_what_it_found_before() {
    let caps = [0, 1, 2, 7, 64, usize::MAX];
    for (i, e) in largest(6).iter().enumerate() {
        let one = Bounds { iters: 1, ..BOUNDS };
        let (mut g, mut r, _) = both(e, rules(), &one, &format!("operand {i}"));
        let mut states = vec![(g.clone(), r.clone())];
        let classes = g.classes();
        for pair in classes.windows(2).step_by(5) {
            assert_eq!(g.union(pair[0], pair[1]), r.union(pair[0], pair[1]));
        }
        same(&g, &r, &format!("operand {i}, unions"));
        states.push((g, r));
        for (k, (g, r)) in states.iter().enumerate() {
            for rule in rules() {
                for cap in caps {
                    assert_eq!(
                        search(g, rule, cap),
                        saturate_ref::search(r, rule, cap),
                        "operand {i}, state {k}, {}, cap {cap}",
                        rule.name
                    );
                }
            }
        }
    }
}

#[test]
fn rules_beyond_the_inline_slots_saturate_as_before() {
    let wide = Rule::parse(
        "xor-reassociate-five",
        "(((?a ^ ?b) ^ ?c) ^ (?d ^ ?e))",
        "(?a ^ (?b ^ (?c ^ (?d ^ ?e))))",
        &[],
    )
    .expect("a rule");
    assert_eq!(wide.vars.len(), 5);
    let all: Vec<Rule> = rules().iter().cloned().chain([wide.clone()]).collect();
    let b = Bounds {
        iters: 3,
        nodes: 1500,
        ..BOUNDS
    };
    let mut matched = 0;
    for (i, e) in operands(&programs()).iter().enumerate() {
        let (g, _, _) = both(e, &all, &b, &format!("operand {i}"));
        matched += search(&g, &wide, usize::MAX).len();
    }
    assert!(matched > 0, "the five-variable rule never matched");
}

#[test]
fn op_index_lists_each_class_by_operator() {
    let mut pats: Vec<Pat> = BinOp::ALL
        .iter()
        .map(|op| Pat::Bin(*op, Box::new(Pat::Var(0)), Box::new(Pat::Var(1))))
        .collect();
    let shift = |op| Pat::Shift(op, Box::new(Pat::Var(0)), Box::new(Pat::Param(0)));
    pats.extend(ShiftOp::ALL.iter().map(|op| shift(*op)));
    pats.extend([
        Pat::Not(Box::new(Pat::Var(0))),
        Pat::Var(0),
        Pat::Param(0),
        Pat::Lit(0),
        Pat::Ctz(Box::new(Pat::Param(0))),
    ]);
    let mut index = OpIndex::default();
    for e in largest(4) {
        let mut g = EGraph::new();
        g.add_expr(&e);
        for iters in 0..3 {
            saturate_within(&mut g, rules(), &Bounds { iters, ..BOUNDS });
            index.rebuild_from(&g);
            for p in &pats {
                let roots = |n: &Node| match (p, n) {
                    (Pat::Bin(op, _, _), Node::Bin(o, _, _)) => op == o,
                    (Pat::Shift(op, _, _), Node::Shift(o, _, _)) => op == o,
                    (Pat::Not(_), Node::Not(_)) => true,
                    (Pat::Bin(..) | Pat::Shift(..) | Pat::Not(_), _) => false,
                    _ => true,
                };
                let want: Vec<usize> = g
                    .classes()
                    .into_iter()
                    .filter(|a| g.nodes(*a).iter().any(roots))
                    .collect();
                assert_eq!(index.classes_for(p), want.as_slice(), "{p:?}");
            }
        }
    }
}

#[test]
fn the_passes_give_what_they_gave_before() {
    let (mut digest, mut charged) = (0xcbf2_9ce4_8422_2325, 0);
    for p in programs() {
        let ((out, report), work) = measure(|| pipeline::optimize(&p.module));
        charged += work.get(Unit::Egraph);
        digest = fnv(digest, p.name.as_bytes());
        digest = fnv(digest, recant_mir::print::print(&out).as_bytes());
        digest = fnv(digest, format!("{:?}", report.updates).as_bytes());
    }
    assert_eq!((digest, charged), (0xc54c_946a_939f_7ee7, 1_394_344));
}
