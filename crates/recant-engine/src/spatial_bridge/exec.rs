use super::{BridgedSpatialNetwork, SpatialBridgeError, lower_mir_to_fabric};
use crate::gals_exec::{Dir, GalsError, GalsState};
use crate::spatial_fabric::{CommitHorizon, SpatialFabricError, SpatialLinkKind, SpatialRunStats};
use recant_mir::spatial::{
    ChannelId, SchedulePolicy, SpatialProgram, SpatialState, cost, exec_forward,
};
use recant_mir::target::TargetArch;
use std::collections::BTreeMap;

use SpatialBridgeError::Mismatch;

/// Evidence from two independent schedules and the timed inverse.
/// The backward run starts at the first staged receipt if a commit occurred.
#[derive(Clone, Debug, PartialEq)]
pub struct BridgeRunReport {
    /// Timed final logical register and FIFO image.
    pub state: SpatialState,
    /// Timed dequeue logs in consumption order.
    pub transfers: BTreeMap<ChannelId, Vec<u32>>,
    /// Actual horizon receipts by MIR channel.
    pub committed: BTreeMap<ChannelId, Vec<u32>>,
    /// Timed forward measurements, including all stalls and flights.
    pub forward: SpatialRunStats,
    /// Timed inverse measurements for the reversible prefix.
    pub backward: SpatialRunStats,
    /// Checked checkpoint measurements immediately before the first commit.
    pub pre_commit: Option<SpatialRunStats>,
    /// Forward horizon events before checkpoint restoration.
    pub horizon: CommitHorizon,
    /// Actual refusal from the fabric before rollback, if committed.
    pub post_commit_refusal: Option<SpatialFabricError>,
    /// Timed inverse image, also checked against the full physical state.
    pub restored: SpatialState,
    /// Independent [I] UNCALIBRATED static MIR transport estimate.
    pub mir_cost: cost::CostReport,
}

impl BridgeRunReport {
    /// Maximum effective flight of an actual launch, including conversion.
    pub fn max_flight_ps(&self) -> u64 {
        self.forward
            .links
            .iter()
            .filter(|l| l.traffic.words != 0)
            .map(|l| l.effective_flight_ps)
            .max()
            .unwrap_or(0)
    }

    /// [I] UNCALIBRATED transport and conversion energy in pJ.
    pub fn link_pj(&self) -> f64 {
        self.forward.transport_pj + self.forward.conversion_pj
    }
}

/// Compile a network and check timed execution against round-robin MIR.
pub fn execute_and_verify_mir_parity(
    program: &SpatialProgram,
    initial: &SpatialState,
) -> Result<BridgeRunReport, SpatialBridgeError> {
    lower_mir_to_fabric(program)?.execute_and_verify(initial)
}

impl BridgedSpatialNetwork {
    fn project(&self, physical: &GalsState) -> SpatialState {
        let t = &self.program().topology;
        let registers = t
            .regions
            .iter()
            .zip(&physical.islands)
            .map(|(r, state)| (r.id, state.regs.as_flattened()[..r.local_words].to_vec()))
            .collect();
        let channels = t
            .channels
            .iter()
            .zip(&physical.channels)
            .map(|(ch, fifo)| {
                let words = self.orient(ch.id, fifo.iter().map(|w| w.word).collect());
                (ch.id, words.into())
            })
            .collect();
        SpatialState {
            registers,
            channels,
        }
    }

    fn check_endpoints(&self, stats: &SpatialRunStats) -> Result<(), SpatialBridgeError> {
        let regions = &self.program().topology.regions;
        let optical = |i: usize| regions[i].arch == TargetArch::OpticalMzi;
        let (mut eo, mut oe) = (0u128, 0u128);
        for (link, spec) in stats.links.iter().zip(&self.program().topology.channels) {
            let mut endpoints = (spec.src, spec.dst);
            if self.reversed.contains(&spec.id) != (stats.direction == Dir::Backward) {
                endpoints = (spec.dst, spec.src);
            }
            if link.kind.key() != spec.link.name()
                || link.channel.spec.depth() != spec.capacity
                || (
                    regions[link.channel.from.0].id,
                    regions[link.channel.to.0].id,
                ) != endpoints
            {
                return Err(Mismatch("physical channel binding"));
            }
            let src = optical(link.channel.from.0);
            let dst = optical(link.channel.to.0);
            let wdm = link.kind == SpatialLinkKind::OpticalWdm;
            let words = link.traffic.words;
            let expected_eo = if wdm { !src } else { dst };
            let expected_oe = if wdm { !dst } else { src };
            if link.eo_events != words * u64::from(expected_eo)
                || link.oe_events != words * u64::from(expected_oe)
            {
                return Err(Mismatch("directional optical conversions"));
            }
            eo += u128::from(link.eo_events);
            oe += u128::from(link.oe_events);
        }
        if (eo, oe) != (stats.eo_events, stats.oe_events) || stats.internal_burn != 0 {
            return Err(Mismatch("fabric accounting"));
        }
        Ok(())
    }

    /// Run a compiled network with up to ten million scheduled edges per direction.
    pub fn execute_and_verify(
        &self,
        initial: &SpatialState,
    ) -> Result<BridgeRunReport, SpatialBridgeError> {
        self.execute_and_verify_with_limit(initial, 10_000_000)
    }

    /// Set the per-direction edge budget, including stalls. A horizon
    /// pauses the calendar without replenishing the forward budget.
    pub fn execute_and_verify_with_limit(
        &self,
        initial: &SpatialState,
        max_edges: u64,
    ) -> Result<BridgeRunReport, SpatialBridgeError> {
        let reference = exec_forward(self.program(), initial, SchedulePolicy::RoundRobin)?;
        let mut machine = self.machine(initial)?;
        let start = machine.state();
        let mut committed = BTreeMap::<ChannelId, Vec<u32>>::new();
        let mut checkpoint = None;
        let mut budget = max_edges;
        loop {
            let done = machine.advance(Dir::Forward, budget)?;
            if done {
                machine.settle();
            }
            if let Some((port, ticks)) = machine.export() {
                let channel = self.exports.get(&port).ok_or(Mismatch("unbound export"))?;
                budget = max_edges - ticks;
                if checkpoint.is_none() {
                    checkpoint =
                        Some((machine.state(), machine.stats(), machine.horizon().clone()));
                }
                let receipt =
                    machine.commit_horizon(format!("channel-{}", channel.0), port.0, port.1)?;
                committed.entry(*channel).or_default().extend(receipt.words);
            } else if !done {
                return Err(SpatialFabricError::Gals(GalsError::StepLimitExceeded).into());
            }
            if done {
                break;
            }
        }
        let state = self.project(&machine.state());
        let transfers: BTreeMap<_, _> = self
            .program()
            .topology
            .channels
            .iter()
            .zip(machine.received())
            .filter(|(_, words)| !words.is_empty())
            .map(|(ch, words)| (ch.id, words.to_vec()))
            .collect();
        if state.registers != reference.state.registers {
            return Err(Mismatch("registers"));
        }
        if state.channels != reference.state.channels {
            return Err(Mismatch("resident FIFO order"));
        }
        if transfers != reference.transfers {
            return Err(Mismatch("dequeue order"));
        }
        if committed != reference.committed {
            return Err(Mismatch("commit receipts"));
        }
        let forward = machine.stats();
        self.check_endpoints(&forward)?;
        for (ch, link) in self.program().topology.channels.iter().zip(&forward.links) {
            let words = transfers.get(&ch.id).map_or(0, Vec::len);
            if link.traffic.words != words as u64 || link.traffic.max_occupancy > ch.capacity {
                return Err(Mismatch("link traffic"));
            }
        }
        let mir_cost = cost::report(self.program())?;
        let horizon = machine.horizon().clone();
        if forward.internal_words != mir_cost.total_words as u64
            || horizon.internal_words != forward.internal_words
            || horizon.committed_words != committed.values().map(|v| v.len() as u64).sum::<u64>()
        {
            return Err(Mismatch("launch or commit count"));
        }
        let (pre_commit, post_commit_refusal) = if let Some((image, stats, boundary)) = checkpoint {
            let refusal = match machine.advance(Dir::Backward, 1) {
                Err(e @ SpatialFabricError::HorizonNotReversible { .. }) => e,
                _ => return Err(Mismatch("post-commit reversal guard")),
            };
            if machine.restore_pre_commit()? != image
                || machine.stats() != stats
                || machine.horizon() != &boundary
            {
                return Err(Mismatch("pre-commit checkpoint"));
            }
            (Some(stats), Some(refusal))
        } else {
            (None, None)
        };
        machine.run(Dir::Backward, max_edges)?;
        machine.settle();
        let backward = machine.stats();
        self.check_endpoints(&backward)?;
        let end = machine.state();
        let restored = self.project(&end);
        if end != start || &restored != initial {
            return Err(Mismatch("timed inverse"));
        }
        Ok(BridgeRunReport {
            state,
            transfers,
            committed,
            forward,
            backward,
            pre_commit,
            horizon,
            post_commit_refusal,
            restored,
            mir_cost,
        })
    }
}
