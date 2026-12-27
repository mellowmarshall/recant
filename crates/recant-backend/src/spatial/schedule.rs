use super::layout::Ring;
use super::{SpatialBackendError, SpatialMemoryMap};
use recant_mir::spatial::{ChannelId, ChannelOp, RegionId, SchedulePolicy, SpatialProgram};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug)]
pub(crate) struct Issue {
    pub region: RegionId,
    pub op: ChannelOp,
    pub slot: Option<usize>,
}

impl Issue {
    pub(crate) fn traffic(&self) -> Option<(ChannelId, bool)> {
        traffic(self.op)
    }
}

fn traffic(op: ChannelOp) -> Option<(ChannelId, bool)> {
    use ChannelOp::*;
    match op {
        Send { channel, .. } | Unrecv { channel, .. } => Some((channel, true)),
        Recv { channel, .. } | Unsend { channel, .. } | Commit { channel } => {
            Some((channel, false))
        }
        _ => None,
    }
}

/// Kahn frontier compressed to one candidate per trace. In a checked SPSC
/// stream, only the opposite endpoint can provide a missing token or credit.
/// Once ready, an operation stays ready until issued.
struct Frontier<'a> {
    program: &'a SpatialProgram,
    memory: &'a SpatialMemoryMap,
    policy: SchedulePolicy,
    periods: BTreeMap<RegionId, u64>,
    pc: Vec<usize>,
    queued: Vec<bool>,
    ready: BTreeSet<(u128, usize)>,
}

impl Frontier<'_> {
    fn offer(&mut self, rank: usize, now: u128, rings: &BTreeMap<ChannelId, Ring>) {
        let body = &self.program.regions[rank];
        let Some(&op) = body.ops.get(self.pc[rank]) else {
            return;
        };
        if self.queued[rank] {
            return;
        }
        let flow = traffic(op);
        if let Some((id, push)) = flow {
            let len = rings[&id].len;
            if (push && len == self.memory.channels[&id].len()) || (!push && len == 0) {
                return;
            }
        }
        let priority = match self.policy {
            SchedulePolicy::RoundRobin => 0,
            SchedulePolicy::ClockDriven => {
                let period = u128::from(self.periods[&body.region]);
                (now / period + 1) * period
            }
            SchedulePolicy::ProducerFirst | SchedulePolicy::ConsumerFirst => match flow {
                None => 1,
                Some((_, push)) if push == (self.policy == SchedulePolicy::ProducerFirst) => 0,
                _ => 2,
            },
        };
        self.ready.insert((priority, rank));
        self.queued[rank] = true;
    }
}

/// Resolve dependencies using declared capacities. Balanced flow leaves
/// the initial lengths intact, ready for physical slot assignment.
pub(super) fn plan(
    program: &SpatialProgram,
    memory: &SpatialMemoryMap,
    policy: SchedulePolicy,
    rings: &mut BTreeMap<ChannelId, Ring>,
) -> Result<Vec<Issue>, SpatialBackendError> {
    let ranks: BTreeMap<_, _> = program
        .regions
        .iter()
        .enumerate()
        .map(|(i, r)| (r.region, i))
        .collect();
    let peers: BTreeMap<_, _> = program
        .topology
        .channels
        .iter()
        .map(|c| (c.id, (ranks[&c.src], ranks[&c.dst])))
        .collect();
    let mut frontier = Frontier {
        program,
        memory,
        policy,
        periods: program
            .topology
            .regions
            .iter()
            .map(|r| (r.id, r.clock_period_ps))
            .collect(),
        pc: vec![0; ranks.len()],
        queued: vec![false; ranks.len()],
        ready: BTreeSet::new(),
    };
    for rank in 0..ranks.len() {
        frontier.offer(rank, 0, rings);
    }
    let count = program.regions.iter().map(|r| r.ops.len()).sum();
    let mut order = Vec::with_capacity(count);
    let mut cursor = 0;
    while let Some(&key) = frontier
        .ready
        .range((0, cursor)..)
        .next()
        .or_else(|| frontier.ready.first())
    {
        let (time, rank) = key;
        frontier.ready.remove(&key);
        frontier.queued[rank] = false;
        if policy == SchedulePolicy::RoundRobin {
            cursor = rank + 1;
        }
        let body = &program.regions[rank];
        let op = body.ops[frontier.pc[rank]];
        frontier.pc[rank] += 1;
        if let Some((id, push)) = traffic(op) {
            let ring = rings.get_mut(&id).unwrap();
            if push {
                ring.len += 1;
            } else {
                ring.len -= 1;
            }
            let (src, dst) = peers[&id];
            frontier.offer(if rank == src { dst } else { src }, time, rings);
        }
        order.push(Issue {
            region: body.region,
            op,
            slot: None,
        });
        frontier.offer(rank, time, rings);
    }
    if order.len() != count {
        return Err(SpatialBackendError::Deadlock);
    }
    Ok(order)
}
