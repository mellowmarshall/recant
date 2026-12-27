//! Edition 2028 finite spatial networks on one synchronized arbitration clock.
//!
//! Reset samples the initial dual-rail words and empties all bridges. Each
//! subsequent rising edge advances one 2LAL stage or retires an instruction.
//! Direction is sampled at instruction boundaries. The external horizon
//! samples the indicated FIFO output before the commit edge. Only reset
//! releases the sticky reversal lock. Physical estimates are uncalibrated.

mod cells;
mod lint;
mod lower;
mod report;
mod sim;
mod spice;
mod spice_lint;
mod tb;
mod verilog;

use crate::adiabatic::{AdiabaticError, AdiabaticNetlist};
use crate::spatial_bridge::BridgeSpec;
use recant_mir::spatial::{ChannelId, ChannelSpec, RegionId, RegionSpec, SpatialError};
use std::collections::BTreeMap;

pub use lower::compile;
pub use report::{ClusterReport, Resources};
pub use sim::{ClusterSim, FaultSite};

/// Rejected source, execution, or structural artifact.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpatialClusterError {
    /// L13 validation or execution guard.
    Mir(SpatialError),
    /// No instructions to execute.
    Empty,
    /// The requested module suffix is not a simple identifier.
    Name,
    /// Only the forward trace is accepted as input.
    ReverseOp,
    /// Bridge configuration or ring violation.
    Bridge(&'static str),
    /// The circuit exceeds the expansion budget.
    Limit,
    /// Gate lowering or dual-rail evaluation failed.
    Gate(AdiabaticError),
    /// A spacer or short was observed on an active port.
    Rail(FaultSite, bool, bool),
    /// The specified fault site does not exist or is vacant.
    Inactive,
    /// External delivery has already occurred.
    Locked(ChannelId),
    /// The emitted circuit violates its structural contract.
    Structure(String),
}

impl std::fmt::Display for SpatialClusterError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "spatial cluster {self:?}")
    }
}

impl std::error::Error for SpatialClusterError {}

use SpatialClusterError as Error;
type Result<T> = std::result::Result<T, Error>;

/// Validated, statically arbitrated circuit shared by the two emitters and simulator.
#[derive(Debug)]
pub struct SpatialCluster {
    name: String,
    islands: BTreeMap<RegionId, RegionSpec>,
    links: BTreeMap<ChannelId, Link>,
    steps: Vec<Step>,
}

#[derive(Debug)]
struct Link {
    channel: ChannelSpec,
    spec: BridgeSpec,
}

#[derive(Debug)]
struct Step {
    owner: RegionId,
    forward: Action,
    backward: Option<Action>,
}

#[derive(Debug)]
enum Action {
    Compute {
        regs: Vec<usize>,
        net: Box<AdiabaticNetlist>,
    },
    Move {
        channel: ChannelId,
        slot: usize,
        reg: Option<usize>,
        port: Port,
    },
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
enum Port {
    Send,
    Recv,
    Unsend,
    Unrecv,
    Commit,
}

impl Port {
    fn pushes(self) -> bool {
        matches!(self, Self::Send | Self::Unrecv)
    }

    fn name(self) -> &'static str {
        match self {
            Self::Send => "send",
            Self::Recv => "recv",
            Self::Unsend => "unsend",
            Self::Unrecv => "unrecv",
            Self::Commit => "commit",
        }
    }
}

impl SpatialCluster {
    /// Top-level identifier shared by the two formats.
    pub fn module_name(&self) -> String {
        format!("recant_spatial_cluster_{}", self.name)
    }

    /// Number of arbitration edges from reset release through final retirement.
    pub fn forward_cycles(&self) -> usize {
        self.steps.iter().map(|s| s.forward.depth() + 1).sum()
    }

    fn actions(&self) -> impl Iterator<Item = (RegionId, String, &Action)> {
        self.steps.iter().enumerate().flat_map(|(i, s)| {
            std::iter::once((s.owner, format!("f{i}"), &s.forward)).chain(
                s.backward
                    .iter()
                    .map(move |a| (s.owner, format!("b{i}"), a)),
            )
        })
    }
}

impl Action {
    fn depth(&self) -> usize {
        match self {
            Self::Compute { net, .. } => net.metrics.stage_depth,
            Self::Move { .. } => 0,
        }
    }
}

fn reg_name(id: RegionId, reg: usize) -> String {
    format!("r{}_w{reg}", id.0)
}

#[cfg(test)]
mod tests;
