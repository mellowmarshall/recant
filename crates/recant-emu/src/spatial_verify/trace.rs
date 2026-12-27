use super::{Locations, SchedulePolicy, VerifyError, clock::Clock, fault::Trial};
use crate::encoding::decode;
use crate::isa::Instr;
use crate::spatial_cluster::{
    ChannelId, ClusterError, ClusterState, IslandAction, IslandId, SchedulePolicy as NativePolicy,
    SpatialClusterSpec,
};
use crate::spatial_debug::Session;
use std::collections::BTreeMap;

#[doc = "Maximum issued ticks per run, including HALT attempts and empty segments."]
pub const MAX_TRACE_CYCLES: usize = 16_384;

#[doc = "One island immediately after an issued tick."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IslandSample {
    #[doc = "Next instruction address."]
    pub pc: u32,
    #[doc = "Entire architectural register file."]
    pub registers: Vec<u32>,
}

#[doc = "One physical link immediately after an issued tick."]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FifoSample {
    #[doc = "Live words, including zero payloads."]
    pub occupancy: usize,
    #[doc = "Largest occupancy so far."]
    pub peak: usize,
    #[doc = "Cumulative blocked endpoint observations at the start of ticks."]
    pub stalls: usize,
}

#[doc = "One instruction attempt or bridge action. Unselected islands are idle."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cycle {
    #[doc = "One-based issue number."]
    pub cycle: usize,
    #[doc = "Selected clock domain."]
    pub island: IslandId,
    #[doc = "Selected action, including the enclosing segment for PISA-T."]
    pub action: IslandAction,
    #[doc = "Decoded instruction at the issuing PC. Absent for bridges and empty segments."]
    pub instruction: Option<Instr>,
    #[doc = "Operand for the transfer, including an appended receipt for Commit."]
    pub word: Option<u32>,
    #[doc = "Post-tick state by island."]
    pub islands: BTreeMap<IslandId, IslandSample>,
    #[doc = "Post-tick counters by channel."]
    pub channels: BTreeMap<ChannelId, FifoSample>,
}

#[doc = "Counters and irreversible evidence for one traversal."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Metrics {
    #[doc = "Issued forward ticks."]
    pub forward: usize,
    #[doc = "Ticks actually undone before the start or fence."]
    pub backward: usize,
    #[doc = "Maximum local completion time in logical picoseconds."]
    pub makespan_ps: u128,
    #[doc = "Final occupancy, high-water marks and blocked endpoint counts."]
    pub channels: BTreeMap<ChannelId, FifoSample>,
    #[doc = "Committed payloads in consumption order on each committed channel."]
    pub receipts: BTreeMap<ChannelId, Vec<u32>>,
    #[doc = "Island and channel of the actual refusal, if any."]
    pub horizon: Option<(IslandId, ChannelId)>,
}

impl Metrics {
    #[doc = "Total blocked endpoints sampled over all issued ticks."]
    pub fn stalls(&self) -> usize {
        self.channels.values().map(|row| row.stalls).sum()
    }
}

#[doc = "Forward observations and complete endpoint images from a real debugger session."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Trace {
    #[doc = "Policy used to select ready actions."]
    pub policy: SchedulePolicy,
    #[doc = "Before any action or injection."]
    pub initial: ClusterState,
    #[doc = "Ordered issue history."]
    pub cycles: Vec<Cycle>,
    #[doc = "After all forward actions."]
    pub terminal: ClusterState,
    #[doc = "After the maximal legal reverse traversal."]
    pub reversed: ClusterState,
    #[doc = "Travel counts and link statistics."]
    pub metrics: Metrics,
    #[doc = "Differences from the expected entry or most recent commit checkpoint."]
    pub residual: Locations,
}

#[doc = "Execute both directions and reject a clean run with any backward residual."]
pub fn record(spec: &SpatialClusterSpec, policy: SchedulePolicy) -> Result<Trace, VerifyError> {
    let trace = execute(spec, policy, None)?;
    if !trace.residual.is_empty() {
        return Err(VerifyError::Restoration(trace.residual));
    }
    Ok(trace)
}

fn sample(
    session: &Session<'_>,
    island: IslandId,
    action: IslandAction,
    instruction: Option<Instr>,
    channels: &mut BTreeMap<ChannelId, FifoSample>,
) -> Cycle {
    let state = session.state();
    let islands = state
        .machines
        .iter()
        .map(|(&id, m)| {
            (
                id,
                IslandSample {
                    pc: m.pc,
                    registers: m.regs.clone(),
                },
            )
        })
        .collect();
    let word = action.channel().and_then(|id| {
        let ring = &state.channels[&id];
        let row = channels.get_mut(&id).unwrap();
        row.occupancy = ring.len;
        row.peak = row.peak.max(ring.len);
        match action {
            IslandAction::Send { .. } => {
                (ring.len > 0).then(|| ring.slots[(ring.head + ring.len - 1) % ring.slots.len()])
            }
            IslandAction::Recv { reg, .. } => Some(state.machines[&island].regs[reg]),
            IslandAction::Commit { .. } => ring.committed.last().copied(),
            _ => None,
        }
    });
    Cycle {
        cycle: session.tick(),
        island,
        action,
        instruction,
        word,
        islands,
        channels: channels.clone(),
    }
}

pub(super) fn execute(
    spec: &SpatialClusterSpec,
    policy: SchedulePolicy,
    mut trial: Option<&mut Trial<'_>>,
) -> Result<Trace, VerifyError> {
    let mut session = Session::new(spec, NativePolicy::RoundRobin)?;
    let initial = session.state().clone();
    let mut channels = spec
        .channels
        .iter()
        .map(|c| (c.id, FifoSample::default()))
        .collect();
    let mut clock = Clock::new(policy, spec.islands.len());
    let mut cycles = Vec::new();
    let mut fence = None;
    while let Some(issue) = clock
        .select(spec, &session, &mut channels)
        .inspect_err(|_| {
            if let Some(test) = trial.as_deref_mut() {
                test.blocked(spec, &session);
            }
        })?
    {
        if session.tick() >= MAX_TRACE_CYCLES {
            if trial.is_some() {
                return Err(ClusterError::StepLimit(spec.islands[issue.index].id).into());
            }
            return Err(VerifyError::CycleLimit);
        }
        let island = &spec.islands[issue.index];
        let id = island.id;
        let action = issue.action;
        if let Some(test) = trial.as_deref_mut() {
            test.before(&mut session);
        }
        let pc = session.state().machines[&id].pc;
        let instruction = if action.channel().is_none() && action.segment_limit() > 0 {
            island.program.get(pc as usize).copied().map(decode)
        } else {
            None
        };
        let complete = session.issue(issue.index)?;
        let worked = action.channel().is_some() || !matches!(instruction, None | Some(Instr::Halt));
        clock.advance(&issue, island.clock_period_ps, complete, worked);
        if let Some(test) = trial.as_deref_mut() {
            test.after(&mut session)?;
        }
        if let IslandAction::Commit { channel } = action {
            fence = Some((session.tick(), id, channel, session.state().clone()));
        }
        let tick = sample(&session, id, action, instruction, &mut channels);
        if let Some(test) = trial.as_deref_mut() {
            test.observe(&tick);
        }
        cycles.push(tick);
    }

    let terminal = session.state().clone();
    if let Some(test) = trial {
        test.finish_forward(&terminal);
    }
    let receipts = terminal
        .channels
        .iter()
        .filter(|(_, ring)| !ring.committed.is_empty())
        .map(|(&key, ring)| (key, ring.committed.clone()))
        .collect();
    let horizon = loop {
        match session.rewind_one() {
            Ok(true) => continue,
            Ok(false) if fence.is_none() && session.tick() == 0 => break None,
            Err(ClusterError::IrreversibleCommit(key)) => {
                let Some((tick, island, channel, _)) = &fence else {
                    return Err(VerifyError::FenceViolation);
                };
                if session.tick() != *tick || key != *channel {
                    return Err(VerifyError::FenceViolation);
                }
                break Some((*island, key));
            }
            Ok(false) => return Err(VerifyError::FenceViolation),
            Err(error) => return Err(error.into()),
        }
    };
    let expected = fence.as_ref().map_or(&initial, |(_, _, _, state)| state);
    let residual = Locations::between(expected, session.state(), true);
    let metrics = Metrics {
        forward: cycles.len(),
        backward: cycles.len() - session.tick(),
        makespan_ps: clock.makespan(),
        channels,
        receipts,
        horizon,
    };
    Ok(Trace {
        policy,
        initial,
        cycles,
        terminal,
        reversed: session.state().clone(),
        metrics,
        residual,
    })
}
