//! Safe reversible backend peephole pass for adjacent self-canceling pairs.
//!
//! Eliminates strictly provable self-canceling reversible instruction pairs
//! inside straight-line basic blocks while preserving exact PISA-T forward and
//! backward semantics, trap priority, park-flag semantics, and `recant-emu`
//! lockstep parity.

use crate::Compiled;
use crate::metrics::ModuleMetrics;
use recant_emu::asm::Program;

pub use crate::peephole_ops::optimize_ops;
pub use crate::peephole_pass::{
    optimize_asm, optimize_asm_with, optimize_compiled, optimize_compiled_with,
};
pub use crate::peephole_rules::cancels_pair;

/// Category of an eliminated reversible self-canceling pair.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(usize)]
pub enum CancelKind {
    /// Identical `EXCH d, [a]; EXCH d, [a]` with proven in-bounds address.
    Exch = 0,
    /// Identical `MXOR d, [a]; MXOR d, [a]` with proven in-bounds address.
    Mxor = 1,
    /// Identical `XOR d, s; XOR d, s`.
    Xor = 2,
    /// Identical `XORI d, k; XORI d, k`.
    Xori = 3,
    /// Inverse `ADD d, s; SUB d, s` or `SUB d, s; ADD d, s`.
    AddSub = 4,
    /// Inverse `ADDI d, k; ADDI d, -k` (including `ADDI d, 0; ADDI d, 0`).
    Addi = 5,
    /// Identical `NEG d; NEG d`.
    Neg = 6,
    /// Inverse `ROTL d, k; ROTR d, k` (or matching modular rotation sum `0 mod 32`).
    Rotate = 7,
    /// Self-inverse `SWAP a, b; SWAP a, b` (or commuted operands).
    Swap = 8,
    /// Self-inverse `CSWAP c, a, b; CSWAP c, a, b` (or commuted swapped pair).
    Cswap = 9,
    /// Self-inverse `ANDX` or `ORX` with matching operands.
    Bitwise = 10,
    /// Self-inverse `SLLX` or `SRLX` with matching operands.
    Shift = 11,
    /// Self-inverse `SLTUX` with matching operands.
    Compare = 12,
}

impl CancelKind {
    /// All cancellation categories in canonical output order.
    pub const ALL: [CancelKind; 13] = [
        CancelKind::Exch,
        CancelKind::Mxor,
        CancelKind::Xor,
        CancelKind::Xori,
        CancelKind::AddSub,
        CancelKind::Addi,
        CancelKind::Neg,
        CancelKind::Rotate,
        CancelKind::Swap,
        CancelKind::Cswap,
        CancelKind::Bitwise,
        CancelKind::Shift,
        CancelKind::Compare,
    ];

    /// Canonical snake_case label for this cancellation category.
    pub const fn name(self) -> &'static str {
        match self {
            CancelKind::Exch => "exch",
            CancelKind::Mxor => "mxor",
            CancelKind::Xor => "xor",
            CancelKind::Xori => "xori",
            CancelKind::AddSub => "add_sub",
            CancelKind::Addi => "addi",
            CancelKind::Neg => "neg",
            CancelKind::Rotate => "rotate",
            CancelKind::Swap => "swap",
            CancelKind::Cswap => "cswap",
            CancelKind::Bitwise => "bitwise",
            CancelKind::Shift => "shift",
            CancelKind::Compare => "compare",
        }
    }
}

/// Configuration for the reversible PISA-T peephole pass.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PeepholeConfig {
    /// In [`optimize_compiled_with`], allow folding across unreferenced
    /// non-control-flow statement labels inside a single basic block.
    /// Control-flow labels, branch targets, block headers, procedure entries,
    /// exits, call sites, and trap-stub/assert steps always remain barriers.
    pub fold_across_step_labels: bool,
    /// Maximum intervening independent trap-free register-only instructions
    /// searched inside a straight-line basic block (`0` means strictly adjacent
    /// stack cancellation only).
    pub max_window: usize,
    /// Maximum fixpoint cancellation passes.
    pub max_passes: usize,
}

impl Default for PeepholeConfig {
    fn default() -> PeepholeConfig {
        PeepholeConfig {
            fold_across_step_labels: true,
            max_window: 4,
            max_passes: 4,
        }
    }
}

/// Before/after instruction and spill delta produced by the peephole pass.
#[derive(Clone, Debug, PartialEq)]
pub struct PeepholeDelta {
    /// Instruction count before optimization.
    pub instructions_before: usize,
    /// Instruction count after optimization.
    pub instructions_after: usize,
    /// Total instructions removed (`instructions_before - instructions_after`).
    pub instructions_removed: usize,
    /// Total self-canceling pairs eliminated.
    pub pairs_removed: usize,
    /// Spill `EXCH` instructions before optimization.
    pub spill_exch_before: usize,
    /// Spill `EXCH` instructions after optimization.
    pub spill_exch_after: usize,
    /// Spill `EXCH` instructions removed.
    pub spill_exch_removed: usize,
    /// Spill address setup `XORI r29` instructions before optimization.
    pub spill_addr_before: usize,
    /// Spill address setup `XORI r29` instructions after optimization.
    pub spill_addr_after: usize,
    /// Spill address setup `XORI r29` instructions removed.
    pub spill_addr_removed: usize,
    /// Code size saved in bytes (`instructions_removed * 4`).
    pub code_bytes_saved: usize,
    /// Finite percentage instruction reduction (`0.0..=100.0`).
    pub reduction_pct: f64,
    by_kind: [usize; CancelKind::ALL.len()],
}

impl PeepholeDelta {
    pub(crate) fn from_counts(
        instructions_before: usize,
        instructions_after: usize,
        spill_exch: (usize, usize),
        spill_addr: (usize, usize),
        by_kind: [usize; CancelKind::ALL.len()],
    ) -> PeepholeDelta {
        let instructions_removed = instructions_before.saturating_sub(instructions_after);
        let pairs_removed: usize = by_kind.iter().copied().sum();
        let reduction_pct = if instructions_before == 0 {
            0.0
        } else {
            let pct = (instructions_removed as f64) * 100.0 / (instructions_before as f64);
            if pct.is_finite() { pct } else { 0.0 }
        };
        PeepholeDelta {
            instructions_before,
            instructions_after,
            instructions_removed,
            pairs_removed,
            spill_exch_before: spill_exch.0,
            spill_exch_after: spill_exch.1,
            spill_exch_removed: spill_exch.0.saturating_sub(spill_exch.1),
            spill_addr_before: spill_addr.0,
            spill_addr_after: spill_addr.1,
            spill_addr_removed: spill_addr.0.saturating_sub(spill_addr.1),
            code_bytes_saved: instructions_removed.saturating_mul(4),
            reduction_pct,
            by_kind,
        }
    }

    /// Number of pairs eliminated in category `kind`.
    pub const fn removed_of(&self, kind: CancelKind) -> usize {
        self.by_kind[kind as usize]
    }

    /// Iterate over `(kind, pairs_removed)` in canonical order.
    pub fn by_kind(&self) -> impl Iterator<Item = (CancelKind, usize)> + '_ {
        CancelKind::ALL
            .into_iter()
            .map(|k| (k, self.by_kind[k as usize]))
    }
}

/// Result of running the reversible peephole pass on a [`Compiled`] program.
#[derive(Clone, Debug)]
pub struct PeepholeCompiled {
    /// Optimized compiled program with reassembled `asm`/`program` and remapped
    /// `blocks`. Pre-peephole `steps` metadata is retained while guarded memory
    /// and `assert-zero` steps stay protected at their step labels so runtime
    /// stop checks (`stubs`, `assert_traps`, `core_stop`) remain exact;
    /// structural SMT proof checking should target the unoptimized `compile()`
    /// output.
    pub compiled: Compiled,
    /// Backend telemetry before peephole optimization.
    pub before: ModuleMetrics,
    /// Backend telemetry after peephole optimization.
    pub after: ModuleMetrics,
    /// Instruction and spill savings summary.
    pub delta: PeepholeDelta,
}

/// Result of running the reversible peephole pass on raw PISA-T assembly.
#[derive(Clone, Debug)]
pub struct PeepholeAsm {
    /// Optimized assembly text.
    pub asm: String,
    /// Reassembled [`Program`].
    pub program: Program,
    /// Instruction savings summary.
    pub delta: PeepholeDelta,
}
