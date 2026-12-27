//! Independent sat / reset / negated-claim checks with the pinned live solver.

use super::{Translation, encode, replay};
use crate::cert::{Outcome, Verdict};
use crate::cert_cache::Cache;
use crate::smtlib::{and, eq, not};
use crate::solver::Z3;
use crate::spatial_l13_cert::{SPATIAL_RLIMIT, decide_in, make_cert};
use crate::spatial_prog::{SchedulePolicy, encode::encode_marked};
use recant_backend::spatial::{LoweredSpatialPisa, SpatialBackendError, run_lowered_roundtrip};

/// Properties of one assembled image.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Obligation {
    /// Every legal input reaches final HALT with the MIR result and clean scratch.
    Forward,
    /// Every illegal payload or dirty destination stops at TNull.
    NullGuards,
    /// Return to the entire entry image or enforce the MIR commitment boundary.
    Backward,
}

impl Translation<'_> {
    /// Run an exact live proof. A refutation must reproduce on the
    /// independent concrete MIR and emulator implementations.
    pub fn prove(&self, obligation: Obligation) -> Result<Verdict, String> {
        self.check(obligation, &self.image, false)
    }

    /// The spatial refusal is static. Verify it against the real backend
    /// before interpreting it as a constant predicate on the input words.
    fn refuses(&self) -> Result<bool, String> {
        let Some(&id) = self.image.memory().receipts.keys().next() else {
            return Ok(false);
        };
        match run_lowered_roundtrip(&self.image, self.initial) {
            Err(SpatialBackendError::IrreversibleCommit(channel)) if channel == id => Ok(true),
            _ => Err("backend did not refuse the receipt channel".into()),
        }
    }

    pub(super) fn check(
        &self,
        obligation: Obligation,
        backward: &LoweredSpatialPisa,
        bypass: bool,
    ) -> Result<Verdict, String> {
        let occupied = self
            .initial
            .channels
            .iter()
            .map(|(&id, q)| (id, q.len()))
            .collect();
        let (mut mir, tokens) = encode_marked(self.source, SchedulePolicy::RoundRobin, &occupied)?;
        let commit = !mir.output.committed.is_empty();
        let refused = self.refuses()? && !bypass;
        let reverse = (obligation == Obligation::Backward && !refused).then_some(backward);
        let run = encode::encode(self, &mut mir, &tokens, reverse)?;
        let legal = mir.output.no_trap();
        let horizon = eq(&commit.to_string(), &refused.to_string());
        let script = &mut mir.script;
        let claim = match obligation {
            Obligation::Forward => {
                script.assert_named("mir_runs", &legal);
                and(&[run.halted, run.matches, horizon])
            }
            Obligation::NullGuards => {
                script.assert_named("mir_rejects", &not(&legal));
                run.null
            }
            Obligation::Backward => {
                script.assert_named("mir_runs", &legal);
                let reverse_ok = if refused { "true".into() } else { run.restored };
                and(&[run.halted, run.matches, horizon, reverse_ok])
            }
        };
        let inputs = mir
            .inputs
            .values()
            .chain(tokens.values())
            .flatten()
            .cloned()
            .collect();
        let premises = script.clone();
        script.assert_named("spatial_pisa_divergence", &not(&claim));
        let cert = make_cert(
            format!("spatial_pisa_{obligation:?}"),
            &premises,
            script,
            inputs,
        );
        let verdict = decide_in(&Z3::from_env()?, &Cache::live(), &cert, SPATIAL_RLIMIT)?;
        if let Outcome::Refuted(model) = &verdict.outcome {
            replay::verify(self, obligation, backward, bypass, &tokens, model)?;
        }
        Ok(verdict)
    }
}
