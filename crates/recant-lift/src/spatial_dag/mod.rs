#![doc = "Finite multi-rate graphs of LLVM kernels with bounded Law L13 channels."]

mod cases;
mod lower;
mod report;
mod validate;
mod verify;

pub use cases::{DagCase, canonical_cases, kernel_ir};
pub use lower::{LiftedDag, lift_dag_pipeline};
pub use report::{DagReport, run_suite};
pub use verify::{DagWitness, verify_dag_pipeline};

use recant_mir::spatial::{LinkKind, SpatialError};
use recant_mir::target::TargetArch;

#[doc = "Maximum number of regions, including horizon sinks."]
pub const MAX_DAG_NODES: usize = 64;
#[doc = "Maximum number of distinct FIFOs."]
pub const MAX_DAG_EDGES: usize = 256;
#[doc = "Maximum number of tokens at either endpoint per firing."]
pub const MAX_RATE: usize = 64;
#[doc = "Maximum number of independent frames per region."]
pub const MAX_FIRINGS: usize = 1024;
#[doc = "Separate bounds on expanded instructions and total register and FIFO words."]
pub const MAX_DAG_OPS: usize = 1 << 18;

#[doc = "A compute island or an explicit external effect."]
#[derive(Clone, Copy, Debug)]
pub enum DagKernel<'a> {
    #[doc = "Straight-line scalar Rust LLVM IR."]
    Llvm {
        #[doc = "Complete LLVM module."]
        ir: &'a str,
        #[doc = "Symbol or Rust path."]
        function: &'a str,
    },
    #[doc = "A terminal, single-channel sink without a scalar function."]
    Commit,
}

#[doc = "One clock domain. Unbound LLVM arguments and results form the external interface."]
#[derive(Clone, Copy, Debug)]
pub struct DagNode<'a> {
    #[doc = "Unique region identifier."]
    pub name: &'a str,
    #[doc = "Physical execution profile."]
    pub arch: TargetArch,
    #[doc = "Number of executions in this batch."]
    pub firings: usize,
    #[doc = "Local computation or output horizon."]
    pub kernel: DagKernel<'a>,
}

#[doc = "A typed SPSC FIFO. Each firing transfers consecutive ABI words starting at the specified ports. Multiple FIFOs can broadcast the same result."]
#[derive(Clone, Copy, Debug)]
pub struct DagEdge<'a> {
    #[doc = "Unique channel identifier."]
    pub id: &'a str,
    #[doc = "Producer region name."]
    pub from: &'a str,
    #[doc = "Consumer region name."]
    pub to: &'a str,
    #[doc = "First LLVM result index."]
    pub source_port: usize,
    #[doc = "First LLVM argument index, or zero for a commit sink."]
    pub sink_port: usize,
    #[doc = "Wire, hybrid bond, SerDes or WDM."]
    pub link: LinkKind,
    #[doc = "FIFO depth in words."]
    pub capacity: usize,
    #[doc = "Words sent per producer firing."]
    pub produce_rate: usize,
    #[doc = "Words removed per consumer firing."]
    pub consume_rate: usize,
    #[doc = "Authorize irreversible consumption at a commit sink only."]
    pub commit_horizon: bool,
}

#[doc = "A connected acyclic batch. External words follow node, firing and ABI order."]
#[derive(Clone, Debug)]
pub struct DagPipelineSpec<'a> {
    #[doc = "Regions in stable ID order."]
    pub nodes: Vec<DagNode<'a>>,
    #[doc = "Channels in stable ID order."]
    pub edges: Vec<DagEdge<'a>>,
}

#[doc = "A graph, LLVM, or differential execution refusal."]
#[derive(Debug, PartialEq, Eq)]
pub enum DagLiftError {
    #[doc = "An expansion, size, or arithmetic bound failed."]
    Limit,
    #[doc = "Invalid or repeated region or channel identifier."]
    Name(String),
    #[doc = "An endpoint does not exist."]
    MissingIsland(String),
    #[doc = "A directed cycle, including a self-loop."]
    Cycle,
    #[doc = "The batch does not form one network of at least two regions."]
    Disconnected,
    #[doc = "Zero firings or invalid token rate."]
    Rate(String),
    #[doc = "Production and consumption totals differ."]
    Balance(String),
    #[doc = "The FIFO cannot hold the required burst."]
    Capacity(String),
    #[doc = "An ABI binding is out of range, has multiple writers, or has incompatible widths."]
    Port(String),
    #[doc = "A horizon is absent, ambiguous or nonterminal."]
    Horizon(String),
    #[doc = "LLVM module or spatial gate refusal."]
    Kernel(crate::spatial::LiftError),
    #[doc = "Compilation of the canonical RV32IM kernels failed."]
    Compiler(String),
    #[doc = "Invalid external argument count or width."]
    Inputs,
    #[doc = "The scalar forward or inverse reference failed."]
    Reference(String),
    #[doc = "Law L13 or spatial execution refusal."]
    Spatial(SpatialError),
    #[doc = "The execution, inverse or commitment disagrees with the reference."]
    Mismatch,
}

impl From<SpatialError> for DagLiftError {
    fn from(error: SpatialError) -> Self {
        Self::Spatial(error)
    }
}

impl std::fmt::Display for DagLiftError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Kernel(error) => error.fmt(f),
            Self::Spatial(error) => error.fmt(f),
            other => write!(f, "spatial DAG {other:?}"),
        }
    }
}

impl std::error::Error for DagLiftError {}
