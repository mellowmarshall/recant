use super::{
    ChannelId, ClusterChannelSpec, IslandAction, IslandId, IslandSpec, SpatialClusterSpec,
};
use crate::code::static_trap;
use crate::encoding::decode;
use crate::machine::Trap;
use std::collections::{BTreeMap, BTreeSet};

/// Structural failures, instruction traps, and bridge contract violations.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClusterError {
    /// No clock domains.
    EmptyCluster,
    /// Reused island ID.
    DuplicateIsland(IslandId),
    /// Reused island name.
    DuplicateIslandName(String),
    /// Reused channel ID.
    DuplicateChannel(ChannelId),
    /// Reused channel name.
    DuplicateChannelName(String),
    /// Undeclared endpoint.
    UnknownIsland(IslandId),
    /// Undeclared action operand.
    UnknownChannel(ChannelId),
    /// Missing clock interval.
    ZeroClock(IslandId),
    /// Invalid initial register file, direction, or external I/O.
    InvalidImage(IslandId),
    /// A ring must have storage.
    ZeroCapacity(ChannelId),
    /// A ring or receipt log exceeds its storage bound.
    CapacityExceeded(ChannelId),
    /// The width is outside the machine word.
    InvalidWidth(ChannelId),
    /// Both endpoints are on the same island.
    SelfLoop(ChannelId),
    /// The island does not own this end of the ring.
    WrongEndpoint(IslandId, ChannelId),
    /// The island may not commit.
    HorizonRequired(IslandId),
    /// The channel has crossed a horizon.
    IrreversibleCommit(ChannelId),
    /// A bridge referenced r0 or a missing register.
    InvalidRegister(IslandId, usize),
    /// A parked register cannot participate in a move.
    ParkedRegister(IslandId, usize),
    /// Receiving would overwrite a live value.
    NonZeroTarget(IslandId, usize),
    /// A free slot was not cleared.
    DirtySlot(ChannelId),
    /// A transmission would lose high bits.
    WordTooWide(ChannelId, u32),
    /// No pending action has its required data or credit.
    Deadlock,
    /// A PISA-T instruction failed at this PC.
    Pisa(IslandId, u32, Trap),
    /// The bounded run did not reach HALT.
    StepLimit(IslandId),
    /// A logical clock exceeded the report's range.
    ClockOverflow(IslandId),
}

impl std::fmt::Display for ClusterError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "spatial cluster {self:?}")
    }
}

impl std::error::Error for ClusterError {}

fn image(island: &IslandSpec) -> Result<(), ClusterError> {
    use ClusterError::*;
    let id = island.id;
    if island.clock_period_ps == 0 {
        return Err(ZeroClock(id));
    }
    if island.initial_regs.first() != Some(&0)
        || island.initial_park.first() != Some(&0)
        || island.initial_regs.len() > 32
        || island.initial_park.len() != island.initial_regs.len()
    {
        return Err(InvalidImage(id));
    }
    for (pc, &word) in island.program.iter().enumerate() {
        let instr = decode(word);
        let trap = if instr.is_horizon() {
            Some(Trap::THorizon)
        } else if instr
            .operands()
            .iter()
            .any(|r| r.index() >= island.initial_regs.len())
        {
            Some(Trap::TReg)
        } else {
            static_trap(instr)
        };
        if let Some(trap) = trap {
            return Err(Pisa(id, pc as u32, trap));
        }
    }
    Ok(())
}

fn action(
    island: &IslandSpec,
    op: IslandAction,
    ch: &ClusterChannelSpec,
) -> Result<(), ClusterError> {
    use ClusterError::*;
    use IslandAction::*;
    let owner = if matches!(op, Send { .. }) {
        ch.src
    } else {
        ch.dst
    };
    if island.id != owner {
        return Err(WrongEndpoint(island.id, ch.id));
    }
    match op {
        Send { reg, .. } | Recv { reg, .. } if reg == 0 || reg >= island.initial_regs.len() => {
            Err(InvalidRegister(island.id, reg))
        }
        Commit { .. } if !island.allows_horizon => Err(HorizonRequired(island.id)),
        _ => Ok(()),
    }
}

/// Verify all declarations and ownership before allocating rings or executing any step.
/// Native I/O and BURN cannot bypass the explicit channel horizon.
pub fn validate_cluster(spec: &SpatialClusterSpec) -> Result<(), ClusterError> {
    validate_and_count_commits(spec).map(drop)
}

pub(super) fn validate_and_count_commits(
    spec: &SpatialClusterSpec,
) -> Result<BTreeMap<ChannelId, usize>, ClusterError> {
    use ClusterError::*;
    if spec.islands.is_empty() {
        return Err(EmptyCluster);
    }
    let mut islands = BTreeSet::new();
    let mut names = BTreeSet::new();
    for island in &spec.islands {
        if !islands.insert(island.id) {
            return Err(DuplicateIsland(island.id));
        }
        if !names.insert(&island.name) {
            return Err(DuplicateIslandName(island.name.clone()));
        }
        image(island)?;
    }
    names.clear();
    let mut channels = BTreeMap::new();
    for ch in &spec.channels {
        if channels.insert(ch.id, ch).is_some() {
            return Err(DuplicateChannel(ch.id));
        }
        if !names.insert(&ch.name) {
            return Err(DuplicateChannelName(ch.name.clone()));
        }
        if ch.capacity == 0 {
            return Err(ZeroCapacity(ch.id));
        }
        if !(1..=32).contains(&ch.word_bits) {
            return Err(InvalidWidth(ch.id));
        }
        for endpoint in [ch.src, ch.dst] {
            if !islands.contains(&endpoint) {
                return Err(UnknownIsland(endpoint));
            }
        }
        if ch.src == ch.dst {
            return Err(SelfLoop(ch.id));
        }
    }
    let mut limits = BTreeMap::new();
    for island in &spec.islands {
        for &op in &island.actions {
            if let Some(id) = op.channel() {
                action(island, op, channels.get(&id).ok_or(UnknownChannel(id))?)?;
                if matches!(op, IslandAction::Commit { .. }) {
                    *limits.entry(id).or_default() += 1;
                }
            }
        }
    }
    Ok(limits)
}
