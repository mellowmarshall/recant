#![doc = "Law L13 register allocation for independent PISA-T banks sharing one EXCH-RAM."]

mod emit;
mod execute;
mod liveness;
mod plan;
pub mod report;
mod verify;

pub use emit::AllocatedSpatialPisa;
pub use execute::AllocatedRun;
pub use liveness::{LiveRange, Liveness};
pub use plan::{Allocation, Home, IslandPlan};
use recant_mir::spatial::{
    ChannelId, RegionId, SchedulePolicy, SpatialError, SpatialProgram, SpatialState,
};
use std::fmt;

use crate::spatial::SpatialBackendError;
pub use report::run_suite;
pub use verify::{verify_allocated, verify_static};

#[doc = "Maximum declared words in one island, including untouched inputs."]
pub const MAX_VIRTUAL_REGS: usize = 4096;
#[doc = "Maximum MIR operations in one island."]
pub const MAX_OPS_PER_ISLAND: usize = 65_536;
#[doc = "Maximum dedicated spill words across all islands."]
pub const MAX_SPILL_SLOTS: usize = 8192;
#[doc = "Maximum aggregate MIR operations before schedule construction."]
pub const MAX_TOTAL_OPS: usize = 262_144;
#[doc = "Maximum baseline EXCH-RAM footprint for differential execution."]
pub const MAX_RAM_WORDS: usize = 1 << 20;

#[doc = "Architectural limit for every island, including the constant zero register."]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AllocConfig {
    #[doc = "Exclusive index bound in 1..=32. r0 is read-only and shift amounts are immediates. One writable register suffices for a local unary update. A binary operation, spill address, width guard or full constant can require two. The three-entry path borrows EXCH-RAM word zero for a second operand and restores it at every operation boundary."]
    pub physical_regs: usize,
}

#[doc = "Allocation, static validation and execution failures."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AllocError {
    #[doc = "Required bank size and supplied bank size, both including r0."]
    InsufficientBank(usize, usize),
    #[doc = "Register numbers have only five bits."]
    BankTooLarge(usize),
    #[doc = "The island declares too many virtual words."]
    VirtualLimit(RegionId),
    #[doc = "The island exceeds the per-trace operation budget."]
    OperationLimit(RegionId),
    #[doc = "Aggregate work exceeds the schedule budget."]
    ProgramLimit,
    #[doc = "The spill map exceeds its word budget."]
    SpillLimit,
    #[doc = "The image exceeds the EXCH-RAM budget."]
    MemoryLimit,
    #[doc = "A commitment prevents backward execution."]
    IrreversibleCommit(ChannelId),
    #[doc = "Malformed layout, exchange sequence or instruction stream."]
    InvalidImage,
    #[doc = "Island, instruction offset and offending register number."]
    RegisterOutOfBank(RegionId, usize, usize),
    #[doc = "Execution differed from MIR, baseline PISA-T or the complete entry image."]
    Mismatch,
    #[doc = "Law L13, schedule or emulator failure."]
    Backend(SpatialBackendError),
}

impl From<SpatialBackendError> for AllocError {
    fn from(error: SpatialBackendError) -> Self {
        match error {
            SpatialBackendError::IrreversibleCommit(id) => Self::IrreversibleCommit(id),
            other => Self::Backend(other),
        }
    }
}

impl From<SpatialError> for AllocError {
    fn from(error: SpatialError) -> Self {
        match error {
            SpatialError::IrreversibleCommit(id) => Self::IrreversibleCommit(id),
            other => SpatialBackendError::from(other).into(),
        }
    }
}

impl fmt::Display for AllocError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Backend(error) => error.fmt(f),
            Self::InsufficientBank(need, got) => {
                write!(f, "need {need} PISA-T registers, got {got}")
            }
            other => write!(f, "spatial allocation failed: {other:?}"),
        }
    }
}

impl std::error::Error for AllocError {}

#[doc = "Validate L13 and assign permanent register or EXCH-RAM homes."]
pub fn allocate_spatial_program(
    program: &SpatialProgram,
    config: AllocConfig,
) -> Result<Allocation, AllocError> {
    plan::allocate(program, config)
}

#[doc = "Specialize the schedule to FIFO lengths. Payloads remain runtime inputs."]
pub fn lower_spatial_allocated(
    program: &SpatialProgram,
    initial: &SpatialState,
    policy: SchedulePolicy,
    config: AllocConfig,
) -> Result<AllocatedSpatialPisa, AllocError> {
    let allocation = allocate_spatial_program(program, config)?;
    allocation.check_shape(initial)?;
    let image = emit::lower(program, initial, policy, allocation)?;
    verify_static(&image)?;
    Ok(image)
}
