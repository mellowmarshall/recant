use super::{ChannelOp, RegionId, RegionSpec, SchedulePolicy, SpatialError};
use std::collections::BTreeSet;

struct Step {
    rank: usize,
    region: RegionId,
    period: u64,
    op: ChannelOp,
    waiting: usize,
    successors: Vec<usize>,
}

impl Step {
    fn priority(&self, policy: SchedulePolicy, now: u128) -> u128 {
        match policy {
            SchedulePolicy::RoundRobin => 0,
            SchedulePolicy::ClockDriven => {
                let period = u128::from(self.period);
                (now / period + 1) * period
            }
            SchedulePolicy::ProducerFirst | SchedulePolicy::ConsumerFirst => {
                if self.op.channel().is_none() {
                    1
                } else if self.op.pushes() == (policy == SchedulePolicy::ProducerFirst) {
                    0
                } else {
                    2
                }
            }
        }
    }
}

#[derive(Default)]
pub(super) struct Plan(Vec<Step>);

impl Plan {
    pub fn add(&mut self, rank: usize, region: &RegionSpec, op: ChannelOp) -> usize {
        let step = self.0.len();
        self.0.push(Step {
            rank,
            region: region.id,
            period: region.clock_period_ps,
            op,
            waiting: 0,
            successors: Vec::new(),
        });
        step
    }

    pub fn before(&mut self, from: usize, to: usize) {
        self.0[from].successors.push(to);
        self.0[to].waiting += 1;
    }

    /// Kahn's algorithm with at most one ready step per region. A clocked
    /// successor runs on the first edge strictly after its last dependency.
    /// A stalled region can skip arbitrarily many edges in constant time.
    pub fn order(
        mut self,
        policy: SchedulePolicy,
    ) -> Result<Vec<(RegionId, ChannelOp)>, SpatialError> {
        let mut ready = BTreeSet::new();
        for (i, step) in self.0.iter().enumerate() {
            if step.waiting == 0 {
                ready.insert((step.priority(policy, 0), step.rank, i));
            }
        }
        let mut cursor = 0;
        let mut order = Vec::with_capacity(self.0.len());
        while let Some(&key) = ready
            .range((0, cursor, 0)..)
            .next()
            .or_else(|| ready.first())
        {
            ready.remove(&key);
            let (time, rank, i) = key;
            if policy == SchedulePolicy::RoundRobin {
                cursor = rank + 1;
            }
            order.push((self.0[i].region, self.0[i].op));
            for next in std::mem::take(&mut self.0[i].successors) {
                let step = &mut self.0[next];
                step.waiting -= 1;
                if step.waiting == 0 {
                    ready.insert((step.priority(policy, time), step.rank, next));
                }
            }
        }
        if order.len() != self.0.len() {
            return Err(SpatialError::Deadlock);
        }
        Ok(order)
    }
}
