//! Finite Edition 2028 pipelines of scalar LLVM functions.

mod island;
mod lower;
mod report;
mod source;
mod spec;
mod validate;
mod verify;

pub use lower::{Island, LiftedPipeline, lift_pipeline};
pub use report::LiftReport;
pub use spec::{Frontend, LiftError, Pipeline, Port, SpatialEdge, SpatialStage};
pub use verify::Witness;
