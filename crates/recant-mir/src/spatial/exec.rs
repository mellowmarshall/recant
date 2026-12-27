#![doc = "Checked execution of finite traces over bounded queues of MIR words."]

use super::{
    ChannelId, ChannelOp, ChannelSpec, RegionId, SpatialError, SpatialProgram, SpatialTopology, wf,
};
use std::collections::{BTreeMap, VecDeque};

/// A deterministic choice among steps whose data and credit are available.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SchedulePolicy {
    /// Cycle through ready regions in trace declaration order.
    RoundRobin,
    /// Prefer pushes, then register steps, then pops.
    ProducerFirst,
    /// Prefer pops, then register steps, then pushes.
    ConsumerFirst,
    /// Earliest ready clock edge, with declaration order breaking ties.
    ClockDriven,
}

impl SchedulePolicy {
    /// Policies compared by the stall-invariance check.
    pub const ALL: [Self; 4] = [
        Self::RoundRobin,
        Self::ProducerFirst,
        Self::ConsumerFirst,
        Self::ClockDriven,
    ];
}

/// Complete reversible state at a trace boundary.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SpatialState {
    /// One register file per region.
    pub registers: BTreeMap<RegionId, Vec<u32>>,
    /// Resident words in head-to-tail order, including any input tokens.
    pub channels: BTreeMap<ChannelId, VecDeque<u32>>,
}

impl SpatialState {
    /// Allocate zero registers and empty FIFOs for a validated topology.
    pub fn zeroed(topology: &SpatialTopology) -> Result<Self, SpatialError> {
        wf::check_topology(topology)?;
        let mut state = Self::default();
        for r in &topology.regions {
            let mut words = Vec::new();
            words
                .try_reserve_exact(r.local_words)
                .map_err(|_| SpatialError::RegisterCount(r.id))?;
            words.resize(r.local_words, 0);
            state.registers.insert(r.id, words);
        }
        for ch in &topology.channels {
            state.channels.insert(ch.id, VecDeque::new());
        }
        Ok(state)
    }

    fn validate(&self, index: &wf::Index<'_>) -> Result<(), SpatialError> {
        if self.registers.keys().ne(index.regions.keys())
            || self.channels.keys().ne(index.channels.keys())
        {
            return Err(SpatialError::StateShape);
        }
        for (&id, regs) in &self.registers {
            if regs.len() != index.regions[&id].local_words {
                return Err(SpatialError::RegisterCount(id));
            }
        }
        for (&key, fifo) in &self.channels {
            let ch = index.channels[&key];
            if fifo.len() > ch.capacity {
                return Err(SpatialError::CapacityExceeded(key));
            }
            for &word in fifo {
                check_word(ch, word)?;
            }
        }
        Ok(())
    }
}

fn check_word(ch: &ChannelSpec, word: u32) -> Result<(), SpatialError> {
    if u32::BITS - word.leading_zeros() > u32::from(ch.word_bits) {
        return Err(SpatialError::WordTooWide(ch.id, word));
    }
    Ok(())
}

/// A successful traversal. Only the interleaving may vary by policy.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Execution {
    /// State after every trace completed.
    pub state: SpatialState,
    /// Words removed from each FIFO, in pop order.
    pub transfers: BTreeMap<ChannelId, Vec<u32>>,
    /// Subsequence of transfers committed to the external horizon.
    pub committed: BTreeMap<ChannelId, Vec<u32>>,
    /// Owner of each executed instruction in issue order.
    pub schedule: Vec<RegionId>,
}

impl Execution {
    fn step(
        &mut self,
        index: &wf::Index<'_>,
        region: RegionId,
        op: ChannelOp,
    ) -> Result<(), SpatialError> {
        use ChannelOp::*;
        let regs = self
            .state
            .registers
            .get_mut(&region)
            .ok_or(SpatialError::StateShape)?;
        match op {
            Send { channel, reg } | Unrecv { channel, reg } => {
                let ch = index.channels[&channel];
                let fifo = self
                    .state
                    .channels
                    .get_mut(&channel)
                    .ok_or(SpatialError::StateShape)?;
                if fifo.len() >= ch.capacity {
                    return Err(SpatialError::CapacityExceeded(channel));
                }
                check_word(ch, regs[reg])?;
                let word = std::mem::take(&mut regs[reg]);
                if matches!(op, Send { .. }) {
                    fifo.push_back(word);
                } else {
                    fifo.push_front(word);
                }
            }
            Recv { channel, .. } | Unsend { channel, .. } | Commit { channel } => {
                let target = if let Recv { reg, .. } | Unsend { reg, .. } = op {
                    if regs[reg] != 0 {
                        return Err(SpatialError::NonZeroTarget(region, reg));
                    }
                    Some(&mut regs[reg])
                } else {
                    None
                };
                let fifo = self
                    .state
                    .channels
                    .get_mut(&channel)
                    .ok_or(SpatialError::StateShape)?;
                let word = if matches!(op, Unsend { .. }) {
                    fifo.pop_back()
                } else {
                    fifo.pop_front()
                }
                .ok_or(SpatialError::EmptyChannel(channel))?;
                if let Some(slot) = target {
                    *slot = word;
                } else {
                    self.committed.entry(channel).or_default().push(word);
                }
                self.transfers.entry(channel).or_default().push(word);
            }
            AddImm { reg, imm } => regs[reg] = regs[reg].wrapping_add(imm),
            RotlImm { reg, bits } => regs[reg] = regs[reg].rotate_left(bits),
            XorReg { dst, src } => regs[dst] ^= regs[src],
            SwapReg { a, b } => regs.swap(a, b),
        }
        self.schedule.push(region);
        Ok(())
    }
}

/// Run without mutating the caller's state, including on any failed guard.
/// Resident input tokens replace the corresponding initial FIFO credits.
pub fn exec_forward(
    p: &SpatialProgram,
    initial: &SpatialState,
    policy: SchedulePolicy,
) -> Result<Execution, SpatialError> {
    let index = wf::index(&p.topology)?;
    initial.validate(&index)?;
    if initial.channels.values().any(|q| !q.is_empty()) {
        wf::check(p)?;
    }
    let order = wf::plan(p, &index, |ch| initial.channels[&ch].len())?.order(policy)?;
    let mut run = Execution {
        state: initial.clone(),
        transfers: BTreeMap::new(),
        committed: BTreeMap::new(),
        schedule: Vec::with_capacity(order.len()),
    };
    for (region, op) in order {
        run.step(&index, region, op)?;
    }
    Ok(run)
}

/// Execute the exact inverse using any legal policy. Committed traces fail closed.
pub fn exec_backward(
    p: &SpatialProgram,
    end: &SpatialState,
    policy: SchedulePolicy,
) -> Result<Execution, SpatialError> {
    exec_forward(&p.invert()?, end, policy)
}

/// Compare all four schedules, returning the round-robin witness. Each step
/// depends only on prior steps of its region and a fixed FIFO token or credit.
/// Independent ready steps therefore commute, including a simultaneous push
/// and pop on a partly occupied queue. Logs retain order within each stream.
pub fn verify_schedule_invariance(
    p: &SpatialProgram,
    initial: &SpatialState,
) -> Result<Execution, SpatialError> {
    let reference = exec_forward(p, initial, SchedulePolicy::RoundRobin)?;
    for policy in SchedulePolicy::ALL.into_iter().skip(1) {
        let run = exec_forward(p, initial, policy)?;
        if run.state != reference.state
            || run.transfers != reference.transfers
            || run.committed != reference.committed
        {
            return Err(SpatialError::ScheduleMismatch(policy));
        }
    }
    Ok(reference)
}
