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
//! included) finds no fault in it ([`parks_safe`], which each pass asks
//! at its start on the pipeline's entry; each pass's own entries still
//! give such a module back as it is), and each candidate is kept only
//! when the check finds none in it either and it has the same park flags
//! at every barrier ([`flags_kept`], #1049: procedure summaries, and in
//! `main` each block's entry, end, flag instructions and calls). Such a
//! module never stops with `SParked` from a store with every variable
//! live, before or after, so every value an update reads is live and its
//! word is what the passes model. A flag instruction ends a linear region
//! (`crate::region`) and is no update of the e-graph pass, whose rewrites
//! read only values the update's operand reads and carry no fact from one
//! instruction to the next; the linear pass's zero bits hold only for a
//! head value, which no flag instruction leaves. So the passes rewrite the
//! straight-line code between flags and leave the flags as they are. A
//! module the check refuses is given back as it is. With the solver,
//! `--opt` proves each rewrite of such a module by the `rewrite`
//! certificate with park flags and memory, forward and backward
//! (`recant_smt::rewrite_cert`, #1049).

use crate::fold;
use crate::pass::{self, Rewrite};
use crate::updates::{self, Saturated};
use recant_mir::ir::{Instr, Module};
use recant_mir::{park, wf};

/// What the passes did.
#[derive(Clone, Debug, Default)]
pub struct Report {
    /// The e-graph pass, per update.
    pub updates: Vec<Saturated>,
    /// Accepted block-local fold/cancel rewrites.
    pub folds: usize,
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
    if m.any_expr(recant_mir::ir::Expr::can_assert) {
        return (m.clone(), Report::default());
    }
    let (a, updates) = updates::optimize_parked(m, accept);
    let (b, regions) = pass::optimize_parked(&a, zero, &mut |before, c| accept(before, &c.module));
    let (c, folds) = fold::optimize_parked(&b, accept);
    (
        c,
        Report {
            updates,
            folds,
            regions,
        },
    )
}

/// May the passes rewrite `m`, or keep `m` as a candidate (module doc)?
/// A module with no flag always; one with a flag when it is well formed
/// and the park-flag check finds no fault in it.
pub fn parks_safe(m: &Module) -> bool {
    !m.has_io() && (!tracks_charge(m) || wf::check(m).is_ok_and(|c| park::check(&c).is_ok()))
}

/// May the passes keep `after`, a rewrite of `before` (#1049)? A module
/// with no flag always; else [`parks_safe`], and the same park flags at
/// every barrier: the summaries of every procedure for `call` and
/// `uncall`, and in each block of `main`, the flags at its entry, after
/// each flag instruction and each call, and at its end (`park::trace_main`;
/// so at every join, loop top and call too). The passes leave flag
/// instructions and calls where they are, so these line up.
pub fn flags_kept(before: &Module, after: &Module) -> bool {
    if !tracks_charge(before) && !tracks_charge(after) {
        return true;
    }
    match (barriers(before), barriers(after)) {
        (Some(a), Some(b)) => a == b,
        _ => false,
    }
}

/// The flags at the barriers of each block of `main` (`None`: one the
/// run does not reach), in store order.
type Barriers = Vec<Option<Vec<Vec<park::Flag>>>>;

/// The barrier flags of [`flags_kept`], or `None` when `m` is not well
/// formed or the park-flag check finds a fault.
fn barriers(m: &Module) -> Option<(park::Sums, Barriers)> {
    let t = park::trace_main(&wf::check(m).ok()?).ok()?;
    let blocks = t.blocks.iter().zip(&m.main.blocks).map(|(s, b)| {
        let s = s.as_ref()?;
        let after = b.body.iter().zip(&s[1..]);
        let at = after.filter(|(i, _)| matches!(i, Instr::Flag { .. } | Instr::Call { .. }));
        let mut out = vec![s[0].clone()];
        out.extend(at.map(|(_, f)| f.clone()));
        out.extend(s.last().cloned());
        Some(out)
    });
    Some((t.sums, blocks.collect()))
}

pub(crate) fn tracks_charge(m: &Module) -> bool {
    m.procs.iter().any(|p| !p.borrowed.is_empty()) || has_flags(m)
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
