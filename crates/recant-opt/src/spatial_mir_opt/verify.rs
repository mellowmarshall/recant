use super::SpatialMirOptError;
use recant_mir::spatial::{
    ChannelId, Execution, SchedulePolicy, SpatialError, SpatialProgram, SpatialState,
    exec_backward, exec_forward, wf,
};

type Error = SpatialMirOptError;

/// An execution witness for one supplied state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RewriteProof {
    /// Forward policies agreeing with the baseline round-robin run.
    pub forward_policies: usize,
    /// Policy pairs restoring the input on both programs.
    pub backward_pairs: usize,
    /// Policy pairs refusing to undo the same irreversible commitment.
    pub refused_pairs: usize,
    /// Words committed across all horizons in one traversal.
    pub committed_words: usize,
}

fn equal(a: &Execution, b: &Execution) -> bool {
    a.state == b.state && a.transfers == b.transfers && a.committed == b.committed
}

/// Only the four physical fields are mutable. In particular a trace
/// change is invalid even if the chosen input masks its effects.
fn check_structure(a: &SpatialProgram, b: &SpatialProgram) -> Result<(), Error> {
    let mut allowed = a.clone();
    for (r, new) in allowed.topology.regions.iter_mut().zip(&b.topology.regions) {
        r.arch = new.arch;
        r.clock_period_ps = new.clock_period_ps;
    }
    for (ch, new) in allowed
        .topology
        .channels
        .iter_mut()
        .zip(&b.topology.channels)
    {
        ch.link = new.link;
        ch.capacity = new.capacity;
    }
    if &allowed != b {
        return Err(Error::Structure);
    }
    Ok(())
}

/// Check both programs against one reference, including FIFO order,
/// per-channel transfer logs and committed words. Inverse equality
/// includes every original resident token and excludes any extra word.
pub fn verify_rewrite_equivalence(
    baseline: &SpatialProgram,
    optimized: &SpatialProgram,
    initial: &SpatialState,
) -> Result<RewriteProof, Error> {
    wf::check(baseline)?;
    wf::check(optimized)?;
    check_structure(baseline, optimized)?;
    let mut reference = None;
    let mut proof = RewriteProof {
        forward_policies: 0,
        backward_pairs: 0,
        refused_pairs: 0,
        committed_words: 0,
    };
    for forward in SchedulePolicy::ALL {
        let before = exec_forward(baseline, initial, forward)?;
        let after = exec_forward(optimized, initial, forward)?;
        if !equal(&before, &after) || reference.as_ref().is_some_and(|r| !equal(r, &before)) {
            return Err(Error::ForwardMismatch);
        }
        proof.forward_policies += 1;
        proof.committed_words = after.committed.values().map(Vec::len).sum();
        for backward in SchedulePolicy::ALL {
            let a = exec_backward(baseline, &before.state, backward);
            let b = exec_backward(optimized, &after.state, backward);
            match (a, b) {
                (Ok(a), Ok(b))
                    if proof.committed_words == 0 && equal(&a, &b) && a.state == *initial =>
                {
                    proof.backward_pairs += 1;
                }
                (
                    Err(SpatialError::IrreversibleCommit(x)),
                    Err(SpatialError::IrreversibleCommit(y)),
                ) if x == y && after.committed.contains_key(&x) => {
                    proof.refused_pairs += 1;
                }
                _ => return Err(Error::BackwardMismatch),
            }
        }
        reference.get_or_insert(before);
    }
    Ok(proof)
}

/// Run the live program, then reduce exactly one FIFO by one word.
/// Only an actual MIR deadlock counts. A zero capacity, an input that
/// no longer fits, or a register guard cannot serve as the witness.
pub fn prove_tight_liveness(
    optimized: &SpatialProgram,
    initial: &SpatialState,
    channel: ChannelId,
) -> Result<(), Error> {
    let mut reduced = optimized.clone();
    let ch = reduced
        .topology
        .channels
        .iter_mut()
        .find(|c| c.id == channel)
        .ok_or(SpatialError::UnknownChannel(channel))?;
    if ch.capacity < 2 {
        return Err(Error::NotTight(channel));
    }
    ch.capacity -= 1;
    for policy in SchedulePolicy::ALL {
        exec_forward(optimized, initial, policy)?;
        if exec_forward(&reduced, initial, policy) != Err(SpatialError::Deadlock) {
            return Err(Error::NotTight(channel));
        }
    }
    Ok(())
}
