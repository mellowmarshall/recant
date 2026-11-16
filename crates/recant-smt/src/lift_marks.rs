//! The lemmas of the unrolled loops (#180): the two control templates of
//! recant-lift's rule table (`recant_lift::rules::mark`, `stop`), each
//! proved once on its R-MIR lowering ([`crate::rmir_segment::segment`]), and the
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
//! - **The bound, in pieces** (`crate::lift_pieces`, #240): where the
//!   function has one parameter and divides by a run-time value (`udiv`,
//!   `urem`, `sdiv`, `srem`), the bound claim is checked once per piece of
//!   that parameter, split where the solver leaves a piece undecided. With
//!   more parameters, the others are free in every piece, and each piece
//!   costs about as much as the whole: the suite's `gcd_euclid` (46
//!   chained `urem`s) is decided whole, in a fresh solve (#240), where its
//!   bound by steps (`crate::lift_steps`, #243) is not proved.

use crate::cert::{Certificate, Claim, each_check, two_checks};
use crate::llvm_ir::Func;
use crate::llvm_walk;
use crate::rmir::EncodeError;
use crate::rmir_segment;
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
        refine: None,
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
    let e = |e: EncodeError| e.to_string();
    let into = rmir_segment::segment(
        &mut s,
        &m,
        p,
        (begin, "true"),
        (&start, None),
        (&cuts, None),
    )
    .map_err(e)?;
    let from = rmir_segment::segment(&mut s, &m, p, (*top, "true"), (&start, None), (&cuts, None))
        .map_err(e)?;
    let same = |ws: &[String], k: u64| and(&[eq(&ws[0], &lit(32, k)), eq(&ws[1], &x)]);
    let mut claims = vec![not(&into.stops), not(&from.stops)];
    claims.push(or(&into
        .arrivals
        .iter()
        .filter(|(l, ..)| Some(*l) == entry)
        .map(|(_, g, ..)| g.clone())
        .collect::<Vec<_>>()));
    for (l, g, ws, _) in &into.arrivals {
        let ok = if Some(*l) == entry {
            same(ws, 0)
        } else {
            "false".into()
        };
        claims.push(or(&[not(g), ok]));
    }
    claims.extend(into.end.iter().map(|(g, ..)| not(g)));
    claims.extend(from.arrivals.iter().map(|(_, g, ..)| not(g)));
    let Some((g, ws, _)) = &from.end else {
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
    let run = rmir_segment::segment(
        &mut s,
        &m,
        p,
        (begin, "true"),
        (&words, None),
        (&HashSet::new(), None),
    )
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
    let tables = crate::llvm_mem::declare(&mut s, f);
    let r = llvm_walk::encode(&mut s, f, "b").map_err(|e| format!("the bound: {e}"))?;
    for (n, t) in tables.iter().flatten() {
        s.assert_named(n, t);
    }
    for (n, t) in &r.pre {
        s.assert_named(n, t);
    }
    // the claim unnamed: with the negation named, Z3 runs out of memory
    // on `ops_pow`'s bound. One formula in either form, so the choice
    // changes only what Z3 decides (#198): with no product, a fresh solve
    // (`two_checks`, no `(push)`), since Z3's incremental mode leaves
    // `gcd`'s bound unknown at the long limit (2,000,373,391 rlimit,
    // 418 s) and the fresh solve proves it in 12 s (56,406,536); with
    // one, in its own push (`each_check`), since the fresh solve
    // bit-blasts `ops_pow`'s products and runs out of memory.
    let premises = s.clone();
    if divides(f)
        && !multiplies(f)
        && let ([x], [p]) = (r.params.as_slice(), f.params.as_slice())
    {
        return Ok(crate::lift_pieces::bound(
            &premises, &r.beyond, x, p.width, name,
        ));
    }
    let query = match multiplies(f) {
        true => each_check(&premises, &s, &[not(&r.beyond)]),
        false => {
            // the claim `not beyond`, negated
            s.assert(&r.beyond);
            two_checks(&premises, &s)
        }
    };
    Ok(Certificate {
        claim: Claim::LiftBound,
        name: format!("lift-bound {name}"),
        query,
        inputs: r.params,
        lemmas: Vec::new(),
        refine: None,
    })
}

/// `f` has a product (`mul`).
fn multiplies(f: &Func) -> bool {
    f.blocks
        .iter()
        .flat_map(|b| &b.insts)
        .any(|i| matches!(&i.kind, crate::llvm_ir::Kind::Bin { op, .. } if op == "mul"))
}

/// `f` divides by a run-time value: a division or remainder whose divisor
/// is not a constant.
fn divides(f: &Func) -> bool {
    f.blocks.iter().flat_map(|b| &b.insts).any(|i| {
        matches!(&i.kind, crate::llvm_ir::Kind::Bin { op, b, .. }
            if matches!(op.as_str(), "udiv" | "urem" | "sdiv" | "srem")
                && !matches!(b, crate::llvm_ir::Arg::Int(_)))
    })
}
