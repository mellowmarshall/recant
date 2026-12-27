//! Finite Edition 2028 pipelines of scalar LLVM functions.

pub(crate) mod island;
pub(crate) mod lower;
mod report;
pub(crate) mod source;
mod spec;
pub(crate) mod validate;
mod verify;

pub use lower::{Island, LiftedPipeline, lift_pipeline};
pub use report::LiftReport;
pub use spec::{Frontend, LiftError, Pipeline, Port, SpatialEdge, SpatialStage};
pub use verify::Witness;
