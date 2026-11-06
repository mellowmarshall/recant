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
//! - **The bound, in pieces** ([`pieces`], #240): where the function has
//!   one parameter and divides by a run-time value (`udiv`, `urem`,
//!   `sdiv`, `srem`), the
//!   bound claim is checked once per piece of the first parameter `x`: `x
//!   = 0`, or `x`'s top set bit is `k` and the [`SPLIT_BITS`] bits below it
//!   (fewer when `k` is smaller) are `m`. Each word is in exactly one piece,
//!   by its top set bit and the bits below it, so the claim on each piece
//!   is the claim on all words. Each piece is its own fresh solve (a lemma
//!   of the certificate, decided at once with the others): Z3 does not
//!   decide the suite's `isqrt_newton` (five chained 32-bit `udiv`s) in one
//!   query, and decides each piece within the attempt's limit. With more
//!   parameters, the others are free in every piece, and each piece costs
//!   about as much as the whole: the suite's `gcd_euclid` (46 chained
//!   `urem`s) is decided whole, in a fresh solve, at rlimit 313,293,968,
//!   and its piece of the worst case at 178,679,473.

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
        && f.params.len() == 1
        && let Some((x, w)) = r.params.first().zip(f.params.first().map(|p| p.width))
    {
        let lemmas = pieces(x, w)
            .into_iter()
            .map(|(at, piece)| {
                let mut q = s.clone();
                q.assert(&piece);
                q.assert(&r.beyond);
                Certificate {
                    claim: Claim::LiftBound,
                    name: format!("lift-bound {name} ({x} {at})"),
                    query: two_checks(&premises, &q),
                    inputs: r.params.clone(),
                    lemmas: Vec::new(),
                }
            })
            .collect();
        return Ok(Certificate {
            claim: Claim::LiftBound,
            name: format!("lift-bound {name}"),
            query: format!(
                "; recant-smt lift-bound lemma: {name}, by the pieces of its first parameter: proved when each piece is\n(check-sat)\n(reset)\n(assert false)\n(check-sat)\n"
            ),
            inputs: Vec::new(),
            lemmas,
        });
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

/// The bits after a word's top set bit that a piece of the bound fixes.
pub const SPLIT_BITS: u32 = 4;

/// The pieces of the `w`-bit word `x` (above), each with its name: `x =
/// 0`; then for each top set bit `k` and each value `m` of the
/// `min(k, SPLIT_BITS)` bits below it, bits `w - 1 .. k` of `x` are 1 and
/// those bits are `m`.
pub fn pieces(x: &str, w: u32) -> Vec<(String, String)> {
    let bits = |hi: u32, lo: u32| format!("((_ extract {hi} {lo}) {x})");
    let mut out = vec![("= 0".to_string(), eq(x, &lit(w, 0)))];
    for k in 0..w {
        let top = eq(&bits(w - 1, k), &lit(w - k, 1));
        let j = k.min(SPLIT_BITS);
        for m in 0..1u64 << j {
            let piece = match j {
                0 => top.clone(),
                _ => and(&[top.clone(), eq(&bits(k - 1, k - j), &lit(j, m))]),
            };
            let at = match j {
                0 => format!("top bit {k}"),
                _ => format!("top bit {k}, then {m:0j$b}", j = j as usize),
            };
            out.push((at, piece));
        }
    }
    out
}
