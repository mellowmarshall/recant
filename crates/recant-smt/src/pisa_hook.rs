//! Hooks into a PISA-T path run ([`crate::pisa::run_hooked`]): before
//! each step of each path, a hook may let the step run, stop the path at a
//! cut point, or replace the step (a call by the callee's relation). The
//! simulation certificates ([`crate::sim_backend`]) cut a run this way.

use crate::pisa::{Mach, PisaError, Stop};
use crate::pisa_word::{Cond, Words};

/// What a [`Hook`] says of a path before its next step.
pub enum At {
    /// Run the step.
    Step,
    /// Stop the path here: it reached a cut point.
    Cut,
    /// Do not run the step: the path goes on as these outcomes, each
    /// under a condition (together covering every machine).
    Replace(Vec<(Cond, Replaced)>),
}

/// One outcome of a replaced step.
pub enum Replaced {
    /// The path goes on with this machine (its PC the next index).
    Run(Mach),
    /// The path stops with this note.
    Note(usize),
}

/// A view of each path before each step: cut points and call summaries
/// ([`crate::sim_backend`]).
pub trait Hook {
    /// What to do with the path under `guard` at `m` (the PC at its next
    /// instruction); `fresh` when the path has not stepped yet.
    fn at(&mut self, w: &mut Words, guard: &str, m: &Mach, fresh: bool) -> Result<At, PisaError>;
}

/// The hook of a whole run: every step runs.
pub(crate) struct Whole;

impl Hook for Whole {
    fn at(&mut self, _: &mut Words, _: &str, _: &Mach, _: bool) -> Result<At, PisaError> {
        Ok(At::Step)
    }
}

/// The ends of a run with a hook.
#[derive(Clone, Debug, Default)]
pub struct Ends {
    /// The paths that stopped.
    pub stops: Vec<Stop>,
    /// The paths that reached a cut point ([`At::Cut`]), as `TPc` stops at
    /// the cut (the path's machine: backward, its PC is the index of the
    /// step it last undid, not the next one).
    pub cuts: Vec<Stop>,
    /// The paths a replaced step stopped: the guard and the note.
    pub notes: Vec<(String, usize)>,
}
