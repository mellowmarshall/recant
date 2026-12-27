#![doc = "Edition 2028 spatial energy scorecards. Only the 10 MHz stage-2 inputs
are calibrated. The mapping to phases, bridge prices and cluster figures
are [I] UNCALIBRATED. Offsets rotate the physical clock waveform without
changing logical clocks or FIFO ordering."]

mod cases;
mod profile;
mod render;
mod report;
mod stagger;

pub use cases::{canonical_cases, canonical_report};
pub use profile::{CycleLoad, IslandProfile, Profile, Transfer, attojoules};
pub use report::{Comparison, LegScore, Scorecard, check_lockstep};
pub use stagger::{Alignment, PhaseLoads};

use crate::spatial_cluster::SpatialError;

fn validate_phases(count: usize) -> Result<(), SpatialError> {
    if matches!(count, 4 | 8) {
        Ok(())
    } else {
        Err("expected four or eight phases".to_owned().into())
    }
}
