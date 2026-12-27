#![doc = "Cycle-accurate Recant-Core islands connected by bounded reversible SPSC bridges.
A program orders pipeline segments and host transfers. Kahn order selects a ready
action, while token and credit timestamps determine its earliest clock edge.
One loaded context occupies slot zero of each 10 MHz barrel. All other slots
are released. The stage-2 pick applies only to the Recant-Core inputs. Links,
clock phase composition and cluster totals are [I] UNCALIBRATED.

Each segment has a HALT fence in a single immutable program image. The
host passes this fence at a drain and undoes that one PC increment before
the inverse. A segment must start and finish with BR zero. The step limit
includes the stopping step. Only an explicit bridge commitment can discard
a word.

All islands run to a common barrel boundary. The pipeline counts real idle
clocks for waits, transfers and final alignment. Staggering shifts the tank
waveform only. The clock count and the channel semantics stay the same.
The trace retains one sample per island per elapsed clock for analysis."]

mod cases;
mod exec;
mod island;
mod papr;
mod report;
mod schedule;
mod topology;

pub use cases::{canonical_clusters, canonical_report};
pub use exec::{
    BridgeTrace, Execution, SchedulePolicy, Verification, exec_backward, exec_forward,
    verify_schedule_invariance,
};
pub use island::IslandRun;
pub use papr::{BridgeEnergy, ClusterEnergy, Envelope, PhaseComparison};
pub use report::{ClusterReport, Report};
pub use topology::{
    ArchDomain, BridgeLinkKind, BridgeSpec, CoreIslandSpec, IslandOp, SpatialCoreTopology,
    SpatialError,
};

/// Calibration status of every spatial composition.
pub const PROVENANCE: &str = "[I] UNCALIBRATED";
