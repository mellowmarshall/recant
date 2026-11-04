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

use crate::pass::{self, Rewrite};
use crate::updates::{self, Saturated};
use recant_mir::ir::Module;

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
    let (a, updates) = updates::optimize_checked(m, accept);
    let (b, regions) = pass::optimize_checked(&a, &mut |before, c| accept(before, &c.module));
    (b, Report { updates, regions })
}

/// Both passes, with no check but their own.
pub fn optimize(m: &Module) -> (Module, Report) {
    optimize_checked(m, &mut |_, _| true)
}
