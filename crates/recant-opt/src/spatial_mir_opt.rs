#![doc = "Placement and exact FIFO sizing for finite spatial MIR DAGs.

The graph follows each FIFO's actual launch direction, including inverse
traces. A declared but idle channel retains its declared direction. Feedback
returns a typed error even if the finite trace is executable.

[I] UNCALIBRATED estimates use the adiabatic MIR target for 2LAL, S2LAL
and RTWO at 300, 200 and 100 ps, and OpticalMzi for a 50 ps linear mesh.
PisaT and NativeHost inputs use the S2LAL and RTWO compute proxies with
their original clocks. Other adiabatic clocks use the 2LAL compute proxy.
Each instruction takes one issue slot. Link prices come from MIR. The
critical path includes serialized word flights. Capacity affects liveness
and clock stalls separately from the analytical placement objective.

The exact search may take exponential time. MinLive minimizes the maximum
depth, then makes the capacity vector irreducible in declaration order.
ZeroStall preserves unbounded clock issue times for the empty and supplied
markings. Execution proofs cover the concrete state passed to the verifier."]

mod buffers;
mod extract;
mod report;
mod rewrite;
pub mod suite;
mod verify;

pub use crate::spatial_opt::Objective;
use crate::spatial_opt::{Partition, buffer::BufferSizing};
use recant_mir::spatial::{ChannelId, RegionId, SpatialError, SpatialProgram, SpatialState};
pub use report::{SpatialMirReport, SpatialMirRow};
pub(crate) use rewrite::fixed_placement;
pub use rewrite::optimize_spatial_program;
pub use verify::{RewriteProof, prove_tight_liveness, verify_rewrite_equivalence};

/// Energy and timing provenance for both renderings.
pub const PROVENANCE: &str = "[I] UNCALIBRATED analytical compute and MIR link costs. Delay is the batch critical path. FIFO depths are in words.";

/// Capacity to install on each physical FIFO.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BufferMode {
    /// Minimize the largest depth, then remove redundant slots in declaration order.
    MinLive,
    /// Preserve every unbounded ClockDriven issue time.
    ZeroStall,
}

impl BufferMode {
    /// Stable report label.
    pub fn name(self) -> &'static str {
        match self {
            Self::MinLive => "min_live",
            Self::ZeroStall => "zero_stall",
        }
    }
}

/// Optimize a single finite batch. Always preserve empty-queue liveness
/// and optionally the supplied resident marking as required by L13.
#[derive(Clone, Debug)]
pub struct SpatialOptConfig {
    /// Cost minimized over the full graph.
    pub objective: Objective,
    /// Depth selection after placement.
    pub buffer_mode: BufferMode,
    /// Positive capacity floor on every FIFO.
    pub min_capacity: usize,
    /// Concrete registers and queues for resident input and execution checks.
    pub initial: Option<SpatialState>,
}

impl Default for SpatialOptConfig {
    fn default() -> Self {
        Self {
            objective: Objective::MinEnergy,
            buffer_mode: BufferMode::MinLive,
            min_capacity: 1,
            initial: None,
        }
    }
}

/// Local work and transport counts, keyed independently of trace order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RegionProfile {
    /// Region key.
    pub id: RegionId,
    /// Modular additions.
    pub adds: usize,
    /// Word rotations.
    pub rotations: usize,
    /// Register XOR operations.
    pub xors: usize,
    /// Register exchanges.
    pub swaps: usize,
    /// Sends and receives in either direction, including commits.
    pub transfers: usize,
    /// External dequeues among the transfers.
    pub commits: usize,
}

/// Physical traffic in one traversal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChannelProfile {
    /// FIFO key.
    pub id: ChannelId,
    /// Words launched, counted once each.
    pub words: usize,
    /// Consecutive launches on this FIFO, in producer order.
    pub bursts: Vec<usize>,
    /// The trace sends from the declared consumer.
    pub reverse: bool,
}

/// The exact solver scores and the materialized placement.
#[derive(Clone, Debug, PartialEq)]
pub struct OptimizedSpatialProgram {
    /// Original traces and IDs with the selected hardware.
    pub optimized: SpatialProgram,
    /// Input placement score in pJ or pJ·ps.
    pub baseline_cost: f64,
    /// Selected score in the same units.
    pub optimized_cost: f64,
    /// Selected compute and physical link ledger, including same-domain FIFOs.
    pub placement: Partition,
    /// Smallest common depths and per-channel stall-free depths.
    pub buffers: BufferSizing,
    /// Operation counts in topology order.
    pub regions: Vec<RegionProfile>,
    /// Launch counts in topology order.
    pub channels: Vec<ChannelProfile>,
}

/// Validation, placement and executable witness failures.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SpatialMirOptError {
    /// MIR diagnostic, including deadlock and state guards.
    Mir(SpatialError),
    /// A region dependency graph contains feedback.
    Cycle,
    /// A capacity override must be positive.
    ZeroCapacity,
    /// Input exceeds the representable traffic or timing range.
    Overflow,
    /// No admissible finite assignment.
    Placement(&'static str),
    /// An instruction, boundary or identity changed.
    Structure,
    /// A policy changed a register, FIFO, receipt or transfer.
    ForwardMismatch,
    /// Inversion failed to restore the exact input or crossed a horizon.
    BackwardMismatch,
    /// Reducing the selected FIFO did not demonstrate a deadlock.
    NotTight(ChannelId),
}

impl From<SpatialError> for SpatialMirOptError {
    fn from(error: SpatialError) -> Self {
        Self::Mir(error)
    }
}

impl std::fmt::Display for SpatialMirOptError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "spatial MIR optimization {self:?}")
    }
}

impl std::error::Error for SpatialMirOptError {}
