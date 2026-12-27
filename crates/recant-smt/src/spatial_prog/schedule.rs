use recant_mir::spatial::{ChannelId, ChannelOp, RegionId, SpatialError, SpatialProgram, wf};
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};

/// Deterministic selection among ready region heads.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SchedulePolicy {
    /// Cycle through the traces in declaration order.
    RoundRobin,
    /// Cycle in reverse, starting at the last trace.
    ReverseRoundRobin,
    /// Prefer the largest channel ID, then local operations.
    HighestChannelFirst,
    /// Prefer pops, then local operations, then pushes.
    DrainConsumerFirst,
}

impl SchedulePolicy {
    /// All supported policies in stable order.
    pub const ALL: [Self; 4] = [
        Self::RoundRobin,
        Self::ReverseRoundRobin,
        Self::HighestChannelFirst,
        Self::DrainConsumerFirst,
    ];

    fn priority(self, op: ChannelOp) -> u64 {
        match (self, transfer(op)) {
            (Self::HighestChannelFirst, Some((ch, _))) => u64::from(ch.0) + 1,
            (Self::DrainConsumerFirst, Some((_, false))) => 2,
            (Self::DrainConsumerFirst, None) => 1,
            _ => 0,
        }
    }
}

fn transfer(op: ChannelOp) -> Option<(ChannelId, bool)> {
    use ChannelOp::*;
    match op {
        Send { channel, .. } | Unrecv { channel, .. } => Some((channel, true)),
        Recv { channel, .. } | Unsend { channel, .. } | Commit { channel } => {
            Some((channel, false))
        }
        _ => None,
    }
}

/// Linearize a checked network from empty channels. Tokens and credits
/// depend only on the trace, so no register assignment can influence the
/// order. A blocked region can wait on only one channel. Each channel
/// has at most one blocked endpoint since its capacity is positive.
pub fn schedule(
    program: &SpatialProgram,
    policy: SchedulePolicy,
) -> Result<Vec<(RegionId, ChannelOp)>, SpatialError> {
    schedule_marked(program, policy, &BTreeMap::new())
}

pub(super) fn schedule_marked(
    program: &SpatialProgram,
    policy: SchedulePolicy,
    occupied: &BTreeMap<ChannelId, usize>,
) -> Result<Vec<(RegionId, ChannelOp)>, SpatialError> {
    wf::check(program)?;
    let mut traces: Vec<_> = program.regions.iter().collect();
    if policy == SchedulePolicy::ReverseRoundRobin {
        traces.reverse();
    }
    let mut channels: BTreeMap<_, _> = program
        .topology
        .channels
        .iter()
        .map(|ch| (ch.id, (0usize, ch.capacity)))
        .collect();
    for (&id, &len) in occupied {
        let (count, capacity) = channels
            .get_mut(&id)
            .ok_or(SpatialError::UnknownChannel(id))?;
        if len > *capacity {
            return Err(SpatialError::CapacityExceeded(id));
        }
        *count = len;
    }
    let mut ready = BTreeSet::new();
    let mut blocked = BTreeMap::new();
    let mut pending: Vec<_> = (0..traces.len()).collect();
    let mut pc = vec![0; traces.len()];
    let mut order = Vec::new();
    let mut cursor = (Reverse(u64::MAX), 0);
    loop {
        for i in pending.drain(..) {
            let Some(&op) = traces[i].ops.get(pc[i]) else {
                continue;
            };
            if let Some((key, push)) = transfer(op) {
                let (count, capacity) = channels[&key];
                if (push && count == capacity) || (!push && count == 0) {
                    blocked.insert(key, i);
                    continue;
                }
            }
            ready.insert((Reverse(policy.priority(op)), i));
        }
        let Some(&key) = ready.range(cursor..).next().or_else(|| ready.first()) else {
            return if blocked.is_empty() {
                Ok(order)
            } else {
                Err(SpatialError::Deadlock)
            };
        };
        ready.remove(&key);
        let (_, i) = key;
        let op = traces[i].ops[pc[i]];
        if let Some((id, push)) = transfer(op) {
            let (count, _) = channels
                .get_mut(&id)
                .ok_or(SpatialError::UnknownChannel(id))?;
            if push {
                *count += 1;
            } else {
                *count -= 1;
            }
            if let Some(other) = blocked.remove(&id) {
                pending.push(other);
            }
        }
        if matches!(
            policy,
            SchedulePolicy::RoundRobin | SchedulePolicy::ReverseRoundRobin
        ) {
            cursor = (key.0, i + 1);
        }
        pc[i] += 1;
        pending.push(i);
        order.push((traces[i].region, op));
    }
}
