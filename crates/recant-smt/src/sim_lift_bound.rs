//! The bound of the unrolled loops in the `lift-sim` certificate
//! ([`crate::sim_lift`]): how the certificate shows that no run goes past
//! an unrolling the lifter states ([`recant_lift::Lifted::unrolled`]).
//!
//! A segment starts at a loop's top from a free state, so it knows nothing
//! of the iterations before it. From the top of the last unrolled
//! iteration, a free state can go past the unrolling, and the segment
//! cannot show that no run does. So the bound is one claim on the whole
//! LLVM function, in one of two forms:
//!
//! - **[`Bound::Whole`]**, when every loop is unrolled (the whole unrolled
//!   function is acyclic): a claim of the query itself, on the whole
//!   function from its entry.
//! - **[`Bound::Summary`]** (#551), when an in-place loop is inside an
//!   unrolled one (`gcd`, `gaps::shift_in_loop`): the unrolled function has
//!   a cycle, so the claim is the bound lemma of `lift-struct`
//!   ([`crate::lift_marks::bound`] on [`crate::llvm_summary::summarized`],
//!   the steps form where the lifter states steps,
//!   [`crate::lift_steps::attach`]), the same query text, attached as a
//!   lemma of the certificate.
//!
//! With either form, a segment claims only that the R-MIR run stops
//! nowhere but where the LLVM run goes past the unrolling, and its other
//! claims are of the runs that do not stop. **The composition:** a real
//! run from the function's start follows the segments from cut point to
//! cut point. If it stopped in a segment, the LLVM run would go past the
//! unrolling there, on a real run; the bound excludes that. So no real run
//! stops.
//!
//! **What the summary form rests on.** The trusted statement is the
//! summary's: each run of `f` is a run of its summary
//! ([`crate::llvm_summary`]'s module doc). `lift-struct` rests on the same
//! statement for the same lemma (`crate::lift_struct::check_unrolled`). So
//! for such a function the bound is ONE lemma that both certificates use:
//! on the bound, the audit's cross-check of the two certificates is no
//! longer two independent arguments; on the values at each cut point, it
//! still is.

use crate::cert::Certificate;
use crate::llvm_ir::Func;
use crate::smtlib::{Script, not};
use recant_lift::Lifted;

/// How a `lift-sim` certificate shows the bound of its unrolled loops.
pub(crate) enum Bound {
    /// Each segment claims it (no unrolled loop, so no run goes past one).
    Segments,
    /// One claim on the whole acyclic function, in the query.
    Whole(Whole),
    /// The bound lemma of the summarized function, attached.
    Summary(Certificate),
}

/// The whole-function claims of [`Bound::Whole`].
pub(crate) struct Whole {
    /// The reading's parameters, inputs of the certificate.
    pub inputs: Vec<String>,
    /// Its preconditions.
    pub pre: Vec<(String, String)>,
    /// The claims: no run goes past the unrolling, none takes a guarded
    /// panic, and (`oob`) none reaches a run-time access out of its array.
    pub claims: Vec<String>,
    /// The claims include `oob`'s.
    pub oob: bool,
}

/// The bound of `l`'s unrolled loops: `read` is the reading of the
/// function, `f` the same unrolled as `l` states; `oob` asks for the
/// whole-function claim that no access is out of its array.
pub(crate) fn of(
    s: &mut Script,
    read: &Func,
    f: &Func,
    l: &Lifted,
    oob: bool,
) -> Result<Bound, String> {
    if l.unrolled.is_empty() {
        return Ok(Bound::Segments);
    }
    if !l.headers.iter().all(|h| h.iteration.is_some()) {
        // an in-place loop inside an unrolled one: `lift-struct`'s lemma
        // (`crate::lift_struct::check_unrolled`, `crate::lift_struct::check`)
        let c = crate::lift_marks::bound(&crate::llvm_summary::summarized(f), &f.name)?;
        let mut lemmas = vec![c];
        crate::lift_steps::attach(read, &l.unrolled, &mut lemmas);
        return Ok(Bound::Summary(lemmas.remove(0)));
    }
    let r = crate::llvm_walk::encode_poison(s, f, "b").map_err(|e| format!("the bound: {e}"))?;
    let mut claims = vec![not(&r.beyond), not(&r.panic)];
    let oob = oob && !f.slices.is_empty();
    if oob {
        claims.push(not(&r.oob));
    }
    Ok(Bound::Whole(Whole {
        inputs: r.params,
        pre: r.pre,
        claims,
        oob,
    }))
}
