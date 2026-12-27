//! Edition 2028 placement of quantized ONNX inference stages.

#[cfg(test)]
#[path = "../../tests/spatial_partition/bounds.rs"]
mod bounds;
mod emit;
mod graph;
mod mixer;
mod plan;
mod qdq;
pub mod report;
mod transport;

pub use emit::{Program, Verification};
pub use graph::{Edge, Graph, Network, Stage};
pub use mixer::encode_mixer_onnx;
pub use plan::{Island, Link, MAX_EDGES, MAX_STAGES, Plan, Policy};
