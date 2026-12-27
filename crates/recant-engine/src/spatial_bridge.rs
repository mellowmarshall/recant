#![doc = "Edition 2028 spatial MIR on the timed four-link fabric. Each checked local instruction issues on one island edge. All costs and delays are [I] UNCALIBRATED."]

pub mod cases;
mod exec;
mod lower;
pub mod onnx_suite;
pub mod report;

pub use exec::{BridgeRunReport, execute_and_verify_mir_parity};
pub use lower::{BridgedSpatialNetwork, lower_mir_to_fabric};

use crate::spatial_fabric::SpatialFabricError;
use recant_mir::spatial::SpatialError;
use std::fmt;

/// Validation, execution and differential verification failures.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpatialBridgeError {
    /// Structural or dynamic MIR guard.
    Mir(SpatialError),
    /// Timed channel, island, budget or horizon failure.
    Fabric(SpatialFabricError),
    /// An independent witness disagreed.
    Mismatch(&'static str),
    /// A spatial inference plan could not be built.
    Plan(String),
}

impl From<SpatialError> for SpatialBridgeError {
    fn from(value: SpatialError) -> Self {
        Self::Mir(value)
    }
}

impl From<SpatialFabricError> for SpatialBridgeError {
    fn from(value: SpatialFabricError) -> Self {
        Self::Fabric(value)
    }
}

impl fmt::Display for SpatialBridgeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Mir(e) => e.fmt(f),
            Self::Fabric(e) => e.fmt(f),
            Self::Mismatch(reason) => write!(f, "spatial parity failure: {reason}"),
            Self::Plan(reason) => write!(f, "spatial plan error: {reason}"),
        }
    }
}

impl std::error::Error for SpatialBridgeError {}
