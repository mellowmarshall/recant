use std::collections::{BTreeMap, BTreeSet};

use recant_emu::isa::Instr;
use recant_emu::machine::Trap;
use recant_spice::tank_schema::PHASES;

use super::SchedulePolicy;

/// Physical endpoint. All four use the same Recant-Core compute reference.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArchDomain {
    /// Two-level adiabatic logic.
    Lal2,
    /// Static two-level adiabatic logic.
    S2lal,
    /// Rotary traveling-wave clock.
    Rtwo,
    /// Optical interface.
    Optical,
}

impl ArchDomain {
    /// Stable report spelling.
    pub fn name(self) -> &'static str {
        match self {
            Self::Lal2 => "2lal",
            Self::S2lal => "s2lal",
            Self::Rtwo => "rtwo",
            Self::Optical => "optical",
        }
    }
}

/// Transmission medium.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BridgeLinkKind {
    /// Parallel electrical wires.
    SyncWire,
    /// Bonded electrical interface.
    HybridBond,
    /// Serial electrical transceivers.
    SerDes,
    /// Optical wavelength multiplexing.
    OpticalWdm,
}

/// A FIFO with one source and one destination.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BridgeSpec {
    /// Stable channel identifier.
    pub id: u32,
    /// Unique bridge name.
    pub name: String,
    /// Maximum number of resident words.
    pub capacity: usize,
    /// Physical bits per word, 1 through 32.
    pub word_bits: u8,
    /// Sole producer.
    pub src: u32,
    /// Sole consumer.
    pub dst: u32,
    /// Physical cost profile.
    pub link: BridgeLinkKind,
}

/// One action on a drained island.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IslandOp {
    /// Execute the body to its HALT fence. A missing final HALT is implicit.
    RunPipeline {
        /// Reversible PISA-T instructions, with branches local to this segment.
        instructions: Vec<Instr>,
    },
    /// Move a register to the tail.
    Send {
        /// Output bridge.
        channel: u32,
        /// Source register to clear.
        reg: usize,
    },
    /// Move the head into a zero register.
    Recv {
        /// Input bridge.
        channel: u32,
        /// Destination register.
        reg: usize,
    },
    /// Consume the head irreversibly.
    Commit {
        /// Input bridge.
        channel: u32,
    },
}

impl IslandOp {
    pub(super) fn channel(&self) -> Option<u32> {
        match *self {
            Self::RunPipeline { .. } => None,
            Self::Send { channel, .. } | Self::Recv { channel, .. } | Self::Commit { channel } => {
                Some(channel)
            }
        }
    }

    pub(super) fn pushes(&self, back: bool) -> bool {
        matches!(self, Self::Send { .. }) != back
    }
}

/// One Recant-Core barrel and its ordered trace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CoreIslandSpec {
    /// Stable island identifier.
    pub id: u32,
    /// Unique island name.
    pub name: String,
    /// Endpoint domain for conversion accounting.
    pub arch_domain: ArchDomain,
    /// Phase shift in the eight-tick resonant clock.
    pub phase_offset_ticks: u8,
    /// Enable checked two-wide issue.
    pub dual_issue: bool,
    /// Actions in forward order.
    pub program: Vec<IslandOp>,
    /// Initial register file. Register zero must be zero.
    pub initial_regs: [u32; 32],
    /// Initial data bank.
    pub initial_mem: Vec<u32>,
    /// Explicit permission for a forward commitment.
    pub allows_horizon: bool,
}

/// A closed finite network, initially empty.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SpatialCoreTopology {
    /// Islands in scheduling tie-break order.
    pub islands: Vec<CoreIslandSpec>,
    /// Bridges with arbitrary, possibly sparse identifiers.
    pub bridges: Vec<BridgeSpec>,
}

/// Validation, execution and verification failures.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SpatialError {
    /// No islands declared.
    EmptyTopology,
    /// Duplicate island identifier.
    DuplicateIsland(u32),
    /// Duplicate bridge identifier.
    DuplicateBridge(u32),
    /// Empty or repeated label within one namespace.
    InvalidName(String),
    /// Undeclared endpoint.
    UnknownIsland(u32),
    /// Undeclared channel.
    UnknownChannel(u32),
    /// Bridge to the same island.
    SelfLoop(u32),
    /// Bridge has no slots.
    ZeroCapacity(u32),
    /// Bridge width is outside the architectural word.
    InvalidWidth(u32),
    /// Island phase is outside the clock.
    InvalidPhase(u32),
    /// Invalid register on this island.
    InvalidRegister(u32, usize),
    /// Only a live register may cross a bridge.
    ParkedRegister(u32, usize),
    /// Wrong endpoint for the action.
    WrongEndpoint(u32, u32),
    /// Commitment without explicit permission.
    HorizonRequired(u32),
    /// Backward execution cannot cross this bridge's commitment.
    IrreversibleCommit(u32),
    /// Malformed, out-of-bounds or irreversible segment.
    InvalidSegment(u32),
    /// Unexpected PISA-T stop on an island.
    Trap(u32, Trap),
    /// Unfinished traces with no token or credit ready.
    Deadlock,
    /// A completed trace left a word on this bridge.
    ResidualWords(u32),
    /// A pop would overwrite a live word.
    NonZeroTarget(u32, usize),
    /// A push would lose bits.
    WordTooWide(u32, u32),
    /// Core invariant, reference or ledger error.
    Model(String),
    /// Policy changed an execution result.
    ScheduleMismatch(SchedulePolicy),
    /// An inverse failed to restore the initial state of an island.
    Restoration(u32),
}

impl std::fmt::Display for SpatialError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "spatial cluster {self:?}")
    }
}

impl std::error::Error for SpatialError {}

impl From<String> for SpatialError {
    fn from(value: String) -> Self {
        Self::Model(value)
    }
}

impl SpatialCoreTopology {
    /// Check structure and instructions. Data, credit and live-word checks run dynamically.
    pub fn validate(&self) -> Result<(), SpatialError> {
        use IslandOp::*;
        use SpatialError::*;
        if self.islands.is_empty() {
            return Err(EmptyTopology);
        }
        let mut ids = BTreeSet::new();
        let mut names = BTreeSet::new();
        for island in &self.islands {
            if !ids.insert(island.id) {
                return Err(DuplicateIsland(island.id));
            }
            if island.name.trim().is_empty() || !names.insert(&island.name) {
                return Err(InvalidName(island.name.clone()));
            }
            if island.phase_offset_ticks as usize >= PHASES {
                return Err(InvalidPhase(island.id));
            }
            if island.initial_regs[0] != 0 {
                return Err(InvalidRegister(island.id, 0));
            }
        }
        names.clear();
        let mut channels = BTreeMap::new();
        for b in &self.bridges {
            if channels.insert(b.id, b).is_some() {
                return Err(DuplicateBridge(b.id));
            }
            if b.name.trim().is_empty() || !names.insert(&b.name) {
                return Err(InvalidName(b.name.clone()));
            }
            for id in [b.src, b.dst] {
                if !ids.contains(&id) {
                    return Err(UnknownIsland(id));
                }
            }
            if b.src == b.dst {
                return Err(SelfLoop(b.id));
            }
            if b.capacity == 0 {
                return Err(ZeroCapacity(b.id));
            }
            if !(1..=32).contains(&b.word_bits) {
                return Err(InvalidWidth(b.id));
            }
        }
        for i in &self.islands {
            let mut words = 0_u64;
            for op in &i.program {
                if let RunPipeline { instructions } = op {
                    let body = instructions
                        .strip_suffix(&[Instr::Halt])
                        .unwrap_or(instructions);
                    words += body.len() as u64 + 1;
                    if body.is_empty()
                        || words > u32::MAX as u64
                        || body
                            .iter()
                            .any(|x| x.is_horizon() || matches!(x, Instr::Halt | Instr::Illegal))
                    {
                        return Err(InvalidSegment(i.id));
                    }
                    continue;
                }
                let id = op.channel().unwrap();
                let b = channels.get(&id).ok_or(UnknownChannel(id))?;
                let owner = if matches!(op, Send { .. }) {
                    b.src
                } else {
                    b.dst
                };
                if i.id != owner {
                    return Err(WrongEndpoint(i.id, id));
                }
                match *op {
                    Send { reg, .. } | Recv { reg, .. } if !(1..32).contains(&reg) => {
                        return Err(InvalidRegister(i.id, reg));
                    }
                    Commit { .. } if !i.allows_horizon => return Err(HorizonRequired(id)),
                    _ => {}
                }
            }
        }
        Ok(())
    }
}
