#![doc = "Independently clocked PISA-T machines connected by bounded reversible SPSC rings.
Each island executes a finite action list. Only a channel commit can cross the
irreversible horizon. The inverse needs segment lengths, never saved register
values, memory snapshots, or the original global issue order."]

mod channel;
mod exec;
mod profile;
mod report;
mod topology;

pub use channel::ChannelState;
pub(crate) use exec::Scheduler;
pub use exec::{ClusterState, SchedulePolicy, SpatialCluster, exec_backward, exec_forward};
pub use profile::{ClusterProfile, IslandProfile, LinkProfile};
pub use topology::{ClusterError, validate_cluster};

use crate::asm::Program;
use crate::machine::{Dir, Machine};
use crate::profile::{ProcSpan, ProfileConfig};
use crate::profile_arch::ArchKind;
use crate::profile_stack::program_config;

/// Stable island key, independent of declaration order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct IslandId(pub u32);

/// Stable channel key, independent of declaration order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ChannelId(pub u32);

/// Spatial target names. Both adiabatic targets use the emulator's 2LAL table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProfileArch {
    /// PISA-T instruction count.
    Pisa,
    /// Two-level adiabatic logic.
    TwoLal,
    /// Split-level adiabatic logic.
    S2Lal,
    /// Eight-phase resonant clock.
    Rtwo,
    /// Optical MZI mesh.
    Optical,
}

impl ProfileArch {
    /// Name used in spatial reports.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Pisa => "pisa",
            Self::TwoLal => "2lal",
            Self::S2Lal => "s2lal",
            Self::Rtwo => "rtwo",
            Self::Optical => "optical",
        }
    }

    /// `[I]` UNCALIBRATED per-opcode model used by the stack profiler.
    pub const fn model(self) -> ArchKind {
        match self {
            Self::Pisa => ArchKind::PisaT,
            Self::TwoLal | Self::S2Lal => ArchKind::Adiabatic2Lal,
            Self::Rtwo => ArchKind::Rtwo8Phase,
            Self::Optical => ArchKind::OpticalMzi,
        }
    }
}

/// Physical implementation of one directed channel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClusterLinkKind {
    /// Synchronous parallel wires.
    SyncWire,
    /// Face-to-face hybrid bond.
    HybridBond,
    /// Electrical serial link.
    SerDes,
    /// Wavelength division multiplexed optical link.
    OpticalWdm,
}

impl ClusterLinkKind {
    /// Name used in spatial reports.
    pub const fn name(self) -> &'static str {
        match self {
            Self::SyncWire => "wire",
            Self::HybridBond => "hybrid_bond",
            Self::SerDes => "serdes",
            Self::OpticalWdm => "wdm",
        }
    }
}

/// One action in island program order. Transport moves a live word, including zero.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IslandAction {
    /// Require exactly this many completed instructions, trapping on early HALT.
    RunPisa {
        /// Number of forward steps.
        steps: u64,
    },
    /// Require HALT within [`crate::step::DEFAULT_STEPS`] attempts.
    RunUntilHalt,
    /// Stop at HALT or at the segment limit, whichever comes first.
    RunPisaSegment {
        /// Maximum attempted steps.
        max_steps: u64,
    },
    /// Move a register to the tail.
    Send {
        /// Output channel.
        channel: ChannelId,
        /// Source to clear.
        reg: usize,
    },
    /// Move the head into a zero register.
    Recv {
        /// Input channel.
        channel: ChannelId,
        /// Destination.
        reg: usize,
    },
    /// Move the head into the channel's irreversible receipt log.
    Commit {
        /// Input channel.
        channel: ChannelId,
    },
}

impl IslandAction {
    pub(crate) fn channel(self) -> Option<ChannelId> {
        match self {
            Self::Send { channel, .. } | Self::Recv { channel, .. } | Self::Commit { channel } => {
                Some(channel)
            }
            _ => None,
        }
    }
}

/// One clock domain and its initial PISA-T image.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IslandSpec {
    /// Stable identity.
    pub id: IslandId,
    /// Unique island name.
    pub name: String,
    /// Analytical target.
    pub arch: ProfileArch,
    /// Positive local edge interval.
    pub clock_period_ps: u64,
    /// Encoded PISA-T instructions.
    pub program: Vec<u32>,
    /// Initial register file, including the hardwired zero.
    pub initial_regs: Vec<u32>,
    /// Initial data memory.
    pub initial_mem: Vec<u32>,
    /// Initial park flags.
    pub initial_park: Vec<u32>,
    /// Entry program counter.
    pub initial_pc: u32,
    /// Entry branch register.
    pub initial_br: u32,
    /// Procedure ranges for completed instruction attribution.
    pub procedures: Vec<ProcSpan>,
    /// Explicit channel commit permission.
    pub allows_horizon: bool,
    /// Actions in local issue order.
    pub actions: Vec<IslandAction>,
}

impl IslandSpec {
    /// Import an assembled, forward image with closed I/O and no commit permission.
    pub fn from_program(
        id: IslandId,
        name: impl Into<String>,
        arch: ProfileArch,
        clock_period_ps: u64,
        program: Program,
        actions: Vec<IslandAction>,
    ) -> Result<Self, ClusterError> {
        let procedures = program_config(&program, &ProfileConfig::default()).proc_spans;
        let m = program.machine;
        if m.dir != Dir::Forward || !m.input.is_empty() || !m.output.is_empty() {
            return Err(ClusterError::InvalidImage(id));
        }
        Ok(Self {
            id,
            name: name.into(),
            arch,
            clock_period_ps,
            program: m.prog.to_vec(),
            initial_regs: m.regs,
            initial_mem: m.mem,
            initial_park: m.park,
            initial_pc: m.pc,
            initial_br: m.br,
            procedures,
            allows_horizon: false,
            actions,
        })
    }

    /// Full starting machine, also useful for checking restoration.
    pub fn machine(&self) -> Machine {
        Machine {
            pc: self.initial_pc,
            br: self.initial_br,
            regs: self.initial_regs.clone(),
            mem: self.initial_mem.clone(),
            park: self.initial_park.clone(),
            ..Machine::new(self.program.clone(), 0, 0)
        }
    }
}

/// A bounded, single-producer, single-consumer word stream.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClusterChannelSpec {
    /// Stable identity.
    pub id: ChannelId,
    /// Unique channel name.
    pub name: String,
    /// Number of slots, at least one.
    pub capacity: usize,
    /// Payload width in 1..=32.
    pub word_bits: u8,
    /// Sole producer.
    pub src: IslandId,
    /// Sole consumer.
    pub dst: IslandId,
    /// Physical link.
    pub link: ClusterLinkKind,
}

/// A closed network with one finite action list per island.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SpatialClusterSpec {
    /// Declaration order breaks scheduling ties.
    pub islands: Vec<IslandSpec>,
    /// Initially empty channels.
    pub channels: Vec<ClusterChannelSpec>,
}
