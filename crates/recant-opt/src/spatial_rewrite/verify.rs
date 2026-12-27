use super::{Contraction, Error};
use crate::spatial_mir_opt::RewriteProof;
use recant_mir::spatial::{
    ChannelId, Execution, SchedulePolicy, SpatialError, SpatialProgram, SpatialState,
    exec_backward, exec_forward,
};
use std::collections::BTreeMap;

/// Normalize only the representation changes recorded by the two network
/// rewrites. Frame construction here is independent of the emitted MIR.
fn project(
    run: &mut Execution,
    contractions: &[Contraction],
    frames: &BTreeMap<ChannelId, u16>,
) -> Result<(), Error> {
    for step in contractions {
        if !run
            .state
            .registers
            .remove(&step.region)
            .is_some_and(|words| words.iter().all(|&w| w == 0))
            || !run
                .state
                .channels
                .remove(&step.input)
                .is_some_and(|q| q.is_empty())
            || run.transfers.remove(&step.input).as_ref() != run.transfers.get(&step.output)
        {
            return Err(Error::ForwardMismatch);
        }
    }
    for (&id, &bits) in frames {
        let stream = run.transfers.get_mut(&id).ok_or(Error::Structure)?;
        let lanes = usize::from(32 / bits);
        if !stream.len().is_multiple_of(lanes) {
            return Err(Error::Structure);
        }
        *stream = stream
            .chunks_exact(lanes)
            .map(|chunk| {
                chunk
                    .iter()
                    .rev()
                    .fold(0, |word, lane| (word << bits) | lane)
            })
            .collect();
    }
    Ok(())
}

fn same(a: &Execution, b: &Execution) -> bool {
    a.state == b.state && a.transfers == b.transfers && a.committed == b.committed
}

pub(super) fn prove(
    original: &SpatialProgram,
    initial: &SpatialState,
    optimized: &SpatialProgram,
    projected: &SpatialState,
    contractions: &[Contraction],
    frames: &BTreeMap<ChannelId, u16>,
) -> Result<RewriteProof, Error> {
    let mut reference = None;
    let mut proof = RewriteProof {
        forward_policies: 0,
        backward_pairs: 0,
        refused_pairs: 0,
        committed_words: 0,
    };
    for forward in SchedulePolicy::ALL {
        let before = exec_forward(original, initial, forward)?;
        let after = exec_forward(optimized, projected, forward)?;
        let mut expected = before.clone();
        project(&mut expected, contractions, frames)?;
        if !same(&expected, &after) || reference.as_ref().is_some_and(|r| !same(r, &before)) {
            return Err(Error::ForwardMismatch);
        }
        proof.forward_policies += 1;
        proof.committed_words = before.committed.values().map(Vec::len).sum();
        for backward in SchedulePolicy::ALL {
            let a = exec_backward(original, &before.state, backward);
            let b = exec_backward(optimized, &after.state, backward);
            match (a, b) {
                (Ok(a), Ok(b))
                    if before.committed.is_empty()
                        && a.state == *initial
                        && b.state == *projected =>
                {
                    proof.backward_pairs += 1;
                }
                (
                    Err(SpatialError::IrreversibleCommit(x)),
                    Err(SpatialError::IrreversibleCommit(y)),
                ) if x == y && before.committed.contains_key(&x) => {
                    proof.refused_pairs += 1;
                }
                _ => return Err(Error::BackwardMismatch),
            }
        }
        reference.get_or_insert(before);
    }
    Ok(proof)
}
