//! The e-graph pass (`recant_opt::updates`, issue #152) and the passes of
//! `--opt` in order (`recant_opt::pipeline`) on the real programs,
//! without the solver: what they keep, the operation counts, and every
//! saturated e-graph against the interpreter. The optimized programs run
//! as the originals in `optimized.rs`; the certificates are in
//! `egraph_certs.rs`.

use crate::support::opt_programs::{
    EGRAPH_CANDIDATES, EGRAPH_CHANGED, EGRAPH_COUNTS, EGRAPH_KEPT, OPERANDS, PIPELINE_CHANGED,
    PIPELINE_COUNTS, STOPS, real_programs,
};
use crate::support::words;
use recant_mir::eval::eval;
use recant_mir::ir::{BinOp, Expr, Instr, ShiftOp, Value};
use recant_mir::wf;
use recant_opt::cost;
use recant_opt::egraph::EGraph;
use recant_opt::extract::{Choice, cheapest, term};
use recant_opt::pass::{self, Place};
use recant_opt::pattern::Rule;
use recant_opt::pipeline;
use recant_opt::rules::rules;
use recant_opt::saturate::{BOUNDS, Bounds, MAX_NODES, Stop, saturate, saturate_within};
use recant_opt::updates::{self, Refused, admit, rewrite};
use std::collections::HashMap;
use std::sync::Arc;

/// The table of the e-graph pass, and of both passes in order, on every
/// real program: operands saturated, rewrites kept, R-MIR word operations
/// and PISA-T instructions before, after the e-graph pass, and after both.
/// Every kept rewrite lowers the cost; every candidate is well formed;
/// saturation stops for each reason as often as `support::STOPS` says,
/// and no e-graph grows past twice `MAX_NODES`. The order of `--opt`: the
/// e-graph pass run again after both keeps nothing, and the linear pass
/// first gives no fewer PISA-T instructions (ties since #632).
#[test]
#[ignore = "tier2"]
fn tier2_the_egraph_pass_on_every_real_program() {
    let _budget = recant_meter_budgets::budget!();
    let (mut operands, mut candidates, mut kept, mut changed, mut both) = (0, 0, 0, 0, 0);
    let (mut sums, mut piped) = ([0usize; 4], [0usize; 2]);
    let (mut stops, mut linear_first) = ([0usize; 4], 0);
    println!(
        "| program | operands | not saturated | kept | R-MIR ops | PISA-T | both passes: R-MIR, PISA-T |"
    );
    println!("|---|---|---|---|---|---|---|");
    let programs = real_programs();
    let mut order: Vec<usize> = (0..programs.len()).collect();
    order.sort_by_key(|&i| {
        std::cmp::Reverse(
            programs[i]
                .module
                .main
                .blocks
                .iter()
                .map(|b| b.body.len())
                .sum::<usize>(),
        )
    });
    let per_ord = recant_smt::cert_par::each(&order, |&idx| {
        let p = &programs[idx];
        let mut seen = 0;
        let (o, log) = updates::optimize_with(&p.module, &mut |_, after| {
            assert!(
                wf::check(after).is_ok(),
                "{}: a candidate is well formed",
                p.name
            );
            seen += 1;
        });
        let (q, _) = pipeline::optimize(&p.module);
        let cost = |m| cost::of(m).unwrap_or_else(|| panic!("{}: not well formed", p.name));
        let (before, after, last) = (cost(&p.module), cost(&o), cost(&q));
        let k = log.iter().filter(|r| r.accepted).count();
        let mut local_stops = [0usize; 4];
        for r in &log {
            let at = [
                Stop::Saturated,
                Stop::Iterations,
                Stop::Nodes,
                Stop::Matches,
            ]
            .iter();
            let i = at.into_iter().position(|s| *s == r.stop);
            local_stops[i.unwrap_or_else(|| panic!("{}: {:?}", p.name, r.stop))] += 1;
            assert!(r.nodes < 2 * MAX_NODES, "{}: {} nodes", p.name, r.nodes);
        }
        let again = updates::optimize(&q).1;
        assert!(again.iter().all(|r| !r.accepted), "{}: kept again", p.name);
        let other = updates::optimize(&pass::optimize(&p.module).0).0;
        let lf = cost(&other).pisa.expect("compiles");
        assert!(
            log.iter()
                .filter(|r| r.accepted)
                .all(|r| r.after.is_some_and(|c| c.improves(&r.before))),
            "{}",
            p.name
        );
        assert_eq!(k > 0, o != p.module, "{}", p.name);
        let pisa = |c: cost::Cost| c.pisa.expect("compiles");
        let open = log.iter().filter(|r| r.stop != Stop::Saturated).count();
        let row = format!(
            "| {} | {} | {open} | {k} | {} → {} | {} → {} | {}, {} |",
            p.name,
            log.len(),
            before.rmir,
            after.rmir,
            pisa(before),
            pisa(after),
            last.rmir,
            pisa(last)
        );
        (
            row,
            [before.rmir, after.rmir, pisa(before), pisa(after)],
            [last.rmir, pisa(last)],
            local_stops,
            lf,
            log.len(),
            seen,
            k,
            usize::from(q != p.module),
        )
    });
    let mut indexed: Vec<_> = order.into_iter().zip(per_ord).collect();
    indexed.sort_by_key(|(i, _)| *i);
    let per = indexed.into_iter().map(|(_, r)| r);
    for (row, s_add, p_add, st_add, lf, ops, seen, k, b_add) in per {
        println!("{row}");
        for (s, v) in sums.iter_mut().zip(s_add) {
            *s += v;
        }
        piped[0] += p_add[0];
        piped[1] += p_add[1];
        for (s, v) in stops.iter_mut().zip(st_add) {
            *s += v;
        }
        linear_first += lf;
        operands += ops;
        candidates += seen;
        kept += k;
        changed += usize::from(k > 0);
        both += b_add;
    }
    println!(
        "| all | {operands} | | {kept} | {} → {} | {} → {} | {}, {} |",
        sums[0], sums[1], sums[2], sums[3], piped[0], piped[1]
    );
    assert_eq!(
        (operands, candidates, kept, changed, both),
        (
            OPERANDS,
            EGRAPH_CANDIDATES,
            EGRAPH_KEPT,
            EGRAPH_CHANGED,
            PIPELINE_CHANGED
        )
    );
    assert_eq!((sums, piped), (EGRAPH_COUNTS, PIPELINE_COUNTS));
    assert_eq!(stops, STOPS);
    assert!(
        piped[1] <= linear_first,
        "{} against {linear_first}",
        piped[1]
    );
}

/// Every operand of every real program, saturated: on sampled words
/// (random, and small ones, so the lifter's selects take each branch),
/// every node of a class gives the class's word on the interpreter (each
/// node built from its operands' cheapest terms); the root's word is the
/// operand's; and what the e-graph knows of each class is true: its word,
/// its zero bits, and its guard (0 when the guard's word is not a key).
#[test]
fn every_saturated_class_agrees_with_the_interpreter() {
    let mut classes = 0;
    for p in real_programs() {
        let vars = p.module.vars.len();
        for place in Place::all(&p.module) {
            for b in &place.of(&p.module).blocks {
                for i in &b.body {
                    let Instr::Update { e, .. } = i else { continue };
                    if matches!(e, Expr::Val(_)) {
                        continue;
                    }
                    classes += agrees(&p.name, e, vars);
                }
            }
        }
    }
    assert!(classes > 0);
    println!("{classes} classes checked");
}

/// [`every_saturated_class_agrees_with_the_interpreter`] for one operand;
/// gives the classes checked.
fn agrees(name: &str, e: &Expr, vars: usize) -> usize {
    let mut g = EGraph::new();
    let root = g.add_expr(e);
    assert_ne!(saturate(&mut g, rules()), Stop::Conflict, "{name}");
    let best = cheapest(&g, vars);
    let mut values = Vec::new();
    e.each_value(&mut |v| values.push(v));
    let rand = words(16 * (values.len() + 1), values.len() as u64 + 7);
    for (s, chunk) in rand.chunks_exact(values.len().max(1)).take(16).enumerate() {
        let env: HashMap<Value, u32> = values
            .iter()
            .zip(chunk)
            .map(|(v, w)| (*v, if s % 2 == 0 { *w } else { w % 40 }))
            .collect();
        let at = |t: &Expr| eval(t, &|v| env.get(&v).copied()).expect("reads the operand's values");
        let word_of = |a| at(&best[&g.find(a)].2);
        assert_eq!(word_of(root), at(e), "{name}: the root");
        for a in g.classes() {
            let w = word_of(a);
            for n in g.nodes(a) {
                let t = term(&g, &best, n).expect("every class has a term");
                assert_eq!(at(&t), w, "{name}: {n:?} in class {a}");
            }
            let f = g.facts(a);
            assert!(f.word.is_none_or(|k| k == w), "{name}: class {a}'s word");
            assert_eq!(w & f.zeros, 0, "{name}: class {a}'s zero bits");
            if let Some(gd) = &f.guard
                && !gd.keys.contains(&word_of(gd.on))
            {
                assert_eq!(w, 0, "{name}: class {a}'s guard");
            }
        }
    }
    g.classes().len()
}

/// Near misses of the pass's own checks, at every operand of every real
/// program: the operand with its words changed (`e ^ 1`) is refused by
/// the sampled check, and the operand at a higher cost (`(e ^ 1) ^ 1`,
/// the same words) by the cost rule.
fn check_wrong_operands(programs: &[crate::support::opt_programs::Real], step: usize) -> usize {
    let flip = |e: Expr| Expr::Bin(BinOp::Xor, Box::new(e), Box::new(Expr::Lit(1)));
    let mut offsets = Vec::with_capacity(programs.len());
    let mut total = 0usize;
    for p in programs {
        offsets.push(total);
        for place in Place::all(&p.module) {
            for b in &place.of(&p.module).blocks {
                for i in &b.body {
                    if let Instr::Update { e, .. } = i
                        && !matches!(e, Expr::Val(_))
                    {
                        total += 1;
                    }
                }
            }
        }
    }
    let mut items: Vec<_> = programs.iter().zip(offsets).collect();
    items.sort_by_key(|(p, _)| {
        std::cmp::Reverse(
            p.module
                .main
                .blocks
                .iter()
                .map(|b| b.body.len())
                .sum::<usize>(),
        )
    });
    recant_smt::cert_par::each(&items, |(p, start_idx)| {
        let (mut idx, mut checked) = (*start_idx, 0usize);
        let before = cost::costed(&p.module).expect("well formed");
        for place in Place::all(&p.module) {
            for (k, b) in place.of(&p.module).blocks.iter().enumerate() {
                for (at, i) in b.body.iter().enumerate() {
                    let Instr::Update { e, .. } = i else { continue };
                    if matches!(e, Expr::Val(_)) {
                        continue;
                    }
                    if idx == 0 || idx % step == 0 {
                        for (t, want) in [
                            (flip(e.clone()), Refused::Differs),
                            (flip(flip(e.clone())), Refused::Costs),
                        ] {
                            let c = rewrite(&p.module, place, k, at, &Choice::Operand(t))
                                .expect("an update");
                            assert_eq!(admit(&before, &c).1, Err(want), "{} {i:?}", p.name);
                        }
                        checked += 1;
                    }
                    idx += 1;
                }
            }
        }
        checked
    })
    .into_iter()
    .sum()
}

#[test]
#[ignore = "tier2"]
fn tier2_wrong_or_costlier_operands_are_refused() {
    let _budget = recant_meter_budgets::budget!();
    let operands = check_wrong_operands(&real_programs(), 1);
    assert_eq!(operands, OPERANDS);
}

/// Tier 1 representative: every 10th non-variable operand on a sample of real programs.
#[test]
fn wrong_or_costlier_operands_sample_is_refused() {
    let checked = check_wrong_operands(&crate::lift_checker_cases::sample_real_programs(), 10);
    assert!(checked > 0);
}

/// A wrong rule (`x * 2^k` as `x << (k + 1)`) next to the real ones gives
/// some real operand's e-graph two words in one class: saturation stops
/// with a conflict, and the pass extracts nothing from it.
#[test]
fn a_wrong_rule_gives_a_conflict() {
    let wrong = Rule::parse(
        "wrong-mul-pow2",
        "(?x * $c)",
        "(?x << (ctz($c) + 1))",
        &["(($c & ($c - 1)) == 0)"],
    )
    .expect("a rule");
    let all: Vec<Rule> = rules().iter().cloned().chain([wrong]).collect();
    let conflicts = operands()
        .iter()
        .filter(|(_, e)| {
            let mut g = EGraph::new();
            g.add_expr(e);
            saturate(&mut g, &all) == Stop::Conflict
        })
        .count();
    assert!(conflicts > 0, "no conflict");
}

/// Every operand of every real program that the pass saturates, with
/// its program's name.
fn operands() -> Vec<(String, Expr)> {
    let mut out = Vec::new();
    for p in real_programs() {
        for place in Place::all(&p.module) {
            for b in &place.of(&p.module).blocks {
                for i in &b.body {
                    if let Instr::Update { e, .. } = i
                        && !matches!(e, Expr::Val(_))
                    {
                        out.push((p.name.clone(), e.clone()));
                    }
                }
            }
        }
    }
    out
}

/// Which subterm a near miss changes.
type Hit<'a> = &'a dyn Fn(&Expr) -> bool;
/// What it puts there.
type With<'a> = &'a dyn Fn(&Expr) -> Expr;

/// `e` with its first subterm that `hit` takes replaced by `with` of it.
fn replaced(e: &Expr, hit: Hit, with: With) -> Option<Expr> {
    if hit(e) {
        return Some(with(e));
    }
    let b = |x: &Expr| Box::new(x.clone());
    match e {
        Expr::Lit(_) | Expr::Val(_) => None,
        Expr::Bin(op, x, y) => match replaced(x, hit, with) {
            Some(x) => Some(Expr::Bin(*op, Box::new(x), b(y))),
            None => replaced(y, hit, with).map(|y| Expr::Bin(*op, b(x), Box::new(y))),
        },
        Expr::Not(x) => replaced(x, hit, with).map(|x| Expr::Not(Box::new(x))),
        Expr::Shift(op, x, k) => replaced(x, hit, with).map(|x| Expr::Shift(*op, Box::new(x), *k)),
    }
}

/// Near misses that need the sampled check's small words and its fills,
/// on `ops_shift8`'s real operands, its shifts by a value (#367): the
/// 8-bit `shl`'s mask dropped (`(a * m) & 255` as `a * m`, which differs
/// only when the product passes bit 7), and the `ashr`'s sign word dropped
/// from its turned word (`a ^ s` as `a`, `s = (0 - (a >> 7)) & 255`, which
/// differs only when bit 7 of `a` is set). Each is refused.
#[test]
fn near_misses_only_small_words_catch_are_refused() {
    let p = real_programs()
        .into_iter()
        .find(|p| p.name.ends_with("ops_shift8"))
        .expect("ops_shift8 lifts");
    let before = cost::costed(&p.module).expect("well formed");
    let masked = |x: &Expr| {
        matches!(x, Expr::Bin(BinOp::And, a, k)
            if matches!(**a, Expr::Bin(BinOp::Mul, ..)) && **k == Expr::Lit(255))
    };
    let sign = |x: &Expr| {
        matches!(x, Expr::Bin(BinOp::Xor, _, s)
            if matches!(&**s, Expr::Bin(BinOp::And, n, k)
                if **k == Expr::Lit(255)
                    && matches!(&**n, Expr::Bin(BinOp::Sub, z, h)
                        if **z == Expr::Lit(0) && matches!(**h, Expr::Shift(ShiftOp::Right, _, 7)))))
    };
    let first = |x: &Expr| match x {
        Expr::Bin(_, a, _) => (**a).clone(),
        _ => x.clone(),
    };
    let misses: [(Hit, With); 2] = [(&masked, &first), (&sign, &first)];
    for (hit, with) in misses {
        let mut found = 0;
        for (k, b) in p.module.main.blocks.iter().enumerate() {
            for (at, i) in b.body.iter().enumerate() {
                let Instr::Update { e, .. } = i else { continue };
                let Some(t) = replaced(e, hit, with) else {
                    continue;
                };
                let c =
                    rewrite(&p.module, Place::Main, k, at, &Choice::Operand(t)).expect("an update");
                assert_eq!(admit(&before, &c).1, Err(Refused::Differs), "{i:?}");
                found += 1;
            }
        }
        assert!(found > 0, "the near miss has an operand");
    }
}

/// `expressions.rc` with the operand of its first update (`t0 ^= ...`)
/// replaced by `e`, built from the block's head values `x`, `y` and `t1`.
fn with_operand(
    e: &dyn Fn(Expr, Expr, Expr) -> Expr,
) -> (crate::support::opt_programs::Real, Expr) {
    let mut p = real_programs()
        .into_iter()
        .find(|p| p.name == "expressions.rc")
        .expect("the example");
    let b = Arc::make_mut(&mut p.module.main.blocks[0]);
    let h = b.head.values().to_vec();
    let t = e(Expr::Val(h[0]), Expr::Val(h[1]), Expr::Val(h[3]));
    let Instr::Update { e: old, .. } = &mut b.body[0] else {
        panic!("the first instruction is an update");
    };
    *old = t.clone();
    (p, t)
}

/// `(x == k) * y | (x == k) * t1`: the two terms are guarded by one class
/// with the same key, so they are not disjoint, and the `|` must stay a
/// `|` (it is `^` or `+` only when `y` and `t1` share no bit). The
/// e-graph does not call them disjoint, and the program the pass gives
/// runs as the original on the interpreter, from starts where `x` is `k`
/// and `y`, `t1` share bits. The wrong rewrite `(y + t1) * (x == k)` is
/// refused by the sampled check (it needs `k` among the sampled words).
#[test]
fn terms_with_one_guard_key_are_not_disjoint() {
    const K: u32 = 0x1234;
    let b = |e: Expr| Box::new(e);
    let eq = |x: &Expr| Expr::Bin(BinOp::Eq, b(x.clone()), b(Expr::Lit(K)));
    let term = |x: &Expr, v: Expr| Expr::Bin(BinOp::Mul, b(eq(x)), b(v));
    let (p, e) = with_operand(&|x, y, t1| Expr::Bin(BinOp::Or, b(term(&x, y)), b(term(&x, t1))));
    let mut g = EGraph::new();
    let Expr::Bin(_, l, r) = &e else {
        unreachable!("built as a `|`")
    };
    let (cl, cr) = (g.add_expr(l), g.add_expr(r));
    g.add_expr(&e);
    assert_ne!(saturate(&mut g, rules()), Stop::Conflict);
    assert!(!g.disjoint(cl, cr), "one key on both sides");
    let (o, _) = updates::optimize(&p.module);
    let (a, c) = (
        wf::check(&p.module).expect("checked"),
        wf::check(&o).expect("checked"),
    );
    let n = p.module.vars.len();
    for (y, t1) in [(1, 1), (0xff, 0x0f), (u32::MAX, 0x8000_0001)] {
        let mut st = vec![0; n];
        (st[0], st[1], st[3]) = (K, y, t1);
        let run = |m| recant_mir::interp::run(m, recant_mir::ir::Dir::Forward, 64, 64, &st);
        assert_eq!(run(&c), run(&a), "from {st:x?}");
    }
    let before = cost::costed(&p.module).expect("well formed");
    let Expr::Bin(_, _, rt) = &e else {
        unreachable!("built as a `|`")
    };
    let Expr::Bin(_, _, t1) = &**rt else {
        unreachable!("a product")
    };
    let Expr::Bin(_, lt, _) = &e else {
        unreachable!("built as a `|`")
    };
    let Expr::Bin(_, x_eq, y) = &**lt else {
        unreachable!("a product")
    };
    let wrong = Expr::Bin(
        BinOp::Mul,
        b(Expr::Bin(BinOp::Add, y.clone(), t1.clone())),
        x_eq.clone(),
    );
    let cand = rewrite(&p.module, Place::Main, 0, 0, &Choice::Operand(wrong)).expect("an update");
    assert_eq!(admit(&before, &cand).1, Err(Refused::Differs));
}

/// Each bound stops saturation, on the real-program operand whose e-graph
/// grows largest in two rounds: one round gives `Iterations`; a small node
/// bound gives `Nodes`, with no more than twice that many nodes; a small
/// match bound gives `Matches`. (Since #608 stepped variable funnel shifts,
/// no straight-line operand is a 32-term shift sum; the small bounds are
/// 300 nodes and 100 matches, and under `BOUNDS` no real operand stops on
/// `Nodes`: `support::STOPS`.)
#[test]
fn each_bound_stops_saturation() {
    let run_on = |e: &Expr, b: Bounds| {
        let mut g = EGraph::new();
        g.add_expr(e);
        (saturate_within(&mut g, rules(), &b), g.size())
    };
    let (name, e) = operands()
        .into_iter()
        .filter(|(n, _)| n == "lifted kernels::ops_unsigned")
        .max_by_key(|(_, e)| run_on(e, BOUNDS).1)
        .expect("ops_unsigned operand");
    let run = |b: Bounds| run_on(&e, b);
    let iters = run(Bounds { iters: 1, ..BOUNDS });
    assert_eq!(iters.0, Stop::Iterations, "{name}");
    let nodes = run(Bounds {
        nodes: 300,
        ..BOUNDS
    });
    assert_eq!(nodes.0, Stop::Nodes, "{name}");
    assert!(nodes.1 < 600, "{name}: {} nodes", nodes.1);
    let matches = run(Bounds {
        matches: 100,
        ..BOUNDS
    });
    assert_eq!(matches.0, Stop::Matches, "{name}");
}
