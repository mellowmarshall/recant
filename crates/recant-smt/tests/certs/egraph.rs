//! The e-graph pass (`recant_opt::updates`, issue #152) and the passes of
//! `--opt` in order (`recant_opt::pipeline`) on the real programs,
//! without the solver: what they keep, the operation counts, and every
//! saturated e-graph against the interpreter. The optimized programs run
//! as the originals in `optimized.rs`; the certificates are in
//! `egraph_certs.rs`.

use crate::support::{
    EGRAPH_CANDIDATES, EGRAPH_CHANGED, EGRAPH_COUNTS, EGRAPH_KEPT, OPERANDS, PIPELINE_CHANGED,
    PIPELINE_COUNTS, real_programs, words,
};
use recant_mir::eval::eval;
use recant_mir::ir::{BinOp, Expr, Instr, Value};
use recant_mir::wf;
use recant_opt::cost;
use recant_opt::egraph::EGraph;
use recant_opt::extract::{Choice, cheapest, term};
use recant_opt::pass::Place;
use recant_opt::pipeline;
use recant_opt::rules::rules;
use recant_opt::saturate::{Stop, saturate};
use recant_opt::updates::{self, Refused, admit, rewrite};
use std::collections::HashMap;

/// The table of the e-graph pass, and of both passes in order, on every
/// real program: operands saturated, rewrites kept, R-MIR word operations
/// and PISA-T instructions before, after the e-graph pass, and after both.
/// Every kept rewrite lowers the cost; every candidate is well formed.
#[test]
fn the_egraph_pass_on_every_real_program() {
    let (mut operands, mut candidates, mut kept, mut changed, mut both) = (0, 0, 0, 0, 0);
    let (mut sums, mut piped) = ([0usize; 4], [0usize; 2]);
    println!(
        "| program | operands | not saturated | kept | R-MIR ops | PISA-T | both passes: R-MIR, PISA-T |"
    );
    println!("|---|---|---|---|---|---|---|");
    for p in real_programs() {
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
        assert!(log.iter().all(|r| r.stop != Stop::Conflict), "{}", p.name);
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
        println!(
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
        for (s, v) in sums
            .iter_mut()
            .zip([before.rmir, after.rmir, pisa(before), pisa(after)])
        {
            *s += v;
        }
        piped[0] += last.rmir;
        piped[1] += pisa(last);
        operands += log.len();
        candidates += seen;
        kept += k;
        changed += usize::from(k > 0);
        both += usize::from(q != p.module);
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
#[test]
fn wrong_or_costlier_operands_are_refused() {
    let mut operands = 0;
    let flip = |e: Expr| Expr::Bin(BinOp::Xor, Box::new(e), Box::new(Expr::Lit(1)));
    for p in real_programs() {
        let before = cost::of(&p.module).expect("well formed");
        for place in Place::all(&p.module) {
            for (k, b) in place.of(&p.module).blocks.iter().enumerate() {
                for (at, i) in b.body.iter().enumerate() {
                    let Instr::Update { e, .. } = i else { continue };
                    if matches!(e, Expr::Val(_)) {
                        continue;
                    }
                    for (t, want) in [
                        (flip(e.clone()), Refused::Differs),
                        (flip(flip(e.clone())), Refused::Costs),
                    ] {
                        let c = rewrite(&p.module, place, k, at, &Choice::Operand(t))
                            .expect("an update");
                        assert_eq!(admit(&before, &c).1, Err(want), "{} {i:?}", p.name);
                    }
                    operands += 1;
                }
            }
        }
    }
    assert_eq!(operands, OPERANDS);
}
