use recant_mir::spatial::{LinkKind, SpatialError};
use recant_mir::target::TargetArch;

/// The same module readers as the scalar copy lifter.
#[derive(Clone, Copy, Debug)]
pub enum Frontend {
    /// Rust LLVM IR, including the RV32IM target.
    Rust,
    /// Clang LLVM IR for RV32IM.
    Clang,
}

/// One scalar argument or result in the function's ABI order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Port<'a> {
    /// An entry argument or a retained network result.
    External,
    /// One token per firing. Repeating a stream in a signature forms a burst.
    Stream(&'a str),
}

/// One clock domain and its scalar compute-copy-uncompute island.
#[derive(Clone, Debug)]
pub struct SpatialStage<'a> {
    /// Unique region identifier.
    pub name: &'a str,
    /// Physical implementation.
    pub arch: TargetArch,
    /// Module reader.
    pub frontend: Frontend,
    /// Complete LLVM module.
    pub ir: &'a str,
    /// Function symbol or Rust path in the module.
    pub function: &'a str,
    /// Number of executions with distinct input and result slots.
    pub firings: usize,
    /// Ordered arguments, with widths inferred from the lifted ABI.
    pub inputs: Vec<Port<'a>>,
    /// Ordered result words, with widths inferred from the lifted ABI.
    pub outputs: Vec<Port<'a>>,
}

/// A bounded, initially empty, single-producer single-consumer link.
#[derive(Clone, Copy, Debug)]
pub struct SpatialEdge<'a> {
    /// Unique channel identifier.
    pub name: &'a str,
    /// Sole producer region.
    pub source: &'a str,
    /// Sole consumer region.
    pub sink: &'a str,
    /// Token width in bits, one of 8, 16 or 32.
    pub bits: u16,
    /// Positive FIFO capacity in tokens.
    pub capacity: usize,
    /// Physical link medium.
    pub link: LinkKind,
}

/// A connected streaming DAG. Declaration order breaks scheduling ties.
#[derive(Clone, Debug)]
pub struct Pipeline<'a> {
    /// Each external interface is flattened in stage, firing, then port order.
    pub stages: Vec<SpatialStage<'a>>,
    /// Channel declarations in stable ID order.
    pub edges: Vec<SpatialEdge<'a>>,
}

/// Refusals during lifting, scheduling or differential execution.
#[derive(Debug, PartialEq, Eq)]
pub enum LiftError {
    /// A spatial name is invalid or repeated.
    Name(String),
    /// A region or stream is missing.
    Unknown(String),
    /// A stream has an invalid capacity or element type.
    Channel(String),
    /// A port targets another region's endpoint.
    Ownership(String),
    /// A stage signature or token width does not match.
    Signature(String),
    /// A stream is unused or has different production and consumption counts.
    Balance(String),
    /// A directed cycle cannot start with empty channels.
    Cycle,
    /// The network needs at least two regions in one connected component.
    Disconnected,
    /// The finite expansion or address space is too large.
    Limit,
    /// Refusal from the scalar LLVM reader or lifter.
    Lift(String, Box<crate::Error>),
    /// The stage requires an operation outside the spatial word machine.
    Unsupported(String),
    /// Law L13 or execution failure.
    Spatial(SpatialError),
    /// An external input has the wrong width or the input count is wrong.
    Inputs,
    /// The original function and the scalar lift disagree.
    Reference(String),
    /// A forward trace or restored state differs from the expected image.
    Mismatch,
}

impl From<SpatialError> for LiftError {
    fn from(e: SpatialError) -> Self {
        Self::Spatial(e)
    }
}

impl std::fmt::Display for LiftError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Lift(stage, err) => write!(f, "{stage} failed to lift ({err})"),
            Self::Spatial(err) => err.fmt(f),
            other => write!(f, "spatial lift {other:?}"),
        }
    }
}

impl std::error::Error for LiftError {}
