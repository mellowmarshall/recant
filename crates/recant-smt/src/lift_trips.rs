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
use crate::llvm_ir::{Arg, Func, Term};
use crate::llvm_summary;
use crate::llvm_unroll;
use crate::solver::Z3;
use recant_lift::Lifted;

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
    for (block, n) in exact.iter().filter(|(b, _)| *b != at.0) {
        g = llvm_unroll::unroll(&g, block, *n)?;
    }
    let zeros = vec![Arg::Int(0); g.rets.len()];
    for b in &mut g.blocks {
        if b.term == Term::Beyond {
            b.term = Term::Ret(zeros.clone());
        }
    }
    g = llvm_unroll::unroll(&g, &at.0, at.1)?;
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
    let less = (b.clone(), n.saturating_sub(1));
    certificate(f, l, &stated[..k], &less, name)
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
