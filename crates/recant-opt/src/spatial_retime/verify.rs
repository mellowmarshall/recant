use super::{Error, schedule::registers, trace::port};
use crate::spatial_mir_opt::RewriteProof;
use recant_mir::spatial::{
    ChannelId, ChannelOp, Execution, SchedulePolicy, SpatialError, SpatialProgram, SpatialState,
    exec_backward, verify_schedule_invariance, wf,
};
use std::collections::BTreeMap;

#[derive(Default, PartialEq, Eq)]
struct Dependencies {
    commits: Vec<(usize, ChannelId)>,
    registers: BTreeMap<usize, Vec<(usize, ChannelOp)>>,
    streams: BTreeMap<ChannelId, Vec<(usize, ChannelOp)>>,
}

fn dependencies(ops: &[ChannelOp]) -> Dependencies {
    let mut result = Dependencies::default();
    for (pc, &op) in ops.iter().enumerate() {
        if let ChannelOp::Commit { channel } = op {
            result.commits.push((pc, channel));
        }
        let entry = (result.commits.len(), op);
        for reg in registers(op).into_iter().flatten() {
            result.registers.entry(reg).or_default().push(entry);
        }
        if let Some((id, _)) = port(op) {
            result.streams.entry(id).or_default().push(entry);
        }
    }
    result
}

fn structure(a: &SpatialProgram, b: &SpatialProgram) -> bool {
    let mut topology = a.topology.clone();
    for (channel, new) in topology.channels.iter_mut().zip(&b.topology.channels) {
        channel.capacity = new.capacity;
    }
    topology == b.topology
        && a.regions.len() == b.regions.len()
        && a.regions.iter().zip(&b.regions).all(|(x, y)| {
            x.region == y.region
                && x.allows_horizon == y.allows_horizon
                && dependencies(&x.ops) == dependencies(&y.ops)
        })
}

fn same(a: &Execution, b: &Execution) -> bool {
    a.state == b.state && a.transfers == b.transfers && a.committed == b.committed
}

#[doc = "Check register and FIFO order within every commit interval. Compare all
four forward policies, then each inverse policy from their common output.
Each successful inverse or identical refusal covers four forward runs."]
pub fn verify(
    original: &SpatialProgram,
    optimized: &SpatialProgram,
    initial: &SpatialState,
) -> Result<RewriteProof, Error> {
    wf::check(original)?;
    wf::check(optimized)?;
    if !structure(original, optimized) {
        return Err(Error::Structure);
    }
    let before = verify_schedule_invariance(original, initial)?;
    let after = verify_schedule_invariance(optimized, initial)?;
    if !same(&before, &after) {
        return Err(Error::Mismatch);
    }
    let mut proof = RewriteProof {
        forward_policies: SchedulePolicy::ALL.len(),
        backward_pairs: 0,
        refused_pairs: 0,
        committed_words: after.committed.values().map(Vec::len).sum(),
    };
    for policy in SchedulePolicy::ALL {
        let a = exec_backward(original, &before.state, policy);
        let b = exec_backward(optimized, &after.state, policy);
        match (a, b) {
            (Ok(x), Ok(y)) if same(&x, &y) && x.state == *initial && after.committed.is_empty() => {
                proof.backward_pairs += proof.forward_policies;
            }
            (
                Err(SpatialError::IrreversibleCommit(x)),
                Err(SpatialError::IrreversibleCommit(y)),
            ) if x == y && after.committed.contains_key(&x) => {
                proof.refused_pairs += proof.forward_policies;
            }
            _ => return Err(Error::Mismatch),
        }
    }
    Ok(proof)
}
