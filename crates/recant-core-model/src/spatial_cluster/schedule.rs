use std::collections::{BTreeMap, BTreeSet};

use super::{IslandOp, SchedulePolicy, SpatialCoreTopology, SpatialError};

#[derive(Default)]
struct Flow {
    pushes: Vec<usize>,
    pops: Vec<usize>,
}

struct Node {
    island: usize,
    index: usize,
    dependencies: usize,
    successors: Vec<usize>,
    ready_at: u64,
}

/// The nth pop needs token n. Push n + capacity needs the credit from
/// pop n. Only those edges and program order constrain physical time.
/// A Kahn tie-break changes the evaluation order, never the timestamps.
#[derive(Default)]
pub(super) struct Plan(Vec<Node>);

impl Plan {
    fn edge(&mut self, from: usize, to: usize) {
        self.0[from].successors.push(to);
        self.0[to].dependencies += 1;
    }

    pub(super) fn run(
        topology: &SpatialCoreTopology,
        policy: SchedulePolicy,
        back: bool,
        mut perform: impl FnMut(usize, usize, u64) -> Result<u64, SpatialError>,
    ) -> Result<(), SpatialError> {
        let mut plan = Self::default();
        let mut flows = BTreeMap::<u32, Flow>::new();
        for (island, spec) in topology.islands.iter().enumerate() {
            let n = spec.program.len();
            for pos in 0..n {
                let index = if back { n - 1 - pos } else { pos };
                let op = &spec.program[index];
                let i = plan.0.len();
                plan.0.push(Node {
                    island,
                    index,
                    dependencies: 0,
                    successors: Vec::new(),
                    ready_at: 0,
                });
                if pos > 0 {
                    plan.edge(i - 1, i);
                }
                if let Some(key) = op.channel() {
                    let flow = flows.entry(key).or_default();
                    if op.pushes(back) {
                        flow.pushes.push(i);
                    } else {
                        flow.pops.push(i);
                    }
                }
            }
        }
        for b in &topology.bridges {
            let Some(flow) = flows.get(&b.id) else {
                continue;
            };
            if flow.pops.len() > flow.pushes.len() {
                return Err(SpatialError::Deadlock);
            }
            for (&push, &pop) in flow.pushes.iter().zip(&flow.pops) {
                plan.edge(push, pop);
            }
            for (&pop, &push) in flow.pops.iter().zip(flow.pushes.iter().skip(b.capacity)) {
                plan.edge(pop, push);
            }
        }
        let ranks = topology.islands.len();
        let key = |i, node: &Node| {
            let rank = node.island;
            let op = &topology.islands[rank].program[node.index];
            let (priority, rank) = match policy {
                SchedulePolicy::RoundRobin => (0, rank),
                SchedulePolicy::ReverseRoundRobin => (0, ranks - rank - 1),
                SchedulePolicy::ConsumerFirst => (
                    match op {
                        IslandOp::RunPipeline { .. } => 1,
                        _ if op.pushes(back) => 2,
                        _ => 0,
                    },
                    rank,
                ),
                SchedulePolicy::HighestChannelFirst => (
                    op.channel()
                        .map_or(u64::from(u32::MAX) + 1, |c| u64::from(u32::MAX - c)),
                    rank,
                ),
            };
            (priority, rank, i)
        };
        let mut ready = BTreeSet::new();
        for (i, node) in plan.0.iter().enumerate() {
            if node.dependencies == 0 {
                ready.insert(key(i, node));
            }
        }
        let mut cursor = 0;
        let mut remaining = plan.0.len();
        while let Some(&entry) = ready
            .range((0, cursor, 0)..)
            .next()
            .or_else(|| ready.first())
        {
            ready.remove(&entry);
            let (_, rank, i) = entry;
            if matches!(
                policy,
                SchedulePolicy::RoundRobin | SchedulePolicy::ReverseRoundRobin
            ) {
                cursor = rank + 1;
            }
            let node = &mut plan.0[i];
            let time = perform(node.island, node.index, node.ready_at)?;
            remaining -= 1;
            for j in std::mem::take(&mut node.successors) {
                let next = &mut plan.0[j];
                next.dependencies -= 1;
                next.ready_at = next.ready_at.max(time);
                if next.dependencies == 0 {
                    ready.insert(key(j, next));
                }
            }
        }
        if remaining != 0 {
            return Err(SpatialError::Deadlock);
        }
        Ok(())
    }
}
