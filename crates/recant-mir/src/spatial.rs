#![doc = "Finite Law L13 networks of reversible word machines with bounded SPSC channels."]

pub mod cost;
pub mod exec;
mod render;
mod schedule;
pub mod wf;

use crate::ir::Dir;
use crate::target::TargetArch;
pub use exec::{
    Execution, SchedulePolicy, SpatialState, exec_backward, exec_forward,
    verify_schedule_invariance,
};
pub use wf::SpatialError;

/// A region key, independent of declaration order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RegionId(pub u32);

/// A FIFO key, independent of declaration order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ChannelId(pub u32);

/// Physical implementation of a channel.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LinkKind {
    /// Parallel synchronous wires.
    SyncWire,
    /// Face-to-face die connection.
    HybridBond,
    /// Electrical serial link.
    SerDes,
    /// Wavelength division multiplexed optical bus.
    OpticalWdm,
}

impl LinkKind {
    /// Canonical report order.
    pub const ALL: [Self; 4] = [
        Self::SyncWire,
        Self::HybridBond,
        Self::SerDes,
        Self::OpticalWdm,
    ];

    /// Canonical command-line and report spelling.
    pub const fn name(self) -> &'static str {
        match self {
            Self::SyncWire => "wire",
            Self::HybridBond => "hybrid_bond",
            Self::SerDes => "serdes",
            Self::OpticalWdm => "wdm",
        }
    }

    /// Parse a canonical link key.
    pub fn parse(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|link| link.name() == key)
    }
}

/// An independently clocked register file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RegionSpec {
    /// Stable identity.
    pub id: RegionId,
    /// Unique region name.
    pub name: String,
    /// MIR execution profile.
    pub arch: TargetArch,
    /// Positive interval between clock edges.
    pub clock_period_ps: u64,
    /// Number of addressable 32-bit words.
    pub local_words: usize,
}

/// A single producer and a single consumer share this bounded FIFO.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChannelSpec {
    /// Stable identity.
    pub id: ChannelId,
    /// Unique channel name.
    pub name: String,
    /// Physical width in 1..=64. MIR words zero-extend and must fit narrower links.
    pub word_bits: u16,
    /// Maximum number of resident words.
    pub capacity: usize,
    /// Sole sender.
    pub src: RegionId,
    /// Sole receiver and possible commitment point.
    pub dst: RegionId,
    /// Physical cost profile.
    pub link: LinkKind,
}

/// Hardware declarations shared by both directions of a program.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SpatialTopology {
    /// Independently clocked regions.
    pub regions: Vec<RegionSpec>,
    /// Directed links.
    pub channels: Vec<ChannelSpec>,
}

/// One atomic step. Register indices always refer to the executing region.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChannelOp {
    /// Move a word to the FIFO tail.
    Send {
        /// Output FIFO.
        channel: ChannelId,
        /// Source to clear.
        reg: usize,
    },
    /// Move the FIFO head into a zero register.
    Recv {
        /// Input FIFO.
        channel: ChannelId,
        /// Destination.
        reg: usize,
    },
    /// Recover the most recent send from the tail.
    Unsend {
        /// Output FIFO.
        channel: ChannelId,
        /// Zero destination.
        reg: usize,
    },
    /// Return a received word to the head.
    Unrecv {
        /// Input FIFO.
        channel: ChannelId,
        /// Source to clear.
        reg: usize,
    },
    /// Consume the head at an irreversible external horizon.
    Commit {
        /// Input FIFO.
        channel: ChannelId,
    },
    /// Add modulo 2^32.
    AddImm {
        /// Updated register.
        reg: usize,
        /// Addend.
        imm: u32,
    },
    /// XOR a distinct source into the destination.
    XorReg {
        /// Updated register.
        dst: usize,
        /// Preserved operand.
        src: usize,
    },
    /// Exchange two words.
    SwapReg {
        /// First operand.
        a: usize,
        /// Second operand.
        b: usize,
    },
    /// Rotate a word left modulo 32.
    RotlImm {
        /// Updated register.
        reg: usize,
        /// Rotation distance.
        bits: u32,
    },
}

impl ChannelOp {
    /// Invert one reversible step. A commitment has no inverse.
    pub fn invert(self) -> Result<Self, SpatialError> {
        use ChannelOp::*;
        Ok(match self {
            Send { channel, reg } => Unsend { channel, reg },
            Recv { channel, reg } => Unrecv { channel, reg },
            Unsend { channel, reg } => Send { channel, reg },
            Unrecv { channel, reg } => Recv { channel, reg },
            Commit { channel } => return Err(SpatialError::IrreversibleCommit(channel)),
            AddImm { reg, imm } => AddImm {
                reg,
                imm: imm.wrapping_neg(),
            },
            RotlImm { reg, bits } => RotlImm {
                reg,
                bits: bits.wrapping_neg(),
            },
            XorReg { .. } | SwapReg { .. } => self,
        })
    }

    fn channel(self) -> Option<ChannelId> {
        use ChannelOp::*;
        match self {
            Send { channel, .. }
            | Recv { channel, .. }
            | Unsend { channel, .. }
            | Unrecv { channel, .. }
            | Commit { channel } => Some(channel),
            _ => None,
        }
    }

    fn direction(self) -> Dir {
        match self {
            Self::Unsend { .. } | Self::Unrecv { .. } => Dir::Backward,
            _ => Dir::Forward,
        }
    }

    fn pushes(self) -> bool {
        matches!(self, Self::Send { .. } | Self::Unrecv { .. })
    }
}

/// One finite trace in program order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RegionProgram {
    /// Owner of every register referenced by this trace.
    pub region: RegionId,
    /// Explicit permission to commit a word outside the reversible state.
    pub allows_horizon: bool,
    /// Ordered instructions.
    pub ops: Vec<ChannelOp>,
}

/// A closed network with exactly one trace per region.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SpatialProgram {
    /// Physical network.
    pub topology: SpatialTopology,
    /// Traces in scheduler tie-breaking order.
    pub regions: Vec<RegionProgram>,
}

impl SpatialProgram {
    /// Reverse every trace. Horizon permission enables forward commitment only.
    pub fn invert(&self) -> Result<Self, SpatialError> {
        wf::check(self)?;
        let mut inverse = self.clone();
        for body in &mut inverse.regions {
            body.ops.reverse();
            for op in &mut body.ops {
                *op = op.invert()?;
            }
        }
        Ok(inverse)
    }
}
