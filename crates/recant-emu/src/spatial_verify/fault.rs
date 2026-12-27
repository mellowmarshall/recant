use super::{Cycle, Locations, Trace, VerifyError, trace::execute};
use crate::spatial_cluster::{
    ChannelId, ClusterError, ClusterState, IslandAction, IslandId, SpatialClusterSpec,
};
use crate::spatial_debug::Session;
use std::collections::BTreeMap;

#[doc = "One deterministic perturbation. Register faults precede the tick. Link faults follow the selected send."]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    #[doc = "XOR one writable register before a one-based global cycle."]
    RegisterBitFlip {
        #[doc = "Register owner."]
        island: IslandId,
        #[doc = "Global issue tick."]
        cycle: usize,
        #[doc = "Nonzero register index."]
        reg: usize,
        #[doc = "Bits to invert."]
        bit_mask: u32,
    },
    #[doc = "Invert bits in the newly written physical FIFO slot."]
    ChannelWordFlip {
        #[doc = "Target link."]
        channel: ChannelId,
        #[doc = "Zero-based send ordinal on this link."]
        transfer_index: usize,
        #[doc = "Nonzero mask within the link width."]
        bit_mask: u32,
    },
    #[doc = "Remove the newest word, preserving all earlier live words."]
    ChannelDrop {
        #[doc = "Target link."]
        channel: ChannelId,
        #[doc = "Zero-based send ordinal."]
        transfer_index: usize,
    },
    #[doc = "Append the newest word again if capacity permits."]
    ChannelDuplicate {
        #[doc = "Target link."]
        channel: ChannelId,
        #[doc = "Zero-based send ordinal."]
        transfer_index: usize,
    },
    #[doc = "Immediately attempt an inverse step after the specified commit."]
    PostHorizonReverse {
        #[doc = "Committing consumer."]
        island: IslandId,
        #[doc = "Channel with an executed commit."]
        commit_channel: ChannelId,
    },
}

impl Fault {
    fn resolve(self, spec: &SpatialClusterSpec, clean: &Trace) -> Result<usize, VerifyError> {
        use Fault::*;
        let (channel, index) = match self {
            RegisterBitFlip {
                island,
                cycle,
                reg,
                bit_mask,
            } => {
                let m = clean
                    .initial
                    .machines
                    .get(&island)
                    .ok_or(ClusterError::UnknownIsland(island))?;
                if reg == 0 || reg >= m.regs.len() {
                    return Err(ClusterError::InvalidRegister(island, reg).into());
                }
                if bit_mask == 0 {
                    return Err(VerifyError::InvalidMask(bit_mask));
                }
                if !(1..=clean.cycles.len()).contains(&cycle) {
                    return Err(VerifyError::InvalidCycle(cycle));
                }
                return Ok(cycle);
            }
            PostHorizonReverse {
                island,
                commit_channel,
            } => {
                return clean
                    .cycles
                    .iter()
                    .find(|t| {
                        t.island == island
                            && t.action
                                == IslandAction::Commit {
                                    channel: commit_channel,
                                }
                    })
                    .map(|t| t.cycle)
                    .ok_or(VerifyError::InvalidHorizon(island, commit_channel));
            }
            ChannelWordFlip {
                channel,
                transfer_index,
                bit_mask,
            } => {
                let link = spec
                    .channels
                    .iter()
                    .find(|c| c.id == channel)
                    .ok_or(ClusterError::UnknownChannel(channel))?;
                if bit_mask == 0 || bit_mask.leading_zeros() < 32 - u32::from(link.word_bits) {
                    return Err(VerifyError::InvalidMask(bit_mask));
                }
                (channel, transfer_index)
            }
            ChannelDrop {
                channel,
                transfer_index,
            }
            | ChannelDuplicate {
                channel,
                transfer_index,
            } => (channel, transfer_index),
        };
        if !clean.initial.channels.contains_key(&channel) {
            return Err(ClusterError::UnknownChannel(channel).into());
        }
        clean
            .cycles
            .iter()
            .filter(|t| matches!(t.action, IslandAction::Send { channel: id, .. } if id == channel))
            .nth(index)
            .map(|t| t.cycle)
            .ok_or(VerifyError::InvalidTransfer(channel, index))
    }
}

#[doc = "Classification relative to a clean forward and reverse traversal."]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    #[doc = "The machine, ring or commit fence refused progress."]
    DetectedError,
    #[doc = "The terminal architecture differed."]
    TerminalMismatch,
    #[doc = "Only reverse traversal exposed the corruption."]
    BackwardResidual,
    #[doc = "No refusal, terminal difference or reverse residual."]
    Masked,
}

#[doc = "A validated injection with observed effects, including changes propagated to other islands."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FaultReport {
    #[doc = "Requested coordinate and payload."]
    pub fault: Fault,
    #[doc = "Resolved one-based injection tick."]
    pub cycle: usize,
    #[doc = "Evidence classification."]
    pub outcome: Outcome,
    #[doc = "Concrete trap or refusal, if any."]
    pub error: Option<ClusterError>,
    #[doc = "Injection location and all observed downstream differences."]
    pub affected: Locations,
    #[doc = "Forward differences when the run completed."]
    pub terminal: Option<Locations>,
    #[doc = "Reverse differences when the run completed."]
    pub residual: Option<Locations>,
}

impl FaultReport {
    #[doc = "True when the verifier detected the injected fault."]
    pub fn passed(&self) -> bool {
        self.outcome != Outcome::Masked
    }
}

pub(super) struct Trial<'a> {
    clean: &'a Trace,
    fault: Fault,
    cycle: usize,
    affected: Locations,
    refused: bool,
    terminal: Option<Locations>,
}

impl Trial<'_> {
    pub fn before(&mut self, session: &mut Session<'_>) {
        if let Fault::RegisterBitFlip {
            island,
            cycle,
            reg,
            bit_mask,
        } = self.fault
            && session.tick() + 1 == cycle
        {
            session.state_mut().machines.get_mut(&island).unwrap().regs[reg] ^= bit_mask;
            self.affected.islands.insert(island);
            self.affected.registers.insert((island, reg));
        }
    }

    pub fn after(&mut self, session: &mut Session<'_>) -> Result<(), VerifyError> {
        if session.tick() != self.cycle {
            return Ok(());
        }
        use Fault::*;
        let channel = match self.fault {
            RegisterBitFlip { .. } => return Ok(()),
            PostHorizonReverse {
                island,
                commit_channel,
            } => {
                let checkpoint = session.state().clone();
                if session.rewind_one() != Err(ClusterError::IrreversibleCommit(commit_channel))
                    || session.tick() != self.cycle
                    || session.state() != &checkpoint
                {
                    return Err(VerifyError::FenceViolation);
                }
                self.refused = true;
                self.affected.islands.insert(island);
                self.affected.channels.insert(commit_channel);
                return Ok(());
            }
            ChannelWordFlip { channel, .. }
            | ChannelDrop { channel, .. }
            | ChannelDuplicate { channel, .. } => channel,
        };
        self.affected.channels.insert(channel);
        self.affected
            .islands
            .insert(self.clean.cycles[self.cycle - 1].island);
        let ring = session.state_mut().channels.get_mut(&channel).unwrap();
        let last = (ring.head + ring.len - 1) % ring.slots.len();
        match self.fault {
            ChannelWordFlip { bit_mask, .. } => ring.slots[last] ^= bit_mask,
            ChannelDrop { .. } => {
                ring.slots[last] = 0;
                ring.len -= 1;
            }
            ChannelDuplicate { .. } => {
                if ring.len == ring.slots.len() {
                    return Err(ClusterError::CapacityExceeded(channel).into());
                }
                let tail = ring.tail();
                ring.slots[tail] = ring.slots[last];
                ring.len += 1;
            }
            _ => unreachable!(),
        }
        Ok(())
    }

    pub fn finish_forward(&mut self, state: &ClusterState) {
        let terminal = Locations::between(&self.clean.terminal, state, true);
        self.affected.islands.extend(&terminal.islands);
        self.affected.registers.extend(&terminal.registers);
        self.affected.memory.extend(&terminal.memory);
        self.affected.channels.extend(&terminal.channels);
        self.terminal = Some(terminal);
    }

    pub fn blocked(&mut self, spec: &SpatialClusterSpec, session: &Session<'_>) {
        for (index, island) in spec.islands.iter().enumerate() {
            if let Some(action) = session.pending(index) {
                self.affected.islands.insert(island.id);
                self.affected.channels.extend(action.channel());
                if let IslandAction::Recv { reg, .. } | IslandAction::Send { reg, .. } = action {
                    self.affected.registers.insert((island.id, reg));
                }
            }
        }
    }

    pub fn observe(&mut self, tick: &Cycle) {
        if tick.cycle < self.cycle {
            return;
        }
        if let Some(expected) = self.clean.cycles.get(tick.cycle - 1) {
            self.affected.observe(expected, tick);
        } else {
            self.affected.islands.insert(tick.island);
            self.affected.channels.extend(tick.action.channel());
        }
    }
}

pub(super) fn verify(
    spec: &SpatialClusterSpec,
    clean: &Trace,
    fault: Fault,
) -> Result<FaultReport, VerifyError> {
    let cycle = fault.resolve(spec, clean)?;
    let mut trial = Trial {
        clean,
        fault,
        cycle,
        affected: Locations::default(),
        refused: false,
        terminal: None,
    };
    let mut report = FaultReport {
        fault,
        cycle,
        outcome: Outcome::DetectedError,
        error: None,
        affected: Locations::default(),
        terminal: None,
        residual: None,
    };
    match execute(spec, clean.policy, Some(&mut trial)) {
        Err(VerifyError::Cluster(error)) => {
            match error {
                ClusterError::NonZeroTarget(id, reg) | ClusterError::ParkedRegister(id, reg) => {
                    trial.affected.islands.insert(id);
                    trial.affected.registers.insert((id, reg));
                }
                ClusterError::Pisa(id, ..) | ClusterError::StepLimit(id) => {
                    trial.affected.islands.insert(id);
                }
                ClusterError::WordTooWide(id, _) => {
                    trial.affected.channels.insert(id);
                }
                _ => {}
            }
            report.error = Some(error);
        }
        Err(error) => return Err(error),
        Ok(trace) => {
            report.outcome = if let Fault::PostHorizonReverse { commit_channel, .. } = fault {
                if !trial.refused || trace != *clean {
                    return Err(VerifyError::FenceViolation);
                }
                report.error = Some(ClusterError::IrreversibleCommit(commit_channel));
                Outcome::DetectedError
            } else if trial.terminal.as_ref().is_some_and(|t| !t.is_empty()) {
                Outcome::TerminalMismatch
            } else if !trace.residual.is_empty() {
                Outcome::BackwardResidual
            } else {
                Outcome::Masked
            };
            report.residual = Some(trace.residual);
        }
    }
    report.terminal = trial.terminal;
    report.affected = trial.affected;
    Ok(report)
}

pub(super) fn matrix(clean: &Trace) -> Vec<Fault> {
    let mut faults = Vec::new();
    if !clean.cycles.is_empty() {
        for (&island, m) in &clean.initial.machines {
            if m.regs.len() > 1 {
                faults.push(Fault::RegisterBitFlip {
                    island,
                    cycle: 1,
                    reg: 1,
                    bit_mask: 1,
                });
            }
        }
    }
    let mut sends = BTreeMap::<ChannelId, usize>::new();
    for tick in &clean.cycles {
        if let IslandAction::Send { channel, .. } = tick.action {
            let index = sends.entry(channel).or_default();
            let transfer_index = *index;
            faults.extend([
                Fault::ChannelWordFlip {
                    channel,
                    transfer_index,
                    bit_mask: 1,
                },
                Fault::ChannelDrop {
                    channel,
                    transfer_index,
                },
                Fault::ChannelDuplicate {
                    channel,
                    transfer_index,
                },
            ]);
            *index += 1;
        }
    }
    for &commit_channel in clean.metrics.receipts.keys() {
        let island = clean
            .cycles
            .iter()
            .find(|t| {
                t.action
                    == IslandAction::Commit {
                        channel: commit_channel,
                    }
            })
            .unwrap()
            .island;
        faults.push(Fault::PostHorizonReverse {
            island,
            commit_channel,
        });
    }
    faults
}
