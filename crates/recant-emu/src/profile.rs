//! Deterministic reversible execution profiler for PISA-T programs.
//!
//! Executes a [`crate::machine::Machine`] forward or backward with exact
//! bit-for-bit parity against [`crate::step::run`], recording step totals, an
//! opcode-class histogram, bounded top-K PC and procedure hotspots, memory and
//! stack high-water marks, and forward-vs-reverse symmetry checks.

use std::collections::BTreeMap;

use crate::asm_operand::Labels;
use crate::isa::Instr;
use crate::machine::{Dir, Res, Trap};
use crate::step::DEFAULT_STEPS;

pub use crate::profile_exec::{profile_program, profile_run};
pub use crate::profile_symmetry::{profile_program_round_trip, profile_round_trip};

/// Coarse opcode class for profiling histograms.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(usize)]
pub enum OpcodeClass {
    /// `ADD`, `SUB`, `NEG`, `ADDI`, `MAC`.
    Arith = 0,
    /// `XOR`, `XORI`, `ANDX`, `ORX`, `SLLX`, `SRLX`, `ROTL`, `ROTR`, `SLTUX`.
    BitwiseXor = 1,
    /// `SWAP`, `CSWAP`.
    Swap = 2,
    /// `BNZ`, `CBNZ`, `BGTZ`, `CBGTZ`, `BRA`, `CBRA`.
    BranchControl = 3,
    /// `EXCH`, `MXOR`.
    Memory = 4,
    /// `SWAPBR` (reversible procedure call, entry, exit, and return transfers).
    CallUncall = 5,
    /// `PARK`, `WAKE`, `PARKZ`, `WAKEZ`.
    ParkWake = 6,
    /// `BURN`.
    Burn = 7,
    /// `IN_EXCH`, `OUT_COMMIT`.
    Io = 8,
    /// `HALT` and illegal words.
    Other = 9,
}

impl OpcodeClass {
    /// All opcode classes in canonical output order.
    pub const ALL: [OpcodeClass; 10] = [
        OpcodeClass::Arith,
        OpcodeClass::BitwiseXor,
        OpcodeClass::Swap,
        OpcodeClass::BranchControl,
        OpcodeClass::Memory,
        OpcodeClass::CallUncall,
        OpcodeClass::ParkWake,
        OpcodeClass::Burn,
        OpcodeClass::Io,
        OpcodeClass::Other,
    ];

    /// Classify a decoded PISA-T instruction.
    pub const fn of(instr: Instr) -> OpcodeClass {
        match instr {
            Instr::Add { .. }
            | Instr::Sub { .. }
            | Instr::Neg { .. }
            | Instr::Addi { .. }
            | Instr::Mac { .. } => OpcodeClass::Arith,
            Instr::Xor { .. }
            | Instr::Xori { .. }
            | Instr::Andx { .. }
            | Instr::Orx { .. }
            | Instr::Sllx { .. }
            | Instr::Srlx { .. }
            | Instr::Rotl { .. }
            | Instr::Rotr { .. }
            | Instr::Sltux { .. } => OpcodeClass::BitwiseXor,
            Instr::Swap { .. } | Instr::Cswap { .. } => OpcodeClass::Swap,
            Instr::Bnz { .. }
            | Instr::Cbnz { .. }
            | Instr::Bgtz { .. }
            | Instr::Cbgtz { .. }
            | Instr::Bra { .. }
            | Instr::Cbra { .. } => OpcodeClass::BranchControl,
            Instr::Exch { .. } | Instr::Mxor { .. } => OpcodeClass::Memory,
            Instr::Swapbr { .. } => OpcodeClass::CallUncall,
            Instr::Park { .. } | Instr::Wake { .. } | Instr::Parkz { .. } | Instr::Wakez { .. } => {
                OpcodeClass::ParkWake
            }
            Instr::Burn { .. } => OpcodeClass::Burn,
            Instr::In { .. } | Instr::Out { .. } => OpcodeClass::Io,
            Instr::Halt | Instr::Illegal => OpcodeClass::Other,
        }
    }

    /// Canonical snake_case name of this opcode class.
    pub const fn name(self) -> &'static str {
        match self {
            OpcodeClass::Arith => "arith",
            OpcodeClass::BitwiseXor => "bitwise_xor",
            OpcodeClass::Swap => "swap",
            OpcodeClass::BranchControl => "branch_control",
            OpcodeClass::Memory => "memory",
            OpcodeClass::CallUncall => "call_uncall",
            OpcodeClass::ParkWake => "park_wake",
            OpcodeClass::Burn => "burn",
            OpcodeClass::Io => "io",
            OpcodeClass::Other => "other",
        }
    }
}

/// Counts of completed instructions by [`OpcodeClass`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OpcodeHistogram {
    counts: [u64; OpcodeClass::ALL.len()],
}

impl OpcodeHistogram {
    /// Increment the count for `class`.
    pub fn record(&mut self, class: OpcodeClass) {
        self.counts[class as usize] += 1;
    }

    /// Completed instruction count for `class`.
    pub const fn get(&self, class: OpcodeClass) -> u64 {
        self.counts[class as usize]
    }

    /// Sum of completed instructions across all opcode classes.
    pub fn total(&self) -> u64 {
        self.counts.iter().copied().sum()
    }

    /// Iterate over `(class, count)` pairs in canonical order.
    pub fn entries(&self) -> impl Iterator<Item = (OpcodeClass, u64)> + '_ {
        OpcodeClass::ALL
            .into_iter()
            .map(|c| (c, self.counts[c as usize]))
    }

    /// Finite percentage share (`0.0..=100.0`) of `class` within this histogram.
    pub fn share_pct(&self, class: OpcodeClass) -> f64 {
        pct_of(self.get(class), self.total())
    }
}

/// A half-open PC range `[start_pc, end_pc)` belonging to a named procedure.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProcSpan {
    /// Procedure or region name.
    pub name: String,
    /// Inclusive starting program counter.
    pub start_pc: u32,
    /// Exclusive ending program counter.
    pub end_pc: u32,
}

impl ProcSpan {
    /// Construct a new procedure span covering `[start_pc, end_pc)`.
    pub fn new(name: impl Into<String>, start_pc: u32, end_pc: u32) -> ProcSpan {
        ProcSpan {
            name: name.into(),
            start_pc,
            end_pc,
        }
    }

    /// Whether `pc` falls inside `[start_pc, end_pc)`.
    pub const fn contains(&self, pc: u32) -> bool {
        pc >= self.start_pc && pc < self.end_pc
    }
}

/// Derive sorted, non-overlapping procedure spans from assembled labels.
pub fn proc_spans_from_labels(labels: &Labels, prog_len: usize) -> Vec<ProcSpan> {
    let prog_end = u32::try_from(prog_len).unwrap_or(u32::MAX);
    if prog_end == 0 {
        return Vec::new();
    }
    let mut starts: BTreeMap<u32, String> = BTreeMap::new();
    starts.insert(0, "main".to_string());
    for (label, &pc) in labels {
        if pc < prog_end
            && let Some(prefix) = label.strip_suffix("_entry")
            && !prefix.is_empty()
        {
            starts.entry(pc).or_insert_with(|| prefix.to_string());
        }
    }
    let ordered: Vec<(u32, String)> = starts.into_iter().collect();
    let mut spans = Vec::with_capacity(ordered.len());
    for (idx, (start_pc, name)) in ordered.iter().enumerate() {
        let end_pc = ordered
            .get(idx + 1)
            .map_or(prog_end, |(next_start, _)| *next_start);
        if *start_pc < end_pc {
            spans.push(ProcSpan {
                name: name.clone(),
                start_pc: *start_pc,
                end_pc,
            });
        }
    }
    spans
}

/// Configuration for [`profile_run`] and [`profile_round_trip`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileConfig {
    /// Maximum number of attempted steps.
    pub step_limit: u64,
    /// Maximum number of hot PCs retained in the report.
    pub top_k_pcs: usize,
    /// Maximum number of hot procedures retained in the report.
    pub top_k_procs: usize,
    /// Optional procedure spans for per-procedure aggregation.
    /// Non-overlapping spans use binary search; overlapping spans fall back
    /// deterministically to the first sorted span covering a PC.
    pub proc_spans: Vec<ProcSpan>,
    /// Optional stack base address for relative stack depth reporting.
    pub stack_base: Option<u32>,
}

impl Default for ProfileConfig {
    fn default() -> ProfileConfig {
        ProfileConfig {
            step_limit: DEFAULT_STEPS,
            top_k_pcs: 20,
            top_k_procs: 20,
            proc_spans: Vec::new(),
            stack_base: None,
        }
    }
}

impl ProfileConfig {
    /// Set the attempted step limit.
    pub fn with_step_limit(mut self, step_limit: u64) -> ProfileConfig {
        self.step_limit = step_limit;
        self
    }

    /// Set the maximum number of hot PCs retained in the report.
    pub fn with_top_k_pcs(mut self, top_k_pcs: usize) -> ProfileConfig {
        self.top_k_pcs = top_k_pcs;
        self
    }

    /// Set the maximum number of hot procedures retained in the report.
    pub fn with_top_k_procs(mut self, top_k_procs: usize) -> ProfileConfig {
        self.top_k_procs = top_k_procs;
        self
    }

    /// Attach explicit procedure PC spans.
    pub fn with_proc_spans(mut self, proc_spans: Vec<ProcSpan>) -> ProfileConfig {
        self.proc_spans = proc_spans;
        self
    }

    /// Derive procedure spans from assembled labels.
    pub fn with_labels(mut self, labels: &Labels, prog_len: usize) -> ProfileConfig {
        self.proc_spans = proc_spans_from_labels(labels, prog_len);
        self
    }

    /// Set the stack base used to compute `stack_depth_high_water`.
    pub fn with_stack_base(mut self, stack_base: u32) -> ProfileConfig {
        self.stack_base = Some(stack_base);
        self
    }
}

/// One hot program counter entry in a [`ProfileReport`].
#[derive(Clone, Debug, PartialEq)]
pub struct HotPc {
    /// Program counter index.
    pub pc: u32,
    /// Completed executions at this PC.
    pub count: u64,
    /// Finite percentage of total completed steps.
    pub share_pct: f64,
    /// Opcode class of the instruction at this PC.
    pub opcode_class: OpcodeClass,
    /// Disassembled instruction text.
    pub disasm: String,
    /// Enclosing procedure name when spans are provided.
    pub proc_name: Option<String>,
}

/// Per-procedure execution summary in a [`ProfileReport`].
#[derive(Clone, Debug, PartialEq)]
pub struct HotProc {
    /// Procedure name.
    pub name: String,
    /// Inclusive start PC.
    pub start_pc: u32,
    /// Exclusive end PC.
    pub end_pc: u32,
    /// Total completed steps inside `[start_pc, end_pc)`.
    pub steps: u64,
    /// Finite percentage of total completed steps.
    pub share_pct: f64,
    /// Number of distinct executed PCs inside `[start_pc, end_pc)`.
    pub unique_pcs_executed: usize,
}

/// Memory access and stack high-water summary of a profiled run.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MemoryProfile {
    /// Total completed memory accesses (`exch_count + mxor_count`).
    pub total_accesses: u64,
    /// Completed `EXCH` instructions.
    pub exch_count: u64,
    /// Completed `MXOR` instructions.
    pub mxor_count: u64,
    /// Distinct data words accessed by `EXCH` or `MXOR`.
    pub touched_words: usize,
    /// Distinct data words whose value changed via `EXCH`.
    pub written_words: usize,
    /// Highest data-memory word index accessed during execution.
    pub max_address_accessed: Option<u32>,
    /// Highest `r30` stack pointer value observed during execution.
    pub stack_high_water: u32,
    /// Highest `r30` depth above `ProfileConfig::stack_base` (or `0`).
    pub stack_depth_high_water: u32,
    /// Data memory capacity in 32-bit words.
    pub mem_capacity_words: usize,
}

/// Deterministic execution profile of a single forward or backward run.
#[derive(Clone, Debug, PartialEq)]
pub struct ProfileReport {
    /// Direction executed.
    pub dir: Dir,
    /// Completed non-trapping steps.
    pub total_steps: u64,
    /// Attempted steps (matches [`crate::step::run_counted`] and `Unit::Emu`).
    pub attempted_steps: u64,
    /// Trap that ended execution, or `None` if `step_limit` was reached.
    pub stop_trap: Option<Trap>,
    /// Final PC after execution.
    pub final_pc: u32,
    /// Final BR after execution.
    pub final_br: u32,
    /// Maximum number of simultaneously parked registers observed.
    pub peak_parked: usize,
    /// Number of parked registers in the final state.
    pub final_parked: usize,
    /// Program length in 32-bit instruction words.
    pub program_words: usize,
    /// Distinct PCs that completed at least one step.
    pub unique_pcs_executed: usize,
    /// Whether `hot_pcs` was truncated to `ProfileConfig::top_k_pcs`.
    pub hot_pcs_truncated: bool,
    /// Whether `hot_procs` was truncated to `ProfileConfig::top_k_procs`.
    pub hot_procs_truncated: bool,
    /// Completed-step opcode-class histogram.
    pub histogram: OpcodeHistogram,
    /// Memory and stack high-water profile.
    pub memory: MemoryProfile,
    /// Top-K hot PCs ordered by count descending, then PC ascending.
    pub hot_pcs: Vec<HotPc>,
    /// Top-K hot procedures ordered by steps descending, then start PC ascending.
    pub hot_procs: Vec<HotProc>,
}

/// Result of profiling one execution: the exact emulator [`Res`] plus its [`ProfileReport`].
#[derive(Clone, Debug, PartialEq)]
pub struct ProfileRun {
    /// Exact emulator result (identical to [`crate::step::run`]).
    pub result: Res,
    /// Deterministic execution profile report.
    pub report: ProfileReport,
}

/// One detected discrepancy in a forward-vs-reverse symmetry check.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SymmetryMismatch {
    /// Short machine-readable mismatch category.
    pub kind: String,
    /// Human-readable description of the mismatch.
    pub detail: String,
}

/// Forward-vs-reverse execution and state-restoration symmetry report.
#[derive(Clone, Debug, PartialEq)]
pub struct ProfileSymmetryReport {
    /// Profile of the initial-direction run.
    pub forward: ProfileReport,
    /// Profile of the reversed run starting from the final forward state.
    pub backward: ProfileReport,
    /// Whether completed step counts matched exactly.
    pub steps_symmetric: bool,
    /// Whether opcode-class histograms matched exactly.
    pub histogram_symmetric: bool,
    /// Whether bounded hot-PC rankings and counts matched exactly.
    pub hot_pcs_symmetric: bool,
    /// Whether all register words were restored bit-for-bit.
    pub regs_restored: bool,
    /// Whether all data-memory words were restored bit-for-bit.
    pub mem_restored: bool,
    /// Whether all park flags were restored bit-for-bit.
    pub park_restored: bool,
    /// Whether `pc` and `br` returned to their initial values.
    pub pc_br_restored: bool,
    /// Overall verdict: true iff clean reversible termination and every check passed.
    pub symmetric: bool,
    /// Detailed list of mismatches (empty when `symmetric` is true).
    pub mismatches: Vec<SymmetryMismatch>,
}

pub(crate) fn pct_of(part: u64, total: u64) -> f64 {
    if total == 0 {
        return 0.0;
    }
    let val = (part as f64) * 100.0 / (total as f64);
    if val.is_finite() { val } else { 0.0 }
}
