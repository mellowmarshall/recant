//! The passes of `recant ... --opt`, in order: the e-graph pass over
//! update operands (`crate::updates`, issue #152), then the linear-region
//! pass (`crate::pass`, issue #150). Each keeps a rewrite only when the
//! module's cost drops, and only when the caller's check takes it.
//!
//! **Why this order.** The e-graph turns some nonlinear operands into
//! linear ones (`x * 4` into `x << 2`, the lifter's `|` of disjoint words
//! into `^`), so the linear pass, run after it, sees longer linear
//! regions. The linear pass's own output is already in the forms the
//! e-graph prefers (`^` of shifted, masked words), so running the e-graph
//! again after it finds nothing more on the real programs (issue #152's
//! results).
//!
//! **Park flags.** Neither pass models them: the e-graph's sample check
//! runs each update alone from live start words, and a linear region is a
//! GF(2) form of words. So a rewrite could delete a read of a parked value
//! (`a += b ^ b` to nothing), and with it the run's `SParked` stop (#319),
//! or add one. A module with a park-flag instruction ([`Instr::Flag`]:
//! `park`, `wake`, `burn`) is rewritten only when the park-flag check
//! (`recant_mir::park::check`, over the whole module, calls and inverses
//! included) finds no fault in it, and each candidate is kept only when
//! the check finds none in it either ([`parks_safe`], which each pass
//! asks at its start and of each candidate on the pipeline's entry; each
//! pass's own entries still give such a module back as it is). Such a
//! module never stops with `SParked` from a store with every variable
//! live, before or after, so
//! every value an update reads is live and its word is what the passes
//! model. A flag instruction ends a linear region (`crate::region`) and
//! is no update of the e-graph pass, so the passes rewrite the
//! straight-line code between flags and leave the flags as they are. A
//! module the check refuses is given back as it is.

use crate::pass::{self, Rewrite};
use crate::updates::{self, Saturated};
use recant_mir::ir::{Instr, Module};
use recant_mir::{park, wf};

/// What the passes did.
#[derive(Clone, Debug)]
pub struct Report {
    /// The e-graph pass, per update.
    pub updates: Vec<Saturated>,
    /// The linear-region pass, per region.
    pub regions: Vec<Rewrite>,
}

/// Both passes, keeping a rewrite only when `accept` takes it (given the
/// module it rewrites and the candidate module).
pub fn optimize_checked(
    m: &Module,
    accept: &mut dyn FnMut(&Module, &Module) -> bool,
) -> (Module, Report) {
    both(m, &[], accept)
}

/// Both passes under `main`'s entry contract `zero` (bit `r` of variable
/// `s` is 0 when `main` starts wherever `zero[s]` has bit `r`): the
/// e-graph pass as always (each rewrite right from every entry), then the
/// linear pass under the contract (`crate::pass::optimize_under`), whose
/// rewrites are right on the starts that meet it only. The caller proves
/// the program under the same contract (a lifted program: the `lift`
/// certificate, from the lifter's start store). Not used by `recant ...
/// --opt`.
pub fn optimize_under(m: &Module, zero: &[u32]) -> (Module, Report) {
    both(m, zero, &mut |_, _| true)
}

/// Both passes, the linear one under `zero` (empty: none), keeping a
/// rewrite only when `accept` takes it; a module with flags is rewritten
/// only while the park-flag check finds no fault ([`parks_safe`]).
fn both(
    m: &Module,
    zero: &[u32],
    accept: &mut dyn FnMut(&Module, &Module) -> bool,
) -> (Module, Report) {
    let (a, updates) = updates::optimize_parked(m, accept);
    let (b, regions) = pass::optimize_parked(&a, zero, &mut |before, c| accept(before, &c.module));
    (b, Report { updates, regions })
}

/// May the passes rewrite `m`, or keep `m` as a candidate (module doc)?
/// A module with no flag always; one with a flag when it is well formed
/// and the park-flag check finds no fault in it.
pub fn parks_safe(m: &Module) -> bool {
    !has_flags(m) || wf::check(m).is_ok_and(|c| park::check(&c).is_ok())
}

/// Does any procedure of `m` (the table or `main`) park, wake or burn?
pub fn has_flags(m: &Module) -> bool {
    m.procs.iter().chain([&m.main]).any(|p| {
        p.blocks
            .iter()
            .any(|b| b.body.iter().any(|i| matches!(i, Instr::Flag { .. })))
    })
}

/// Both passes, with no check but their own.
pub fn optimize(m: &Module) -> (Module, Report) {
    optimize_checked(m, &mut |_, _| true)
}
