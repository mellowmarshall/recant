//! Hooks into a PISA-T path run ([`crate::pisa::run_hooked`]): before
//! each step of each path, a hook may let the step run, stop the path at a
//! cut point, or replace the step (a call by the callee's relation, a
//! branch pair's path by its flow lemma). The simulation certificates
//! ([`crate::sim_backend`]) cut a run this way.

use crate::pisa::{Image, Mach, PisaError, Stop, Why};
use crate::pisa_decode::{Decoded, decode};
use crate::pisa_word::{Cond, Words};
use recant_mir::ir::Dir;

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
    /// The path stops as a step would: why, and the machine before the
    /// stopping step (forward, its PC at the stopping instruction).
    Stop(Why, Mach),
    /// The step runs by the encoding, from the machine the hook was given
    /// (the backward form's case that no lemma covers, #427). At most one
    /// outcome of a step is this.
    Words,
}

/// A view of each path before each step: cut points and call summaries
/// ([`crate::sim_backend`]).
pub trait Hook {
    /// What to do with the path under `guard` at `m` (the PC at its next
    /// instruction); `fresh` when the path has not stepped yet.
    fn at(&mut self, w: &mut Words, guard: &str, m: &Mach, fresh: bool) -> Result<At, PisaError>;

    /// Like [`Self::at`], taking ownership of `m` so a replacement without
    /// [`Replaced::Words`] can mutate `m` in place without cloning its memory.
    fn at_owned(
        &mut self,
        w: &mut Words,
        guard: &str,
        m: Mach,
        fresh: bool,
    ) -> Result<(At, Option<Mach>), PisaError> {
        let a = self.at(w, guard, &m, fresh)?;
        Ok((a, Some(m)))
    }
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
    /// The first branch guard taken on each top-level symbolic split
    /// (mirroring `rmir::Run::branches`).
    pub branches: Vec<String>,
}

impl Ends {
    /// Add the stop of a replaced step ([`Replaced::Stop`]): the path
    /// under `guard` stops with `why` at `m`, the instruction its next
    /// index holds (as the run's own stops: the word at `m.next(dir)`).
    pub(crate) fn stopped(
        &mut self,
        img: Image,
        dir: Dir,
        guard: String,
        why: Why,
        m: Mach,
    ) -> Result<(), PisaError> {
        let at = m.next(dir);
        let word = img.prog.get(at as usize).ok_or(PisaError::Unsupported {
            at,
            what: "a replaced stop past the program".to_string(),
        })?;
        let instr: Decoded = decode(*word).map_err(PisaError::Spec)?;
        self.stops.push(Stop {
            guard,
            why,
            instr,
            m,
        });
        Ok(())
    }
}

#[cfg(test)]
#[path = "pisa_hook_words.rs"]
mod words;
