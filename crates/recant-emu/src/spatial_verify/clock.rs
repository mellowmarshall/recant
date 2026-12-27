use super::trace::FifoSample;
use crate::spatial_cluster::{ChannelId, ClusterError, IslandAction, SpatialClusterSpec};
use crate::spatial_debug::Session;
use std::collections::BTreeMap;

#[doc = "Issue one ready action at a time. A compute segment keeps its turn until completion."]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum SchedulePolicy {
    #[doc = "Earliest available local edge, then declaration order."]
    ClockDriven,
    #[doc = "Rotate in declaration order after each action."]
    RoundRobin,
    #[doc = "Prefer consumers, then compute, then producers."]
    Priority,
    #[doc = "Prefer producers, then compute, then consumers, with reverse declaration ties."]
    Adversarial,
}

impl SchedulePolicy {
    #[doc = "Canonical suite and report order."]
    pub const ALL: [Self; 4] = [
        Self::ClockDriven,
        Self::RoundRobin,
        Self::Priority,
        Self::Adversarial,
    ];
}

pub(super) struct Issue {
    pub index: usize,
    pub action: IslandAction,
    start: u128,
    slot: Option<(ChannelId, usize)>,
}

pub(super) struct Clock {
    policy: SchedulePolicy,
    cursor: usize,
    active: Option<usize>,
    finish: Vec<u128>,
    available: BTreeMap<(ChannelId, usize), u128>,
}

impl Clock {
    pub fn new(policy: SchedulePolicy, count: usize) -> Self {
        Self {
            policy,
            cursor: 0,
            active: None,
            finish: vec![0; count],
            available: BTreeMap::new(),
        }
    }

    fn rank(&self, issue: &Issue) -> (u128, usize) {
        let i = issue.index;
        let n = self.finish.len();
        let priority = match issue.action {
            IslandAction::Send { .. } => 2,
            IslandAction::Recv { .. } | IslandAction::Commit { .. } => 0,
            _ => 1,
        };
        match self.policy {
            SchedulePolicy::ClockDriven => (issue.start, i),
            SchedulePolicy::RoundRobin => (0, (i + n - self.cursor) % n),
            SchedulePolicy::Priority => (priority, i),
            SchedulePolicy::Adversarial => (2 - priority, n - i - 1),
        }
    }

    pub fn select(
        &self,
        spec: &SpatialClusterSpec,
        session: &Session<'_>,
        fifos: &mut BTreeMap<ChannelId, FifoSample>,
    ) -> Result<Option<Issue>, ClusterError> {
        let mut selected = None;
        let mut pending = false;
        for (index, island) in spec.islands.iter().enumerate() {
            let Some(action) = session.pending(index) else {
                continue;
            };
            pending = true;
            let slot = if let Some(id) = action.channel() {
                let ring = &session.state().channels[&id];
                if !ring.ready(action, false) {
                    fifos.get_mut(&id).unwrap().stalls += 1;
                    continue;
                }
                let pos = if matches!(action, IslandAction::Send { .. }) {
                    ring.tail()
                } else {
                    ring.head
                };
                Some((id, pos))
            } else {
                None
            };
            if self.active.is_some_and(|i| i != index) {
                continue;
            }
            let ready = slot
                .and_then(|k| self.available.get(&k))
                .copied()
                .unwrap_or(0);
            let period = u128::from(island.clock_period_ps);
            let start = self.finish[index].max(ready).div_ceil(period) * period;
            let issue = Issue {
                index,
                action,
                start,
                slot,
            };
            if selected
                .as_ref()
                .is_none_or(|best| self.rank(&issue) < self.rank(best))
            {
                selected = Some(issue);
            }
        }
        if pending && selected.is_none() {
            return Err(ClusterError::Deadlock);
        }
        Ok(selected)
    }

    pub fn advance(&mut self, issue: &Issue, period: u64, complete: bool, worked: bool) {
        let i = issue.index;
        let finish = issue.start + u128::from(period) * u128::from(worked);
        self.finish[i] = finish;
        if let Some(key) = issue.slot {
            self.available.insert(key, finish);
        }
        self.active = (!complete).then_some(i);
        self.cursor = (i + 1) % self.finish.len();
    }

    pub fn makespan(&self) -> u128 {
        self.finish.iter().copied().max().unwrap_or(0)
    }
}
