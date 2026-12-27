#![doc = "Law L13 checks for closed, bounded traces. Each FIFO has one direction per traversal."]

use super::schedule::Plan;
use super::{
    ChannelId, ChannelOp, ChannelSpec, RegionId, RegionSpec, SchedulePolicy, SpatialProgram,
    SpatialTopology,
};
use crate::ir::Dir;
use std::collections::{BTreeMap, BTreeSet};

/// Structural and execution diagnostics. Counts and indices are in words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SpatialError {
    /// Region ID declared twice.
    DuplicateRegion(RegionId),
    /// Region name declared twice.
    DuplicateRegionName(String),
    /// Channel ID declared twice.
    DuplicateChannel(ChannelId),
    /// Channel name declared twice.
    DuplicateChannelName(String),
    /// An endpoint or trace is undeclared.
    UnknownRegion(RegionId),
    /// An instruction refers to an undeclared FIFO.
    UnknownChannel(ChannelId),
    /// The region has two instruction streams.
    DuplicateTrace(RegionId),
    /// The region lacks an instruction stream.
    MissingTrace(RegionId),
    /// A region needs a positive period.
    ZeroClock(RegionId),
    /// A channel needs at least one slot.
    ZeroCapacity(ChannelId),
    /// The physical width is outside 1..=64.
    InvalidWidth(ChannelId, u16),
    /// The two endpoints coincide.
    SelfLoop(ChannelId),
    /// A sender attempted to use another region's output.
    WrongProducer(RegionId, ChannelId),
    /// A receiver attempted to use another region's input.
    WrongConsumer(RegionId, ChannelId),
    /// No such register in the executing region.
    RegisterOutOfBounds(RegionId, usize),
    /// XOR would erase its own operand.
    AliasedXor(RegionId, usize),
    /// Explicit permission to cross the horizon is missing.
    HorizonRequired(RegionId, ChannelId),
    /// An inverse would need to undo an external commitment.
    IrreversibleCommit(ChannelId),
    /// Competing pushes or pops at opposite ends violate SPSC determinism.
    MixedDirection(ChannelId),
    /// The numbers of pushes and pops differ.
    TokenImbalance(ChannelId, usize, usize),
    /// No topological ordering exists for the data and credit dependencies.
    Deadlock,
    /// The supplied state omits or adds regions or channels.
    StateShape,
    /// The register file length does not match its declaration.
    RegisterCount(RegionId),
    /// The FIFO exceeds its declared bound or a push has no credit.
    CapacityExceeded(ChannelId),
    /// A pop has no matching token.
    EmptyChannel(ChannelId),
    /// The destination of a pop holds a live word.
    NonZeroTarget(RegionId, usize),
    /// The word would lose bits during transmission.
    WordTooWide(ChannelId, u32),
    /// A policy changed the state or a per-channel log.
    ScheduleMismatch(SchedulePolicy),
}

impl std::fmt::Display for SpatialError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "L13 {self:?}")
    }
}

impl std::error::Error for SpatialError {}

pub(super) struct Index<'a> {
    pub regions: BTreeMap<RegionId, &'a RegionSpec>,
    pub channels: BTreeMap<ChannelId, &'a ChannelSpec>,
}

pub(super) fn index(topology: &SpatialTopology) -> Result<Index<'_>, SpatialError> {
    use SpatialError::*;
    let mut regions = BTreeMap::new();
    let mut channels = BTreeMap::new();
    let mut names = BTreeSet::new();
    for r in &topology.regions {
        if regions.insert(r.id, r).is_some() {
            return Err(DuplicateRegion(r.id));
        }
        if !names.insert(&r.name) {
            return Err(DuplicateRegionName(r.name.clone()));
        }
        if r.clock_period_ps == 0 {
            return Err(ZeroClock(r.id));
        }
    }
    names.clear();
    for ch in &topology.channels {
        if channels.insert(ch.id, ch).is_some() {
            return Err(DuplicateChannel(ch.id));
        }
        if !names.insert(&ch.name) {
            return Err(DuplicateChannelName(ch.name.clone()));
        }
        if ch.capacity == 0 {
            return Err(ZeroCapacity(ch.id));
        }
        if !(1..=64).contains(&ch.word_bits) {
            return Err(InvalidWidth(ch.id, ch.word_bits));
        }
        for id in [ch.src, ch.dst] {
            if !regions.contains_key(&id) {
                return Err(UnknownRegion(id));
            }
        }
        if ch.src == ch.dst {
            return Err(SelfLoop(ch.id));
        }
    }
    Ok(Index { regions, channels })
}

/// Validate declarations independently of code.
pub fn check_topology(topology: &SpatialTopology) -> Result<(), SpatialError> {
    index(topology).map(drop)
}

fn registers(r: &RegionSpec, op: ChannelOp) -> Result<(), SpatialError> {
    use ChannelOp::*;
    let check = |reg| {
        if reg >= r.local_words {
            Err(SpatialError::RegisterOutOfBounds(r.id, reg))
        } else {
            Ok(())
        }
    };
    match op {
        Send { reg, .. }
        | Recv { reg, .. }
        | Unsend { reg, .. }
        | Unrecv { reg, .. }
        | AddImm { reg, .. }
        | RotlImm { reg, .. } => check(reg),
        XorReg { dst, src } => {
            check(dst)?;
            check(src)?;
            if dst == src {
                return Err(SpatialError::AliasedXor(r.id, dst));
            }
            Ok(())
        }
        SwapReg { a, b } => {
            check(a)?;
            check(b)
        }
        Commit { .. } => Ok(()),
    }
}

#[derive(Default)]
struct Flow {
    direction: Option<Dir>,
    pushes: Vec<usize>,
    pops: Vec<usize>,
}

impl Flow {
    /// Number the tokens and the free slots separately. Each pop needs its
    /// token, and each push needs the credit returned by a previous pop.
    /// Initially occupied slots supply tokens and reduce the free credits.
    fn connect(
        self,
        plan: &mut Plan,
        ch: &ChannelSpec,
        occupied: usize,
    ) -> Result<(), SpatialError> {
        if self.pushes.len() != self.pops.len() {
            return Err(SpatialError::TokenImbalance(
                ch.id,
                self.pushes.len(),
                self.pops.len(),
            ));
        }
        let free = ch
            .capacity
            .checked_sub(occupied)
            .ok_or(SpatialError::CapacityExceeded(ch.id))?;
        for (&push, &pop) in self.pushes.iter().zip(self.pops.iter().skip(occupied)) {
            plan.before(push, pop);
        }
        for (&pop, &push) in self.pops.iter().zip(self.pushes.iter().skip(free)) {
            plan.before(pop, push);
        }
        Ok(())
    }
}

pub(super) fn plan(
    p: &SpatialProgram,
    index: &Index<'_>,
    occupied: impl Fn(ChannelId) -> usize,
) -> Result<Plan, SpatialError> {
    use SpatialError::*;
    let mut seen = BTreeSet::new();
    let mut flows = BTreeMap::<ChannelId, Flow>::new();
    let mut plan = Plan::default();
    for (rank, body) in p.regions.iter().enumerate() {
        let id = body.region;
        let r = index.regions.get(&id).ok_or(UnknownRegion(id))?;
        if !seen.insert(id) {
            return Err(DuplicateTrace(id));
        }
        for (pc, &op) in body.ops.iter().enumerate() {
            registers(r, op)?;
            let step = plan.add(rank, r, op);
            if pc != 0 {
                plan.before(step - 1, step);
            }
            let Some(key) = op.channel() else { continue };
            let ch = index.channels.get(&key).ok_or(UnknownChannel(key))?;
            if matches!(op, ChannelOp::Send { .. } | ChannelOp::Unsend { .. }) {
                if ch.src != id {
                    return Err(WrongProducer(id, key));
                }
            } else if ch.dst != id {
                return Err(WrongConsumer(id, key));
            }
            if matches!(op, ChannelOp::Commit { .. }) && !body.allows_horizon {
                return Err(HorizonRequired(id, key));
            }
            let flow = flows.entry(key).or_default();
            if *flow.direction.get_or_insert(op.direction()) != op.direction() {
                return Err(MixedDirection(key));
            }
            if op.pushes() {
                flow.pushes.push(step);
            } else {
                flow.pops.push(step);
            }
        }
    }
    for &id in index.regions.keys() {
        if !seen.contains(&id) {
            return Err(MissingTrace(id));
        }
    }
    for (key, flow) in flows {
        flow.connect(&mut plan, index.channels[&key], occupied(key))?;
    }
    Ok(plan)
}

pub(super) fn checked_order(
    p: &SpatialProgram,
    index: &Index<'_>,
) -> Result<Vec<(RegionId, ChannelOp)>, SpatialError> {
    plan(p, index, |_| 0)?.order(SchedulePolicy::RoundRobin)
}

/// Check the finite trace from empty FIFOs. A cycle in the region topology
/// is legal if the ordered instructions can make progress with bounded credit.
pub fn check(p: &SpatialProgram) -> Result<(), SpatialError> {
    checked_order(p, &index(&p.topology)?).map(drop)
}
