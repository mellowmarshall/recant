//! The `lift-trips` certificate (#440): the pass count the lifter states
//! for an in-place loop under its entry contract
//! (`recant_lift::trips`, [`Lifted::trips`]) is a bound of the LLVM
//! function's loop. One certificate per stated loop `L` with count `n`
//! (#447): the checker unrolls the function by every loop the lifter
//! states it unrolled ([`crate::llvm_unroll::by`]), then each loop the
//! caller keeps exact by its stated count, and `L` by `n`
//! ([`crate::llvm_unroll::unroll`], its own unrolling, no code of the
//! lifter's). Every other in-place loop is read as its summary
//! ([`crate::llvm_summary`]: its runs include every run of the loop). It
//! claims, as the bound lemma does ([`crate::lift_marks::bound`]), that
//! no run from the function's entry that meets its preconditions goes past
//! `L`'s last copy: each time a run enters `L`, it passes it at most `n`
//! times.
//!
//! **The claim is `L`'s alone.** Before `L` is unrolled, every mark past
//! an unrolling (`Beyond`) becomes a return, so a run past another loop's
//! last copy ends there. The claims together are sound: a run of the
//! function that passes some loop's count passes a first one, and up to
//! that point it reaches no other mark, so it is a run that the first
//! loop's certificate excludes (or, for a loop the lifter unrolled, the
//! lift certificate's bound lemma, which `lift-sim` proves). So the test
//! must prove every stated loop's certificate.
//!
//! **A near miss is a real run only when the run to `L` is exact.** A
//! summary lets a loop leave from more words than its runs do, so a
//! counterexample can be no real run. [`near_miss`] keeps exact every
//! stated loop before `L` (the stated order is the run order of the
//! lifter's walk), and the test runs each counterexample's inputs on the
//! lifted program to see the passes.
//!
//! **The facts a count rests on** (#463, `recant_lift::trips::Sum`): a
//! count can state facts of two words, each one from the one before it
//! (`gcd`'s copies of `bb11`: the sum of `u` and `v` at least halves at
//! each copy). One certificate that runs through every copy before the
//! loop to see the sum halve costs Z3 more with each copy (`gcd`'s
//! `bb11~22` 95.9M, `bb11~23` unknown at the attempt limit). So each
//! fact has its own certificate ([`lemma`]): at the entry of the fact's
//! block, a run where the fact fails goes past an unrolling, with the
//! fact before it assumed (`llvm.assume`, a precondition). The count's
//! certificate assumes the count's last fact. Each assumption is a fact
//! that its own certificate proves, assuming only the fact before it in
//! the chain, and the first fact assumes none: so every run from the
//! function's entry meets every fact, by induction along the chain, and
//! the assumptions take away no real run.
//!
//! **Why this is the R-MIR loop's count under the contract.** The lift
//! certificate (`lift-sim`, [`crate::sim_lift`]) proves that the lifted
//! program, run from the contract's start (the inputs, every other
//! variable 0), passes each in-place loop's top exactly when the LLVM run
//! passes the loop's block, its counter counting the passes. So the
//! R-MIR loop runs at most `n` passes too, forward, and its mirror in the
//! uncompute half as many. From another store the R-MIR loop can run
//! 2^32 passes; this certificate says nothing of those runs.

use crate::cert::{self, Certificate, Outcome, Verdict};
use crate::lift_marks;
use crate::llvm_ir::{Arg, Blk, Func, Ins, Kind, Term};
use crate::llvm_summary;
use crate::llvm_unroll;
use crate::solver::Z3;
use recant_lift::Lifted;
use recant_lift::trips::{Form, Sum};
use std::collections::HashSet;

mod whole;
pub use whole::{step_lemma, step_lemma_func, whole_certificate, whole_func};

/// The `lift-trips` certificate that loop block `at.0` of `f` runs at
/// most `at.1` passes each time it is entered, with the unrollings of
/// `l` and the loops of `exact` (`(block, n)`) unrolled by their counts.
pub fn certificate(
    f: &Func,
    l: &Lifted,
    exact: &[(String, usize)],
    at: &(String, usize),
    name: &str,
) -> Result<Certificate, String> {
    let mut g = llvm_unroll::by(f, &l.unrolled)?;
    for fact in rests(l, &at.0) {
        assume(&mut g, &fact)?;
    }
    for (blk, n) in exact.iter().filter(|(b, _)| *b != at.0) {
        match *n {
            0 => never_entered(&mut g, blk)?,
            n => g = llvm_unroll::unroll(&g, blk, n)?,
        }
    }
    returns(&mut g);
    match at.1 {
        0 => never_entered(&mut g, &at.0)?,
        n => g = llvm_unroll::unroll(&g, &at.0, n)?,
    }
    let mut c = lift_marks::bound(&llvm_summary::summarized(&g), name)?;
    c.name = format!("lift-trips {name} %{} {}", at.0, at.1);
    Ok(c)
}

/// Decide stated loop `k` of `stated` ([`stated`]) with Z3: first with
/// every other in-place loop read as its summary, the smallest query;
/// when that does not prove (a summary can let a run reach `k` from a
/// word no real run gives), again with the stated loops outside the
/// lifter's unrolled loops exact (a copy's label has `~`,
/// `recant_lift::unroll`): a loop's start can read the word an earlier
/// one leaves (`gcd`'s `bb8` reads `bb6`'s). Either proof proves the
/// count. Gives the verdict and whether the second form gave it.
pub fn prove(
    z3: &Z3,
    f: &Func,
    l: &Lifted,
    stated: &[(String, usize)],
    k: usize,
    name: &str,
) -> Result<(Verdict, bool), String> {
    let v = cert::prove(z3, &certificate(f, l, &[], &stated[k], name)?)?;
    if v.outcome == Outcome::Proved {
        return Ok((v, false));
    }
    let exact: Vec<(String, usize)> = stated
        .iter()
        .filter(|(b, _)| !b.contains('~'))
        .cloned()
        .collect();
    Ok((
        cert::prove(z3, &certificate(f, l, &exact, &stated[k], name)?)?,
        true,
    ))
}

/// The near miss of stated loop `k` of `stated`: `k`'s count one less,
/// every stated loop before it exact (module doc).
pub fn near_miss(
    f: &Func,
    l: &Lifted,
    stated: &[(String, usize)],
    k: usize,
    name: &str,
) -> Result<Certificate, String> {
    let (b, n) = &stated[k];
    let Some(less) = n.checked_sub(1) else {
        return Err(format!("`%{b}` states 0 passes: no smaller count"));
    };
    certificate(f, l, &stated[..k], &(b.clone(), less), name)
}

/// The counts `l` states (`recant_lift::trips`), as [`certificate`] reads
/// them: each loop block once, in the lifter's order. A block the lifter
/// emits in two arms (`ops_loops`' remainder loops) has a copy in each,
/// and each copy states its own count (#455). A block's certificate
/// claims each entry of the block, by whichever copy, so it proves the
/// count of every copy that states that count. When two copies state
/// different counts, this refuses the block by name: a certificate of
/// one copy alone would tell the copies apart by the lifter's path facts
/// (`recant_lift::relation::Header`), and so rest on what it checks.
pub fn stated(l: &Lifted) -> Result<Vec<(String, usize)>, String> {
    let mut out: Vec<(String, usize)> = Vec::new();
    for t in &l.trips {
        let Ok(c) = &t.passes else { continue };
        if out.iter().any(|(b, _)| *b == t.block) {
            continue;
        }
        let copies: Vec<(usize, u64)> = (l.trips.iter().enumerate())
            .filter(|(_, u)| u.block == t.block)
            .filter_map(|(k, u)| Some((k, u.passes.as_ref().ok()?.n)))
            .collect();
        if copies.iter().any(|(_, n)| *n != c.n) {
            let each: Vec<String> = copies
                .iter()
                .map(|(k, n)| format!("loop {k}: {n}"))
                .collect();
            return Err(format!(
                "the copies of `%{}` state different counts ({}), and its certificate claims each entry of the block",
                t.block,
                each.join(", ")
            ));
        }
        out.push((t.block.clone(), usize::try_from(c.n).unwrap_or(usize::MAX)));
    }
    Ok(out)
}

/// Every mark past an unrolling of `g` made a return of 0s (the module
/// doc: the claim is one loop's, or one fact's, alone).
pub(super) fn returns(g: &mut Func) {
    let zeros = vec![Arg::Int(0); g.rets.len()];
    for b in &mut g.blocks {
        if b.term == Term::Beyond {
            b.term = Term::Ret(zeros.clone());
        }
    }
}

/// The facts of two words that the count of loop block `block` of `l`
/// rests on (#463): the last fact of each copy that states one.
pub fn rests(l: &Lifted, block: &str) -> Vec<Sum> {
    let mut out: Vec<Sum> = Vec::new();
    for t in l.trips.iter().filter(|t| t.block == block) {
        let Ok(c) = &t.passes else { continue };
        let Form::Odd { sums, .. } = &c.form else {
            continue;
        };
        if let Some(last) = sums.last().filter(|s| !out.contains(s)) {
            out.push(last.clone());
        }
    }
    out
}

/// Every fact that `l`'s counts state, each with the fact before it in
/// its chain (`None`: the first), once each, in the lifter's order.
pub fn sums(l: &Lifted) -> Vec<(Sum, Option<Sum>)> {
    let mut out: Vec<(Sum, Option<Sum>)> = Vec::new();
    for t in &l.trips {
        let Ok(c) = &t.passes else { continue };
        let Form::Odd { sums, .. } = &c.form else {
            continue;
        };
        for (k, s) in sums.iter().enumerate() {
            let one = (s.clone(), k.checked_sub(1).map(|j| sums[j].clone()));
            if !out.contains(&one) {
                out.push(one);
            }
        }
    }
    out
}

/// The `lift-trips` lemma that `fact` holds (#463, module doc): the
/// bound lemma of [`lemma_func`]'s function, every in-place loop its
/// summary. Its claim, that no run goes past an unrolling, is then the
/// fact's.
pub fn lemma(
    f: &Func,
    l: &Lifted,
    fact: &Sum,
    before: Option<&Sum>,
    name: &str,
) -> Result<Certificate, String> {
    let g = lemma_func(f, l, fact, before)?;
    let mut c = lift_marks::bound(&llvm_summary::summarized(&g), name)?;
    c.name = format!(
        "lift-trips {name} %{} + %{} < 2^{} at %{}",
        fact.a, fact.b, fact.s, fact.at
    );
    Ok(c)
}

/// The function [`lemma`] reads: `f` unrolled as `l` states, `before`
/// assumed at the entry of its block ([`test`]'s `fact.holds.<at>`, then
/// `llvm.assume` of it), every mark past an unrolling a return, and a
/// new block `fact.<at>` before block `fact.at`: it computes [`test`]
/// of `fact` and branches to `fact.at` when it holds, else to
/// `fact.fail.<at>`, a mark past an unrolling. Every edge into `fact.at`
/// goes to the new block, so `fact.at` must have no phis.
pub fn lemma_func(f: &Func, l: &Lifted, fact: &Sum, before: Option<&Sum>) -> Result<Func, String> {
    let mut g = llvm_unroll::by(f, &l.unrolled)?;
    if let Some(b) = before {
        assume(&mut g, b)?;
    }
    returns(&mut g);
    let (insts, holds) = test(&g, fact)?;
    let at = &fact.at;
    let (head, fail) = (format!("fact.{at}"), format!("fact.fail.{at}"));
    let k = block(&g, at)?;
    if !g.blocks[k].phis.is_empty() || g.blocks.iter().any(|b| [&head, &fail].contains(&&b.label)) {
        return Err(format!(
            "the fact's block `%{at}` has phis, or `%{head}` is taken"
        ));
    }
    for b in &mut g.blocks {
        let to = match &mut b.term {
            Term::Br(t) => vec![t],
            Term::CondBr(_, t, e) => vec![t, e],
            Term::Ret(_) | Term::Beyond => vec![],
        };
        to.into_iter()
            .filter(|t| *t == at)
            .for_each(|t| *t = head.clone());
    }
    let new = |label: &str, insts, term| Blk {
        label: label.to_string(),
        phis: Vec::new(),
        insts,
        term,
    };
    let check = Term::CondBr(Arg::Local(holds), at.clone(), fail.clone());
    g.blocks.push(new(&head, insts, check));
    g.blocks.push(new(&fail, Vec::new(), Term::Beyond));
    Ok(g)
}

/// `g` with `fact` assumed at the entry of its block (an `llvm.assume`:
/// a precondition).
fn assume(g: &mut Func, fact: &Sum) -> Result<(), String> {
    let (mut insts, holds) = test(g, fact)?;
    insts.push(Ins {
        name: None,
        width: 0,
        kind: Kind::Assume(Arg::Local(holds)),
    });
    let k = block(g, &fact.at)?;
    insts.append(&mut g.blocks[k].insts);
    g.blocks[k].insts = insts;
    Ok(())
}

/// The index of block `at` of `g`.
pub(super) fn block(g: &Func, at: &str) -> Result<usize, String> {
    (g.blocks.iter().position(|b| b.label == at)).ok_or_else(|| format!("no block `%{at}`"))
}

/// The instructions that test `fact` in `g` (`a + b < 2^s` in twice the
/// words' width, so with no wrap, and bit 0 of `a & b` set), and the
/// name of the `i1` that holds when it holds. The test is frozen: it
/// reads the words' bits, poison or not, so a poison word neither
/// passes a claim nor breaks an assumption by undefined behaviour. A
/// bound `2^s` past a 64-bit constant (`s >= 64`) is refused by name:
/// no lifted loop has words of more than 32 bits.
fn test(g: &Func, fact: &Sum) -> Result<(Vec<Ins>, String), String> {
    let width = |x: &str| {
        let phi = g.blocks.iter().flat_map(|b| &b.phis).find(|p| p.name == x);
        let mut ins = g.blocks.iter().flat_map(|b| &b.insts);
        let ins = ins.find(|i| i.name.as_deref() == Some(x));
        phi.map(|p| p.width).or(ins.map(|i| i.width))
    };
    if fact.s >= 64 {
        return Err(format!(
            "the bound 2^{} of the fact {fact:?} is no 64-bit constant",
            fact.s
        ));
    }
    let w = match (width(&fact.a), width(&fact.b)) {
        (Some(w), Some(v)) if w == v && fact.s < 2 * w => w,
        _ => {
            return Err(format!(
                "the fact {fact:?} is not of two words of one width"
            ));
        }
    };
    let n = |x: &str| format!("fact.{x}.{}", fact.at);
    let local = |x: &str| Arg::Local(x.to_string());
    let ins = |x: &str, width, kind| Ins {
        name: Some(n(x)),
        width,
        kind,
    };
    let zext = |a: &str| Kind::Cast {
        op: "zext".to_string(),
        flags: Vec::new(),
        from: w,
        a: local(a),
    };
    let bin = |op: &str, a, b| Kind::Bin {
        op: op.to_string(),
        flags: Vec::new(),
        a,
        b,
    };
    let icmp = |pred: &str, w, a, b| Kind::Icmp {
        pred: pred.to_string(),
        samesign: false,
        w,
        a,
        b,
    };
    let wide = 2 * w;
    let insts = vec![
        ins("a", wide, zext(&fact.a)),
        ins("b", wide, zext(&fact.b)),
        ins("sum", wide, bin("add", local(&n("a")), local(&n("b")))),
        ins(
            "below",
            1,
            icmp("ult", wide, local(&n("sum")), Arg::Int(1 << fact.s)),
        ),
        ins("both", w, bin("and", local(&fact.a), local(&fact.b))),
        ins("bit", w, bin("and", local(&n("both")), Arg::Int(1))),
        ins("odd", 1, icmp("ne", w, local(&n("bit")), Arg::Int(0))),
        ins(
            "both.odd",
            1,
            bin("and", local(&n("below")), local(&n("odd"))),
        ),
        ins("holds", 1, Kind::Freeze(local(&n("both.odd")))),
    ];
    Ok((insts, n("holds")))
}

/// Claim that self-loop `head` is entered 0 times (#470): redirect every
/// edge from outside `head` into `{head}~beyond` (`Term::Beyond`) and
/// prune blocks no longer reached from the entry.
pub(super) fn never_entered(g: &mut Func, head: &str) -> Result<(), String> {
    let idx = block(g, head)?;
    if idx == 0 {
        return Err(format!("entry block `%{head}` is entered at start"));
    }
    let self_loop = match &g.blocks[idx].term {
        Term::Br(t) => t == head,
        Term::CondBr(_, t, e) => t == head || e == head,
        Term::Ret(_) | Term::Beyond => false,
    };
    if !self_loop {
        return Err(format!("`%{head}` has no edge to itself"));
    }
    let beyond = format!("{head}~beyond");
    if g.blocks.iter().any(|b| b.label == beyond) {
        return Err(format!("block `%{beyond}` already exists"));
    }
    g.blocks.remove(idx);
    for b in &mut g.blocks {
        match &mut b.term {
            Term::Br(t) if t == head => *t = beyond.clone(),
            Term::CondBr(_, t, e) => {
                if t == head {
                    *t = beyond.clone();
                }
                if e == head {
                    *e = beyond.clone();
                }
            }
            _ => {}
        }
    }
    g.blocks.push(Blk {
        label: beyond,
        phis: Vec::new(),
        insts: Vec::new(),
        term: Term::Beyond,
    });
    prune_unreachable(g);
    Ok(())
}

/// Keep only blocks reachable from `g.blocks[0]`, and drop phi entries
/// from pruned blocks.
pub(super) fn prune_unreachable(g: &mut Func) {
    let Some(first) = g.blocks.first().map(|b| b.label.clone()) else {
        return;
    };
    let mut reached = HashSet::new();
    let mut stack = vec![first];
    while let Some(lbl) = stack.pop() {
        if !reached.insert(lbl.clone()) {
            continue;
        }
        if let Some(b) = g.blocks.iter().find(|b| b.label == lbl) {
            match &b.term {
                Term::Br(t) => stack.push(t.clone()),
                Term::CondBr(_, t, e) => {
                    stack.push(t.clone());
                    stack.push(e.clone());
                }
                Term::Ret(_) | Term::Beyond => {}
            }
        }
    }
    g.blocks.retain(|b| reached.contains(&b.label));
    for b in &mut g.blocks {
        for p in &mut b.phis {
            p.incoming.retain(|(_, from)| reached.contains(from));
        }
    }
}
