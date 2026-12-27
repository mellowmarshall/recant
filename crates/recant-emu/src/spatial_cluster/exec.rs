use super::{
    ChannelId, ChannelState, ClusterError, ClusterProfile, IslandAction, IslandId, IslandProfile,
    SpatialClusterSpec, topology::validate_and_count_commits,
};
use crate::machine::{Dir, Machine, Trap};
use crate::step::{DEFAULT_STEPS, bstep, fstep};
use std::collections::BTreeMap;

/// Choice among ready actions. No policy may skip a blocked local action.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SchedulePolicy {
    /// Rotate in declaration order.
    RoundRobin,
    /// Rotate in reverse declaration order.
    ReverseRoundRobin,
    /// Prefer actions that consume data in the current direction.
    ConsumerFirst,
    /// Prefer the largest ready channel ID, then compute.
    HighestChannelFirst,
}

impl SchedulePolicy {
    /// All policies in canonical test order.
    pub const ALL: [Self; 4] = [
        Self::RoundRobin,
        Self::ReverseRoundRobin,
        Self::ConsumerFirst,
        Self::HighestChannelFirst,
    ];
}

/// All architectural state, including physical ring contents and indices.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClusterState {
    /// Full PISA-T machine for each island.
    pub machines: BTreeMap<IslandId, Machine>,
    /// One ring per declared channel.
    pub channels: BTreeMap<ChannelId, ChannelState>,
}

impl ClusterState {
    /// Validate the network and create its starting state.
    pub fn initial(spec: &SpatialClusterSpec) -> Result<Self, ClusterError> {
        let limits = validate_and_count_commits(spec)?;
        let mut channels = BTreeMap::new();
        for ch in &spec.channels {
            channels.insert(
                ch.id,
                ChannelState::new(ch, limits.get(&ch.id).copied().unwrap_or_default())?,
            );
        }
        Ok(Self {
            machines: spec.islands.iter().map(|i| (i.id, i.machine())).collect(),
            channels,
        })
    }
}

/// A completed traversal. The state, trace lengths and borrowed specification
/// stay together so an inverse can never run against a mismatched topology.
#[derive(Debug)]
pub struct SpatialCluster<'a> {
    spec: &'a SpatialClusterSpec,
    state: ClusterState,
    segments: Vec<Vec<u64>>,
    schedule: Vec<IslandId>,
    profile: ClusterProfile,
}

impl SpatialCluster<'_> {
    /// Forward endpoint.
    pub fn state(&self) -> &ClusterState {
        &self.state
    }

    /// Island selected for each action, for inspecting policy decisions only.
    pub fn schedule(&self) -> &[IslandId] {
        &self.schedule
    }

    /// Schedule-independent dynamic attribution.
    pub fn profile(&self) -> &ClusterProfile {
        &self.profile
    }
}

pub(crate) struct Scheduler<'a> {
    spec: &'a SpatialClusterSpec,
    policy: SchedulePolicy,
    backward: bool,
    cursor: usize,
    issued: Vec<usize>,
}

impl<'a> Scheduler<'a> {
    pub(crate) fn new(
        spec: &'a SpatialClusterSpec,
        policy: SchedulePolicy,
        backward: bool,
    ) -> Self {
        Self {
            spec,
            policy,
            backward,
            cursor: 0,
            issued: vec![0; spec.islands.len()],
        }
    }

    fn priority(&self, op: IslandAction) -> u64 {
        match self.policy {
            SchedulePolicy::ConsumerFirst => {
                let send = matches!(op, IslandAction::Send { .. });
                if op.channel().is_none() {
                    1
                } else if send == self.backward {
                    2
                } else {
                    0
                }
            }
            SchedulePolicy::HighestChannelFirst => op.channel().map_or(0, |id| u64::from(id.0) + 1),
            _ => 0,
        }
    }

    pub(crate) fn pending(&self, i: usize) -> Option<IslandAction> {
        let actions = &self.spec.islands[i].actions;
        let count = self.issued[i];
        (count < actions.len()).then(|| {
            actions[if self.backward {
                actions.len() - 1 - count
            } else {
                count
            }]
        })
    }

    /// Select without consuming the action. A debugger may pause inside it.
    pub(crate) fn select(
        &self,
        state: &ClusterState,
    ) -> Result<Option<(usize, IslandAction)>, ClusterError> {
        let n = self.issued.len();
        let mut pending = false;
        let mut best = None;
        let mut priority = None;
        for offset in 0..n {
            let k = (self.cursor + offset) % n;
            let i = if self.policy == SchedulePolicy::ReverseRoundRobin {
                n - 1 - k
            } else {
                k
            };
            let Some(op) = self.pending(i) else {
                continue;
            };
            pending = true;
            if let Some(id) = op.channel()
                && !state.channels[&id].ready(op, self.backward)
            {
                continue;
            }
            let rank = self.priority(op);
            if priority.is_none_or(|p| rank > p) {
                best = Some((i, op));
                priority = Some(rank);
                if matches!(
                    self.policy,
                    SchedulePolicy::RoundRobin | SchedulePolicy::ReverseRoundRobin
                ) {
                    break;
                }
            }
        }
        if pending && best.is_none() {
            Err(ClusterError::Deadlock)
        } else {
            Ok(best)
        }
    }

    /// Complete a selected action and return the old rotation cursor.
    pub(crate) fn advance(&mut self, i: usize) -> usize {
        self.issued[i] += 1;
        let n = self.issued.len();
        let k = if self.policy == SchedulePolicy::ReverseRoundRobin {
            n - 1 - i
        } else {
            i
        };
        std::mem::replace(&mut self.cursor, (k + 1) % n)
    }

    pub(crate) fn rewind(&mut self, i: usize, cursor: usize) {
        self.issued[i] -= 1;
        self.cursor = cursor;
    }

    fn next(
        &mut self,
        state: &ClusterState,
    ) -> Result<Option<(usize, IslandAction)>, ClusterError> {
        let selected = self.select(state)?;
        if let Some((i, _)) = selected {
            self.advance(i);
        }
        Ok(selected)
    }
}

impl IslandAction {
    pub(crate) fn segment_limit(self) -> u64 {
        match self {
            Self::RunPisa { steps } => steps,
            Self::RunUntilHalt => DEFAULT_STEPS,
            Self::RunPisaSegment { max_steps } => max_steps,
            _ => unreachable!("channel action in a compute segment"),
        }
    }

    /// Attempt one instruction. False means a permitted terminating HALT.
    pub(crate) fn step_segment(
        self,
        id: IslandId,
        machine: &mut Machine,
    ) -> Result<bool, ClusterError> {
        recant_meter::charge(recant_meter::Unit::Emu, 1);
        match fstep(machine) {
            Ok(()) => Ok(true),
            Err(Trap::THalt) if !matches!(self, Self::RunPisa { .. }) => Ok(false),
            Err(trap) => Err(ClusterError::Pisa(id, machine.pc, trap)),
        }
    }
}

fn run_segment(
    id: IslandId,
    machine: &mut Machine,
    op: IslandAction,
    profile: &mut IslandProfile,
) -> Result<u64, ClusterError> {
    let limit = op.segment_limit();
    for done in 0..limit {
        let pc = machine.pc;
        if !op.step_segment(id, machine)? {
            return Ok(done);
        }
        profile.record_pc(pc);
    }
    if op == IslandAction::RunUntilHalt {
        return Err(ClusterError::StepLimit(id));
    }
    Ok(limit)
}

/// Run from fresh state. A failed traversal exposes no partial changes.
/// Each ready move uses the next fixed token or credit of one SPSC stream.
/// Concurrent moves at opposite ends of a partly occupied ring commute.
pub fn exec_forward(
    spec: &SpatialClusterSpec,
    policy: SchedulePolicy,
) -> Result<SpatialCluster<'_>, ClusterError> {
    let mut state = ClusterState::initial(spec)?;
    let mut scheduler = Scheduler::new(spec, policy, false);
    let mut profile = ClusterProfile::new(spec);
    let mut segments = vec![Vec::new(); spec.islands.len()];
    let mut schedule = Vec::new();
    let links: BTreeMap<_, _> = spec.channels.iter().map(|c| (c.id, c)).collect();
    let mut available = BTreeMap::new();
    while let Some((i, op)) = scheduler.next(&state)? {
        let island = &spec.islands[i];
        let id = island.id;
        let machine = state.machines.get_mut(&id).unwrap();
        if let Some(key) = op.channel() {
            let ring = state.channels.get_mut(&key).unwrap();
            let slot = ring.transfer(links[&key], id, machine, op, false)?;
            let edge = available.entry((key, slot)).or_default();
            profile.transfer(island, links[&key], op, edge)?;
        } else {
            let row = profile.islands.get_mut(&id).unwrap();
            let count = run_segment(id, machine, op, row)?;
            segments[i].push(count);
            profile.advance(island, count, 0)?;
        }
        schedule.push(id);
    }
    profile.finish(spec);
    Ok(SpatialCluster {
        spec,
        state,
        segments,
        schedule,
        profile,
    })
}

/// Invert each island's local trace under a fresh policy. Undo sends at the tail
/// and receives at the head. A commit prevents any inverse work from starting.
pub fn exec_backward(
    run: &SpatialCluster<'_>,
    policy: SchedulePolicy,
) -> Result<ClusterState, ClusterError> {
    for (&id, ring) in &run.state.channels {
        if !ring.committed.is_empty() {
            return Err(ClusterError::IrreversibleCommit(id));
        }
    }
    let mut state = run.state.clone();
    let mut scheduler = Scheduler::new(run.spec, policy, true);
    let mut segments: Vec<_> = run.segments.iter().map(|s| s.iter().rev()).collect();
    let links: BTreeMap<_, _> = run.spec.channels.iter().map(|c| (c.id, c)).collect();
    for machine in state.machines.values_mut() {
        machine.dir = Dir::Backward;
    }
    while let Some((i, op)) = scheduler.next(&state)? {
        let id = run.spec.islands[i].id;
        let machine = state.machines.get_mut(&id).unwrap();
        if let Some(key) = op.channel() {
            let ring = state.channels.get_mut(&key).unwrap();
            ring.transfer(links[&key], id, machine, op, true)?;
        } else {
            let steps = *segments[i].next().expect("one count per segment");
            for _ in 0..steps {
                recant_meter::charge(recant_meter::Unit::Emu, 1);
                bstep(machine)
                    .map_err(|trap| ClusterError::Pisa(id, crate::trace::step_pc(machine), trap))?;
            }
        }
    }
    for machine in state.machines.values_mut() {
        machine.dir = Dir::Forward;
    }
    Ok(state)
}
