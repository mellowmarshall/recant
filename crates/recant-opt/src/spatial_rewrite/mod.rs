#![doc = "Reversible rewrites for finite Edition 2028 spatial MIR batches.

The contract is a successful traversal from the supplied state. A removed
relay starts and ends with every register zero and both incident queues
empty. A framed stream starts and ends empty. Its consecutive little-endian
lanes must fit the original width, as required by MIR Send. Other registers,
resident queues and horizon receipts remain observable. The returned initial
state has the optimized topology. Use the original program to validate new
inputs before relying on its narrower word guards.

The optimizer checks concrete executions under all four schedule policies.
Placement and FIFO sizing inherit the finite DAG restriction and the exact
search cost of spatial_mir_opt."]

pub mod benchmarks;
mod coalesce;
mod frame;
mod peephole;
mod pipeline;
mod relay;
mod report;
mod verify;

pub use crate::spatial_mir_opt::{BufferMode, Objective, SpatialMirOptError, SpatialOptConfig};
pub use peephole::simplify;
pub use pipeline::{SpatialRewrite, rewrite_spatial_program};
pub use relay::Contraction;
pub use report::{Metrics, PROVENANCE, Report, Row};

use SpatialMirOptError as Error;

#[cfg(test)]
mod frame_tests;
#[cfg(test)]
mod tests;
