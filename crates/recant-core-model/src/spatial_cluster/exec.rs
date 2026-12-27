use std::collections::{BTreeMap, VecDeque};

use super::schedule::Plan;
use super::{BridgeSpec, IslandOp, IslandRun, SpatialCoreTopology, SpatialError};

/// Ready-set tie breaks for a bounded Kahn traversal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SchedulePolicy {
    /// Rotate in declaration order.
    RoundRobin,
    /// Rotate in reverse declaration order.
    ReverseRoundRobin,
    /// Prefer pops over computation over pushes.
    ConsumerFirst,
    /// Prefer the highest numbered ready bridge.
    HighestChannelFirst,
}

impl SchedulePolicy {
    /// Stable verification order.
    pub const ALL: [Self; 4] = [
        Self::RoundRobin,
        Self::ReverseRoundRobin,
        Self::ConsumerFirst,
        Self::HighestChannelFirst,
    ];
}

/// Ordered traffic. Reverse launches come from the original receiver.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct BridgeTrace {
    /// Every word launched, including zero words.
    pub launches: Vec<u32>,
    /// Every word delivered to a register.
    pub received: Vec<u32>,
    /// Every word consumed externally.
    pub committed: Vec<u32>,
    fifo: VecDeque<u32>,
}

impl BridgeTrace {
    /// Words still in flight.
    pub fn remaining(&self) -> usize {
        self.fifo.len()
    }

    fn apply(
        &mut self,
        b: &BridgeSpec,
        island: &mut IslandRun,
        op: &IslandOp,
        back: bool,
    ) -> Result<(), SpatialError> {
        use IslandOp::*;
        let reg = match *op {
            Send { reg, .. } | Recv { reg, .. } => reg,
            Commit { .. } if back => return Err(SpatialError::IrreversibleCommit(b.id)),
            Commit { .. } => {
                self.committed
                    .push(self.fifo.pop_front().ok_or(SpatialError::Deadlock)?);
                return Ok(());
            }
            RunPipeline { .. } => unreachable!(),
        };
        let owner = if matches!(op, Send { .. }) {
            b.src
        } else {
            b.dst
        };
        if island.machine().park[reg] != recant_emu::machine::LIVE {
            return Err(SpatialError::ParkedRegister(owner, reg));
        }
        let word = island.machine().regs[reg];
        if op.pushes(back) {
            if self.fifo.len() >= b.capacity {
                return Err(SpatialError::Deadlock);
            }
            if b.word_bits < 32 && word >> b.word_bits != 0 {
                return Err(SpatialError::WordTooWide(b.id, word));
            }
            island.write(reg, 0)?;
            if back {
                self.fifo.push_front(word);
            } else {
                self.fifo.push_back(word);
            }
            self.launches.push(word);
        } else {
            if word != 0 {
                return Err(SpatialError::NonZeroTarget(owner, reg));
            }
            let value = if back {
                self.fifo.pop_back()
            } else {
                self.fifo.pop_front()
            }
            .ok_or(SpatialError::Deadlock)?;
            island.write(reg, value)?;
            self.received.push(value);
        }
        Ok(())
    }
}

/// A checked traversal from empty to empty. The topology and the exact
/// drained cores are retained for reversal without a register undo log.
#[derive(Debug)]
pub struct Execution<'a> {
    pub(super) topology: &'a SpatialCoreTopology,
    pub(super) islands: Vec<IslandRun>,
    pub(super) bridges: BTreeMap<u32, BridgeTrace>,
    order: Vec<(u32, usize)>,
    limit: u64,
    pub(super) back: bool,
}

impl Execution<'_> {
    /// Results in island declaration order.
    pub fn islands(&self) -> &[IslandRun] {
        &self.islands
    }

    /// Per-channel logs, keyed by bridge identifier.
    pub fn bridges(&self) -> &BTreeMap<u32, BridgeTrace> {
        &self.bridges
    }

    /// Island identifier and program action index in actual Kahn order.
    pub fn order(&self) -> &[(u32, usize)] {
        &self.order
    }

    /// Elapsed cycles including clocked waits and final barrel alignment.
    pub fn cycles(&self) -> u64 {
        self.islands[0].events().cycles
    }

    pub(crate) fn agrees(&self, other: &Self) -> bool {
        self.back == other.back
            && self.islands.len() == other.islands.len()
            && self.bridges == other.bridges
            && self.islands.iter().zip(&other.islands).all(|(a, b)| {
                a.machine() == b.machine()
                    && a.core.same_pipeline(&b.core)
                    && a.events() == b.events()
                    && a.samples() == b.samples()
                    && a.transfers == b.transfers
                    && a.waits() == b.waits()
            })
    }
}

fn run(
    topology: &SpatialCoreTopology,
    mut islands: Vec<IslandRun>,
    policy: SchedulePolicy,
    limit: u64,
    back: bool,
) -> Result<Execution<'_>, SpatialError> {
    let specs: BTreeMap<_, _> = topology.bridges.iter().map(|b| (b.id, b)).collect();
    let mut bridges: BTreeMap<_, _> = specs.keys().map(|&k| (k, BridgeTrace::default())).collect();
    let mut order = Vec::new();
    Plan::run(topology, policy, back, |i, index, ready| {
        let spec = &topology.islands[i];
        let op = &spec.program[index];
        order.push((spec.id, index));
        let island = &mut islands[i];
        if let Some(ch) = op.channel() {
            let end = island.transfer(ready, ch, op.pushes(back))?;
            bridges
                .get_mut(&ch)
                .unwrap()
                .apply(specs[&ch], island, op, back)?;
            Ok(end)
        } else {
            island.segment(spec.id, index, limit)?;
            Ok(island.events().cycles)
        }
    })?;
    for (&id, trace) in &bridges {
        if trace.remaining() != 0 {
            return Err(SpatialError::ResidualWords(id));
        }
    }
    let slots = islands[0].core.timing.threads as u64;
    let end = islands
        .iter()
        .map(|x| x.events().cycles)
        .max()
        .unwrap()
        .next_multiple_of(slots);
    for (island, spec) in islands.iter_mut().zip(&topology.islands) {
        island.idle(end - island.events().cycles)?;
        island.finish(spec, back)?;
    }
    Ok(Execution {
        topology,
        islands,
        bridges,
        order,
        limit,
        back,
    })
}

/// Run forward. The per-segment instruction limit includes the HALT fence.
pub fn exec_forward(
    topology: &SpatialCoreTopology,
    policy: SchedulePolicy,
    limit: u64,
) -> Result<Execution<'_>, SpatialError> {
    topology.validate()?;
    let islands = topology
        .islands
        .iter()
        .map(IslandRun::new)
        .collect::<Result<_, _>>()?;
    run(topology, islands, policy, limit, false)
}

/// Undo a completed forward traversal on copies of its drained cores.
/// Refuse a horizon before changing any direction or consuming any word.
pub fn exec_backward<'a>(
    forward: &Execution<'a>,
    policy: SchedulePolicy,
) -> Result<Execution<'a>, SpatialError> {
    if forward.back {
        return Err(SpatialError::Model("expected a forward traversal".into()));
    }
    for spec in &forward.topology.islands {
        for op in &spec.program {
            if let IslandOp::Commit { channel } = *op {
                return Err(SpatialError::IrreversibleCommit(channel));
            }
        }
    }
    let islands = forward
        .islands
        .iter()
        .map(IslandRun::reverse)
        .collect::<Result<_, _>>()?;
    let back = run(forward.topology, islands, policy, forward.limit, true)?;
    for (a, b) in forward.islands.iter().zip(&back.islands) {
        if a.events().retired != b.events().retired {
            return Err(SpatialError::ScheduleMismatch(policy));
        }
    }
    for (&id, trace) in &forward.bridges {
        let inverse = &back.bridges[&id];
        if !trace.received.iter().rev().eq(&inverse.launches)
            || !trace.launches.iter().rev().eq(&inverse.received)
        {
            return Err(SpatialError::ScheduleMismatch(policy));
        }
    }
    Ok(back)
}

/// One representative per leg, after all policy combinations agree.
#[derive(Debug)]
pub struct Verification<'a> {
    /// Representative forward run.
    pub forward: Execution<'a>,
    /// Representative inverse.
    pub backward: Execution<'a>,
    /// Number of pairs actually executed and checked.
    pub pairs: usize,
}

/// Compare machines, channel logs, complete event ledgers and all stage
/// observations. Every inverse starts from its own forward execution.
pub fn verify_schedule_invariance(
    topology: &SpatialCoreTopology,
    limit: u64,
) -> Result<Verification<'_>, SpatialError> {
    let mut first: Option<Execution<'_>> = None;
    let mut inverse: Option<Execution<'_>> = None;
    let mut pairs = 0;
    for f in SchedulePolicy::ALL {
        let forward = exec_forward(topology, f, limit)?;
        if first.as_ref().is_some_and(|x| !x.agrees(&forward)) {
            return Err(SpatialError::ScheduleMismatch(f));
        }
        for b in SchedulePolicy::ALL {
            let back = exec_backward(&forward, b)?;
            if inverse.as_ref().is_some_and(|x| !x.agrees(&back)) {
                return Err(SpatialError::ScheduleMismatch(b));
            }
            inverse.get_or_insert(back);
            pairs += 1;
        }
        first.get_or_insert(forward);
    }
    Ok(Verification {
        forward: first.unwrap(),
        backward: inverse.unwrap(),
        pairs,
    })
}
