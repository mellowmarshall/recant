//! The lemmas of the unrolled loops (#180): the two control templates of
//! recant-lift's rule table (`recant_lift::rules::mark`, `stop`), each
//! proved once on its R-MIR lowering ([`crate::rmir::segment`]), and the
//! whole-function claim that the stated unrolling is enough.
//!
//! - **The mark** `from k == 0 do k += 1 loop skip until 1`: from a store
//!   with `k` = 0 and any word in one other variable, the run reaches the
//!   loop's top by its entry with that store, and from there leaves the
//!   loop at the end with `k` = 1 and the other word unchanged; it never
//!   stops with `SAssert` and never comes back to the top.
//! - **The stop** `if 1 then s += 1 else s -= 1 fi 0`: from every store,
//!   the run stops with `SAssert`.
//!
//! Each template reads and writes only its own variable, so the one other
//! variable stands for the rest of the store.
//!
//! - **The bound** ([`bound`]): the LLVM function, unrolled by the
//!   checker (`crate::llvm_unroll`) as the lifter states, from its entry
//!   with free parameters and on every input meeting its preconditions,
//!   never goes past the last unrolled iteration ([`crate::llvm_ir::Term::Beyond`]).
//!   So no run that meets the preconditions reaches a stop.

use crate::cert::{Certificate, Claim, each_check, two_checks};
use crate::llvm_ir::Func;
use crate::llvm_walk;
use crate::rmir;
use crate::smtlib::{Script, Sort, and, eq, lit, not, or};
use recant_mir::ir::{Label, Link, Module, Region};
use recant_syntax::ast::{Name, Procedure, Program, Stmt};
use recant_syntax::span::Span;
use std::collections::HashSet;

/// The template `t` on the variables `[v, x]`, lowered.
fn lowered(t: Stmt, v: &str) -> Result<Module, String> {
    let name = |t: &str| Name {
        text: t.to_string(),
        span: Span::default(),
    };
    let program = Program {
        vars: vec![name(v), name("x")],
        procs: vec![Procedure {
            name: name("main"),
            body: vec![t],
            span: Span::default(),
        }],
        span: Span::default(),
    };
    recant_mir::lower::lower(&program).map_err(|d| format!("{d:?}"))
}

fn certificate(s: &Script, premises: &Script, name: &str, inputs: Vec<String>) -> Certificate {
    Certificate {
        claim: Claim::LiftRule,
        name: name.to_string(),
        query: two_checks(premises, s),
        inputs,
        lemmas: Vec::new(),
    }
}

/// The lemma of the mark (above).
pub fn mark() -> Result<Certificate, String> {
    let m = lowered(recant_lift::rules::mark("k"), "k")?;
    let p = &m.main;
    let mut s = Script::new();
    s.comment("recant-smt lift-rule lemma: the unrolled iteration's mark\nclaim: from k = 0 the mark reaches its top by the entry, then its end with k = 1 and x unchanged; it never stops and never comes back");
    let x = s.declare("x", Sort::Bv(32));
    let begin = p
        .blocks
        .iter()
        .position(|b| matches!(b.head, Link::Ends(_)));
    let tops: Vec<usize> = (0..p.blocks.len())
        .filter(|b| matches!(&p.blocks[*b].head, Link::Fork(f) if f.region == Region::Loop))
        .collect();
    let (Some(begin), [top]) = (begin, tops.as_slice()) else {
        return Err("the mark is not one loop".into());
    };
    let cuts: HashSet<Label> = p.blocks[*top].head.labels().iter().copied().collect();
    let entry = p.blocks[*top].head.labels().first().copied();
    let start = [lit(32, 0), x.clone()];
    let e = |e: rmir::EncodeError| e.to_string();
    let into = rmir::segment(&mut s, &m, p, (begin, "true"), &start, &cuts).map_err(e)?;
    let from = rmir::segment(&mut s, &m, p, (*top, "true"), &start, &cuts).map_err(e)?;
    let same = |ws: &[String], k: u64| and(&[eq(&ws[0], &lit(32, k)), eq(&ws[1], &x)]);
    let mut claims = vec![not(&into.stops), not(&from.stops)];
    claims.push(or(&into
        .arrivals
        .iter()
        .filter(|(l, _, _)| Some(*l) == entry)
        .map(|(_, g, _)| g.clone())
        .collect::<Vec<_>>()));
    for (l, g, ws) in &into.arrivals {
        let ok = if Some(*l) == entry {
            same(ws, 0)
        } else {
            "false".into()
        };
        claims.push(or(&[not(g), ok]));
    }
    claims.extend(into.end.iter().map(|(g, _)| not(g)));
    claims.extend(from.arrivals.iter().map(|(_, g, _)| not(g)));
    let Some((g, ws)) = &from.end else {
        return Err("the mark has no end".into());
    };
    claims.push(g.clone());
    claims.push(same(ws, 1));
    let premises = s.clone();
    s.assert_named("mark_differs", &not(&and(&claims)));
    Ok(certificate(&s, &premises, "lift-rule mark", vec![x]))
}

/// The lemma of the stop (above).
pub fn stop() -> Result<Certificate, String> {
    let m = lowered(recant_lift::rules::stop("s"), "s")?;
    let p = &m.main;
    let mut s = Script::new();
    s.comment("recant-smt lift-rule lemma: the stop past an unrolling\nclaim: from every store the run stops with SAssert");
    let words = [s.declare("s", Sort::Bv(32)), s.declare("x", Sort::Bv(32))];
    let begin = p
        .blocks
        .iter()
        .position(|b| matches!(b.head, Link::Ends(_)))
        .ok_or("the stop has no begin")?;
    let run = rmir::segment(&mut s, &m, p, (begin, "true"), &words, &HashSet::new())
        .map_err(|e| e.to_string())?;
    let premises = s.clone();
    s.assert_named("stop_differs", &not(&run.stops));
    Ok(certificate(&s, &premises, "lift-rule stop", words.to_vec()))
}

/// The bound lemma of `f`, the LLVM function already unrolled as the
/// lifter states (above).
pub fn bound(f: &Func, name: &str) -> Result<Certificate, String> {
    let mut s = Script::new();
    s.comment(&format!(
        "recant-smt lift-bound lemma: {name}\nclaim: on every input meeting the preconditions the unrolled LLVM function never goes past its last unrolled iteration"
    ));
    let r = llvm_walk::encode(&mut s, f, "b").map_err(|e| format!("the bound: {e}"))?;
    for (n, t) in &r.pre {
        s.assert_named(n, t);
    }
    // the claim unnamed, in its own push (`each_check`): with the
    // negation named, Z3 runs out of memory on `ops_pow`'s bound
    Ok(Certificate {
        claim: Claim::LiftBound,
        name: format!("lift-bound {name}"),
        query: each_check(&s, &s, &[not(&r.beyond)]),
        inputs: r.params,
        lemmas: Vec::new(),
    })
}
