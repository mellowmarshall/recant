//! The `lift-trips` certificate (#440): the pass count the lifter states
//! for an in-place loop under its entry contract
//! (`recant_lift::trips`, [`Lifted::trips`]) is a bound of the LLVM
//! function's loop. The checker unrolls the function by every loop the
//! lifter states it unrolled ([`crate::llvm_unroll::by`]), then each
//! stated loop by its count ([`crate::llvm_unroll::unroll`], its own
//! unrolling, no code of the lifter's), and claims, as the bound lemma
//! does ([`crate::lift_marks::bound`]), that no run from the function's
//! entry that meets its preconditions goes past the last copy: each time
//! a run enters the loop, it passes it at most `n` times.
//!
//! **Why this is the R-MIR loop's count under the contract.** The lift
//! certificate (`lift-sim`, [`crate::sim_lift`]) proves that the lifted
//! program, run from the contract's start (the inputs, every other
//! variable 0), passes each in-place loop's top exactly when the LLVM run
//! passes the loop's block, its counter counting the passes. So the
//! R-MIR loop runs at most `n` passes too, forward, and its mirror in the
//! uncompute half as many. From another store the R-MIR loop can run
//! 2^32 passes; this certificate says nothing of those runs.
//!
//! A function with an in-place loop the lifter states no count for is
//! refused: its cycle stays, and the bound lemma's walk refuses it.

use crate::cert::Certificate;
use crate::lift_marks;
use crate::llvm_ir::Func;
use crate::llvm_unroll;
use recant_lift::Lifted;

/// The `lift-trips` certificate of `f` with the counts `stated` (`(block,
/// n)`: at most `n` passes of loop block `block`) and the unrollings of
/// `l`.
pub fn certificate(
    f: &Func,
    l: &Lifted,
    stated: &[(String, usize)],
    name: &str,
) -> Result<Certificate, String> {
    let mut g = llvm_unroll::by(f, &l.unrolled)?;
    for (block, n) in stated {
        g = llvm_unroll::unroll(&g, block, *n)?;
    }
    let mut c = lift_marks::bound(&g, name)?;
    c.name = format!("lift-trips {name}");
    Ok(c)
}

/// The counts `l` states (`recant_lift::trips`), as [`certificate`] reads
/// them: each loop block once (a block emitted in two arms states one
/// count for both).
pub fn stated(l: &Lifted) -> Vec<(String, usize)> {
    let mut out: Vec<(String, usize)> = Vec::new();
    for t in &l.trips {
        if let Ok(c) = &t.passes
            && !out.iter().any(|(b, _)| *b == t.block)
        {
            out.push((t.block.clone(), usize::try_from(c.n).unwrap_or(usize::MAX)));
        }
    }
    out
}
