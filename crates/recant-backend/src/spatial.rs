#![doc = "Finite Law L13 networks compiled to straight-line PISA-T v0.1 programs."]

mod emit;
mod layout;
mod schedule;
mod verify;

pub(crate) use emit::Code;
use emit::Pop;
pub(crate) use layout::Ring;
pub use layout::SpatialMemoryMap;
use recant_emu::asm::AsmError;
use recant_emu::machine::Trap;
use recant_mir::spatial::{
    ChannelId, RegionId, SchedulePolicy, SpatialError, SpatialProgram, SpatialState, cost, wf,
};
pub(crate) use schedule::Issue;
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;
pub use verify::{SpatialRun, run_lowered_forward, run_lowered_roundtrip};

/// Refusals at validation, scheduling, assembly and execution boundaries.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SpatialBackendError {
    /// Invalid declarations, trace or input shape.
    Invalid(SpatialError),
    /// A cycle in the data or credit dependencies prevents progress.
    Deadlock,
    /// The word count exceeds a 32-bit memory size or the host's slice limit.
    MemoryLimit,
    /// The instruction count does not fit the assembler's program counter.
    ProgramLimit,
    /// The emulator rejected the generated source.
    Assembly(AsmError),
    /// An instruction failed canonical, reversible encoding checks.
    Encoding,
    /// A PISA-T instruction stopped before the expected final HALT.
    Trap {
        /// Instruction index.
        pc: u32,
        /// Emulator stop code.
        trap: Trap,
    },
    /// A commitment forbids reverse traversal, even with a retained receipt.
    IrreversibleCommit(ChannelId),
    /// The emulator left scratch data or failed to restore the entry image.
    MachineMismatch,
}

impl From<SpatialError> for SpatialBackendError {
    fn from(error: SpatialError) -> Self {
        match error {
            SpatialError::Deadlock => Self::Deadlock,
            other => Self::Invalid(other),
        }
    }
}

impl fmt::Display for SpatialBackendError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Invalid(e) => e.fmt(f),
            Self::Deadlock => f.write_str("spatial schedule deadlock"),
            Self::MemoryLimit => f.write_str("EXCH-RAM size exceeds the address limit"),
            Self::ProgramLimit => f.write_str("PISA-T program exceeds the PC limit"),
            Self::Assembly(e) => e.fmt(f),
            Self::Encoding => f.write_str("invalid reversible PISA-T encoding"),
            Self::Trap { pc, trap } => write!(f, "{trap} at PISA-T instruction {pc}"),
            Self::IrreversibleCommit(id) => write!(f, "cannot reverse a commit on {id:?}"),
            Self::MachineMismatch => f.write_str("unexpected PISA-T machine state"),
        }
    }
}

impl std::error::Error for SpatialBackendError {}

/// An executable image for fixed input FIFO lengths. All register and
/// payload values are runtime inputs. The policy determines issue order.
#[derive(Clone, Debug)]
pub struct LoweredSpatialPisa {
    /// Canonical assembler source, including the data memory size.
    pub asm: String,
    /// Assembled instructions, including the terminal HALT.
    pub words: Vec<u32>,
    /// Owner of each MIR operation in issue order.
    pub schedule: Vec<RegionId>,
    /// `[I] UNCALIBRATED` analytical link estimates from the MIR cost model.
    pub cost: cost::CostReport,
    memory: SpatialMemoryMap,
    program: Arc<SpatialProgram>,
    policy: SchedulePolicy,
    optimized: bool,
    /// Final heads and lengths. Law L13 balances pushes and pops per
    /// channel, so these lengths also describe the required input counts.
    rings: BTreeMap<ChannelId, Ring>,
    pops: Vec<Pop>,
}

impl LoweredSpatialPisa {
    /// Word ranges used by the image.
    pub fn memory(&self) -> &SpatialMemoryMap {
        &self.memory
    }

    /// Static instruction words, including HALT.
    pub fn instruction_count(&self) -> usize {
        self.words.len()
    }

    /// Number of scheduled MIR operations.
    pub fn schedule_len(&self) -> usize {
        self.schedule.len()
    }

    /// Borrow this exact binary when input lengths match. Otherwise resolve
    /// the new token and credit dependencies and return the specialized
    /// image. Neither scheduling nor emission inspects any payload bits.
    pub fn for_input(&self, initial: &SpatialState) -> Result<Cow<'_, Self>, SpatialBackendError> {
        if initial
            .channels
            .iter()
            .all(|(id, q)| self.rings.get(id).is_some_and(|ring| ring.len == q.len()))
        {
            self.memory.check_shape(initial)?;
            return Ok(Cow::Borrowed(self));
        }
        let declared = SpatialMemoryMap::new(&self.program)?;
        declared.check_shape(initial)?;
        Self::build(
            Arc::clone(&self.program),
            self.policy,
            self.optimized,
            declared,
            self.cost.clone(),
            |id| initial.channels[&id].len(),
        )
        .map(Cow::Owned)
    }

    fn build(
        program: Arc<SpatialProgram>,
        policy: SchedulePolicy,
        optimized: bool,
        mut memory: SpatialMemoryMap,
        cost: cost::CostReport,
        occupied: impl Fn(ChannelId) -> usize,
    ) -> Result<Self, SpatialBackendError> {
        let (order, rings) = memory.schedule(&program, policy, optimized, occupied)?;
        let image = emit::emit(&program, &memory, &rings, &order, optimized)?;
        Ok(Self {
            asm: image.asm,
            words: image.words,
            schedule: order.iter().map(|step| step.region).collect(),
            cost,
            memory,
            program,
            policy,
            optimized,
            rings,
            pops: image.pops,
        })
    }
}

/// Validate from empty FIFOs, schedule the complete finite traversal and
/// assemble its reversible PISA-T image. For resident input tokens see
/// [`LoweredSpatialPisa::for_input`]. Both execution helpers apply it.
pub fn lower_spatial_to_pisa(
    program: &SpatialProgram,
    policy: SchedulePolicy,
) -> Result<LoweredSpatialPisa, SpatialBackendError> {
    lower(program, policy, false)
}

pub(crate) fn lower(
    program: &SpatialProgram,
    policy: SchedulePolicy,
    optimized: bool,
) -> Result<LoweredSpatialPisa, SpatialBackendError> {
    wf::check(program)?;
    let memory = SpatialMemoryMap::new(program)?;
    LoweredSpatialPisa::build(
        Arc::new(program.clone()),
        policy,
        optimized,
        memory,
        cost::report(program)?,
        |_| 0,
    )
}

impl SpatialMemoryMap {
    pub(crate) fn schedule(
        &mut self,
        program: &SpatialProgram,
        policy: SchedulePolicy,
        optimized: bool,
        occupied: impl Fn(ChannelId) -> usize,
    ) -> Result<(Vec<Issue>, BTreeMap<ChannelId, Ring>), SpatialBackendError> {
        let mut rings = self
            .channels
            .keys()
            .map(|&id| {
                (
                    id,
                    Ring {
                        head: 0,
                        len: occupied(id),
                    },
                )
            })
            .collect();
        let mut order = schedule::plan(program, self, policy, &mut rings)?;
        if optimized {
            crate::spatial_opt::layout::compact(self, &rings, &order);
        }
        for step in &mut order {
            if let Some((id, _)) = step.traffic() {
                step.slot = Some(
                    rings
                        .get_mut(&id)
                        .unwrap()
                        .issue(&self.channels[&id], step.op),
                );
            }
        }
        Ok((order, rings))
    }
}
