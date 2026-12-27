use super::{Cycle, Metrics, SchedulePolicy, Trace};
use crate::spatial_cluster::{ChannelId, ClusterState, IslandId};
use std::collections::{BTreeMap, BTreeSet};

#[doc = "Stable coordinates of changed data, including changes isolated to memory or control state."]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Locations {
    #[doc = "Islands with changed state or issue activity."]
    pub islands: BTreeSet<IslandId>,
    #[doc = "Changed register words or park flags."]
    pub registers: BTreeSet<(IslandId, usize)>,
    #[doc = "Changed data memory words."]
    pub memory: BTreeSet<(IslandId, usize)>,
    #[doc = "Changed rings, including receipt and occupancy changes."]
    pub channels: BTreeSet<ChannelId>,
}

fn keys<K: Copy + Ord, V>(left: &BTreeMap<K, V>, right: &BTreeMap<K, V>) -> BTreeSet<K> {
    left.keys().chain(right.keys()).copied().collect()
}

impl Locations {
    #[doc = "Whether every compared location matched."]
    pub fn is_empty(&self) -> bool {
        self.islands.is_empty()
            && self.registers.is_empty()
            && self.memory.is_empty()
            && self.channels.is_empty()
    }

    pub(super) fn between(left: &ClusterState, right: &ClusterState, exact: bool) -> Self {
        let mut changes = Self::default();
        for id in keys(&left.machines, &right.machines) {
            let (Some(a), Some(b)) = (left.machines.get(&id), right.machines.get(&id)) else {
                changes.islands.insert(id);
                continue;
            };
            if a == b {
                continue;
            }
            if exact
                || a.prog == b.prog
                || a.br != b.br
                || a.dir != b.dir
                || a.input != b.input
                || a.output != b.output
            {
                changes.islands.insert(id);
            }
            let mut collect = |before: &[u32], after: &[u32], out: &mut BTreeSet<_>| {
                for index in 0..before.len().max(after.len()) {
                    if before.get(index) != after.get(index) {
                        out.insert((id, index));
                        changes.islands.insert(id);
                    }
                }
            };
            collect(&a.regs, &b.regs, &mut changes.registers);
            collect(&a.park, &b.park, &mut changes.registers);
            collect(&a.mem, &b.mem, &mut changes.memory);
        }
        for id in keys(&left.channels, &right.channels) {
            if left.channels.get(&id) != right.channels.get(&id) {
                changes.channels.insert(id);
            }
        }
        changes
    }

    pub(super) fn observe(&mut self, a: &Cycle, b: &Cycle) {
        if (a.island, a.action, a.instruction) != (b.island, b.action, b.instruction) {
            self.islands.extend([a.island, b.island]);
        }
        for id in keys(&a.islands, &b.islands) {
            let (left, right) = (a.islands.get(&id), b.islands.get(&id));
            if left != right {
                self.islands.insert(id);
                if let (Some(l), Some(r)) = (left, right) {
                    for index in 0..l.registers.len().max(r.registers.len()) {
                        if l.registers.get(index) != r.registers.get(index) {
                            self.registers.insert((id, index));
                        }
                    }
                }
            }
        }
        for id in keys(&a.channels, &b.channels) {
            let occupancy = |cycle: &Cycle| cycle.channels.get(&id).map(|c| c.occupancy);
            if occupancy(a) != occupancy(b) {
                self.channels.insert(id);
            }
        }
        if a.word != b.word {
            self.islands.extend([a.island, b.island]);
            self.channels.extend(a.action.channel());
            self.channels.extend(b.action.channel());
        }
    }
}

#[doc = "First issue, PC, register, payload or occupancy disagreement. Cycle zero denotes different input states."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Divergence {
    #[doc = "First unequal tick."]
    pub cycle: usize,
    #[doc = "Every changed coordinate on that tick."]
    pub locations: Locations,
}

fn first_difference(left: &Trace, right: &Trace, input: Locations) -> Option<Divergence> {
    if !input.is_empty() {
        return Some(Divergence {
            cycle: 0,
            locations: input,
        });
    }
    for (a, b) in left.cycles.iter().zip(&right.cycles) {
        let mut locations = Locations::default();
        locations.observe(a, b);
        if !locations.is_empty() {
            return Some(Divergence {
                cycle: a.cycle,
                locations,
            });
        }
    }
    let shared = left.cycles.len().min(right.cycles.len());
    let extra = left
        .cycles
        .get(shared)
        .or_else(|| right.cycles.get(shared))?;
    let mut locations = Locations::default();
    locations.islands.insert(extra.island);
    locations.channels.extend(extra.action.channel());
    Some(Divergence {
        cycle: extra.cycle,
        locations,
    })
}

#[doc = "Timing differences are independent of endpoint equivalence. All deltas are right minus left."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Comparison {
    #[doc = "Reference issue policy."]
    pub left: SchedulePolicy,
    #[doc = "Candidate issue policy."]
    pub right: SchedulePolicy,
    #[doc = "Reference counters."]
    pub baseline: Metrics,
    #[doc = "Candidate counters."]
    pub candidate: Metrics,
    #[doc = "First difference, even when both results agree."]
    pub first: Option<Divergence>,
    #[doc = "Peak word count differences by link."]
    pub peak_delta: BTreeMap<ChannelId, i64>,
    #[doc = "Change in total blocked endpoints."]
    pub stall_delta: i128,
    #[doc = "Change in logical completion time."]
    pub makespan_delta_ps: i128,
    #[doc = "Different registers, memory, flags, control state and physical rings. Distinct programs may halt at distinct addresses."]
    pub terminal: Locations,
    #[doc = "Both runs restored their entry states or stopped at the same verified commit boundary."]
    pub backward_equivalent: bool,
}

impl Comparison {
    #[doc = "Exact data agreement and verified uncomputation or matching commit refusal."]
    pub fn equivalent(&self) -> bool {
        self.terminal.is_empty() && self.backward_equivalent
    }
}

#[doc = "Analyze two recorded paths without executing either image again."]
pub fn compare_traces(left: &Trace, right: &Trace) -> Comparison {
    let (a, b) = (&left.metrics, &right.metrics);
    let peak_delta = keys(&a.channels, &b.channels)
        .into_iter()
        .map(|id| {
            let peak =
                |metrics: &Metrics| metrics.channels.get(&id).map_or(0, |row| row.peak as i64);
            (id, peak(b) - peak(a))
        })
        .collect();
    let restored = |t: &Trace| {
        t.residual.is_empty() && (t.metrics.horizon.is_some() || t.reversed == t.initial)
    };
    let mut input = Locations::between(&left.initial, &right.initial, false);
    for (id, machine) in &left.initial.machines {
        if right
            .initial
            .machines
            .get(id)
            .is_some_and(|m| m.pc != machine.pc)
        {
            input.islands.insert(*id);
        }
    }
    let same_input = input.is_empty();
    Comparison {
        left: left.policy,
        right: right.policy,
        baseline: a.clone(),
        candidate: b.clone(),
        first: first_difference(left, right, input),
        peak_delta,
        stall_delta: b.stalls() as i128 - a.stalls() as i128,
        makespan_delta_ps: b.makespan_ps as i128 - a.makespan_ps as i128,
        terminal: Locations::between(&left.terminal, &right.terminal, false),
        backward_equivalent: restored(left)
            && restored(right)
            && a.horizon == b.horizon
            && a.receipts == b.receipts
            && same_input,
    }
}
