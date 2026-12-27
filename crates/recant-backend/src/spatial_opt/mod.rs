#![doc = "Schedule-specialized EXCH-RAM and reversible PISA-T codegen for finite spatial traces."]

pub(crate) mod emit;
pub(crate) mod layout;
mod peephole;
pub mod report;
mod verify;

pub use crate::spatial::{
    LoweredSpatialPisa, SpatialBackendError, SpatialMemoryMap, SpatialRun, run_lowered_forward,
    run_lowered_roundtrip,
};
use recant_mir::spatial::{SchedulePolicy, SpatialProgram};
pub use verify::verify;

/// Schedule using declared credits, then specialize storage and instructions
/// for the resulting issue order. Use [`LoweredSpatialPisa::for_input`] before
/// reading the memory map for an input with resident tokens.
pub fn lower_spatial_to_pisa(
    program: &SpatialProgram,
    policy: SchedulePolicy,
) -> Result<LoweredSpatialPisa, SpatialBackendError> {
    crate::spatial::lower(program, policy, true)
}
