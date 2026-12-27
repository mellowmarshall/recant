//! Explicit irreversible external [`CommitHorizon`] accounting and per-traversal
//! statistics separating zero-burn internal channel traffic from external commits.

use std::collections::{BTreeMap, BTreeSet};

use recant_energy::WORD_BITS;

use crate::gals_exec::{Dir, GalsError, GalsExecutor, GalsState, IslandStats};
use crate::gals_wdm::LinkStats;
use crate::hetero_bridge::IslandSpec;

use super::{SpatialChannel, SpatialFabricError, SpatialLinkKind};

/// One explicit irreversible external commit event recorded on an unbound port.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HorizonEvent {
    /// Monotonic 1-based sequence number.
    pub seq: u64,
    /// Caller-supplied boundary identifier.
    pub label: String,
    /// Island index hosting the committed external output port.
    pub island: usize,
    /// External (unbound) output port index.
    pub port: usize,
    /// Exact 32-bit words exported across the irreversible boundary.
    pub words: Vec<u32>,
    /// Number of committed 32-bit words.
    pub committed_words: u64,
    /// Number of committed bits (`committed_words * 32`).
    pub committed_bits: u64,
    /// Machine wall time at commit, ps.
    pub at_elapsed_ps: u128,
    /// Local island cycle at commit.
    pub at_island_cycle: u64,
    /// Cumulative zero-burn internal words transferred before this commit.
    pub internal_words_before_commit: u64,
}

/// Accounting separating zero-burn internal reversible transfers from
/// irreversible external commit boundaries.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct CommitHorizon {
    /// Cumulative 32-bit words moved across internal reversible channels.
    pub internal_words: u64,
    /// Irreversible bit-erasure burn on internal channels (strictly zero).
    pub internal_burn: u64,
    /// Total 32-bit words committed across irreversible external horizons.
    pub committed_words: u64,
    /// Total bits committed across irreversible external horizons.
    pub committed_bits: u64,
    /// True once at least one external commit boundary has been crossed.
    pub irreversible_boundary_crossed: bool,
    /// Ordered external commit events.
    pub horizon_events: Vec<HorizonEvent>,
}

/// Per-island execution measurements for one traversal direction.
#[derive(Clone, Debug, PartialEq)]
pub struct SpatialIslandRun {
    /// Identity, technology, clock, and `[I] UNCALIBRATED` op energy.
    pub spec: IslandSpec,
    /// Active ticks and send/receive stall counts.
    pub ticks: IslandStats,
    /// Committed non-padding PE operations.
    pub issued_ops: u128,
    /// Island wall time through its last scheduled edge, ps.
    pub elapsed_ps: u128,
    /// `[I] UNCALIBRATED` dynamic compute energy, pJ.
    pub compute_pj: f64,
}

/// Per-channel traffic, stall, EOE, and energy accounting for one traversal.
#[derive(Clone, Debug, PartialEq)]
pub struct SpatialLinkStats {
    /// Channel descriptor oriented in the active traversal direction.
    pub channel: SpatialChannel,
    /// Canonical link kind.
    pub kind: SpatialLinkKind,
    /// True when a `SyncWire` engaged its CDC synchronizer penalty.
    pub synchronizer_active: bool,
    /// Effective one-way flight latency per word including converters/sync, ps.
    pub effective_flight_ps: u64,
    /// Underlying GALS channel traffic and total link energy.
    pub traffic: LinkStats,
    /// Electrical-to-optical conversions counted on this channel.
    pub eo_events: u64,
    /// Optical-to-electrical conversions counted on this channel.
    pub oe_events: u64,
    /// `[I] UNCALIBRATED` medium/transceiver transport energy, pJ.
    pub transport_pj: f64,
    /// `[I] UNCALIBRATED` EOE conversion energy, pJ.
    pub conversion_pj: f64,
}

/// Aggregate traversal measurements for one direction.
#[derive(Clone, Debug, PartialEq)]
pub struct SpatialRunStats {
    /// Traversal direction.
    pub direction: Dir,
    /// Global makespan through the last scheduled edge, ps.
    pub elapsed_ps: u128,
    /// Per-island accounting in construction order.
    pub islands: Vec<SpatialIslandRun>,
    /// Per-channel accounting in construction order.
    pub links: Vec<SpatialLinkStats>,
    /// Total 32-bit words transferred across internal reversible links.
    pub internal_words: u64,
    /// Irreversible burn on internal reversible links (strictly zero).
    pub internal_burn: u64,
    /// Total electrical-to-optical conversions across all links.
    pub eo_events: u128,
    /// Total optical-to-electrical conversions across all links.
    pub oe_events: u128,
    /// Total send stall edges summed across all islands.
    pub total_send_stalls: u64,
    /// Total receive stall edges summed across all islands.
    pub total_recv_stalls: u64,
    /// `[I] UNCALIBRATED` dynamic island compute energy, pJ.
    pub compute_pj: f64,
    /// `[I] UNCALIBRATED` link transport energy, pJ.
    pub transport_pj: f64,
    /// `[I] UNCALIBRATED` link EOE conversion energy, pJ.
    pub conversion_pj: f64,
    /// `[I] UNCALIBRATED` total dynamic energy (`compute + transport + conversion`), pJ.
    pub total_pj: f64,
    /// Internal channel transfer throughput, words per nanosecond.
    pub throughput_words_per_ns: f64,
}

impl SpatialRunStats {
    /// Sum of electrical-to-optical and optical-to-electrical conversion events.
    pub const fn eoe_events(&self) -> u128 {
        self.eo_events + self.oe_events
    }
}

#[derive(Clone, PartialEq)]
pub(crate) struct ReplayStep {
    pub(crate) dir: Dir,
    pub(crate) max_ticks: u64,
    pub(crate) outcome: Result<bool, Box<GalsError>>,
}

pub(crate) struct PreCommitCheckpoint {
    pub(crate) state: GalsState,
    pub(crate) history: Vec<ReplayStep>,
    prior_internal_words: u64,
    horizon: CommitHorizon,
}

pub(crate) struct HorizonTracker {
    pub(crate) prior_internal_words: u64,
    pub(crate) horizon: CommitHorizon,
    committed_port_offsets: BTreeMap<(usize, usize), usize>,
    pre_commit: Option<PreCommitCheckpoint>,
}

impl HorizonTracker {
    pub(crate) fn new() -> Self {
        Self {
            prior_internal_words: 0,
            horizon: CommitHorizon::default(),
            committed_port_offsets: BTreeMap::new(),
            pre_commit: None,
        }
    }

    pub(crate) fn sync_internal_words(&mut self, current_dir_words: u64) {
        self.horizon.internal_words = self.prior_internal_words.saturating_add(current_dir_words);
        self.horizon.internal_burn = 0;
    }

    pub(crate) fn check_reversible(&self) -> Result<(), SpatialFabricError> {
        if self.horizon.irreversible_boundary_crossed {
            return Err(SpatialFabricError::HorizonNotReversible {
                horizon_events: self.horizon.horizon_events.len(),
                committed_words: self.horizon.committed_words,
            });
        }
        Ok(())
    }

    pub(crate) fn uncommitted_ports(
        &self,
        island: usize,
        port_count: usize,
        bound_tx_ports: &BTreeSet<(usize, usize)>,
        state: &GalsState,
    ) -> Vec<usize> {
        (0..port_count)
            .filter(|&port| {
                !bound_tx_ports.contains(&(island, port))
                    && state.islands[island].outputs[port].len()
                        > self
                            .committed_port_offsets
                            .get(&(island, port))
                            .copied()
                            .unwrap_or(0)
            })
            .collect()
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn commit_port(
        &mut self,
        label: String,
        island: usize,
        port: usize,
        port_count: usize,
        bound_tx_ports: &BTreeSet<(usize, usize)>,
        machine: &GalsExecutor,
        history: &[ReplayStep],
    ) -> Result<HorizonEvent, SpatialFabricError> {
        if label.trim().is_empty() {
            return Err(SpatialFabricError::Invalid("empty horizon label"));
        }
        if port >= port_count {
            return Err(SpatialFabricError::Invalid("horizon port index"));
        }
        if bound_tx_ports.contains(&(island, port)) {
            return Err(SpatialFabricError::Invalid(
                "cannot commit internal channel port",
            ));
        }
        let local = machine.island_state(island);
        let all_words = &local.outputs[port];
        let offset = self
            .committed_port_offsets
            .get(&(island, port))
            .copied()
            .unwrap_or(0);
        if all_words.len() <= offset {
            return Err(SpatialFabricError::Invalid(
                "no uncommitted external words ready",
            ));
        }
        if self.pre_commit.is_none() {
            self.pre_commit = Some(PreCommitCheckpoint {
                state: machine.state(),
                history: history.to_vec(),
                prior_internal_words: self.prior_internal_words,
                horizon: self.horizon.clone(),
            });
        }
        let newly_committed = all_words[offset..].to_vec();
        let word_count = newly_committed.len() as u64;
        let bit_count = word_count * WORD_BITS;
        let seq = (self.horizon.horizon_events.len() as u64) + 1;
        let event = HorizonEvent {
            seq,
            label,
            island,
            port,
            words: newly_committed,
            committed_words: word_count,
            committed_bits: bit_count,
            at_elapsed_ps: machine.elapsed_ps(),
            at_island_cycle: local.cycle,
            internal_words_before_commit: self.horizon.internal_words,
        };
        self.committed_port_offsets
            .insert((island, port), all_words.len());
        self.horizon.committed_words += word_count;
        self.horizon.committed_bits += bit_count;
        self.horizon.irreversible_boundary_crossed = true;
        self.horizon.horizon_events.push(event.clone());
        Ok(event)
    }

    const NO_CHECKPOINT: SpatialFabricError =
        SpatialFabricError::Invalid("no committed horizon to restore");

    pub(crate) fn checkpoint(&self) -> Result<&PreCommitCheckpoint, SpatialFabricError> {
        self.pre_commit.as_ref().ok_or(Self::NO_CHECKPOINT)
    }

    pub(crate) fn apply_restored(&mut self) -> Result<Vec<ReplayStep>, SpatialFabricError> {
        let checkpoint = self.pre_commit.take().ok_or(Self::NO_CHECKPOINT)?;
        self.prior_internal_words = checkpoint.prior_internal_words;
        self.horizon = checkpoint.horizon;
        self.committed_port_offsets.clear();
        Ok(checkpoint.history)
    }
}
