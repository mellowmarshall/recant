//! Lockstep and endpoint architectural trace-diff types for PISA-T programs.
//!
//! Compares two executions (such as baseline vs optimized assembly,
//! `PerAccess` vs `SharedPerProc` bounds guards, or the fast bytecode VM vs
//! reference `step::step`) in either:
//! - **Lockstep mode** ([`diff_lockstep`]): executes both machines cycle by
//!   cycle and pinpoints the exact first diverging cycle, PC, register index,
//!   memory address, park flag, I/O stream, or trap.
//! - **Endpoint mode** ([`diff_endpoints`]): runs both programs to completion
//!   or step limit, compares final architectural registers, memory, park flags,
//!   I/O, and traps, and optionally verifies exact reverse round-trip restoration.

use crate::machine::{Dir, Trap};
use crate::step::DEFAULT_STEPS;

pub use crate::trace_diff_exec::{
    diff_endpoints, diff_endpoints_programs, diff_fast_vs_reference, diff_lockstep,
    diff_lockstep_programs,
};

/// Canonical JSON schema version emitted by [`TraceDiffReport::to_json`].
pub const TRACE_DIFF_SCHEMA_VERSION: &str = "1.0.0";

/// Default cap on reported per-snapshot [`DiffField`] entries.
pub const DEFAULT_DIFF_MAX_FIELDS: usize = 32;

/// Comparison mode recorded in a [`TraceDiffReport`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TraceDiffMode {
    /// Cycle-by-cycle lockstep comparison of full machine trajectories.
    Lockstep,
    /// Endpoint architectural equivalence plus optional reverse round-trip.
    Endpoints,
}

impl TraceDiffMode {
    /// Canonical lowercase mode identifier.
    pub const fn name(self) -> &'static str {
        match self {
            TraceDiffMode::Lockstep => "lockstep",
            TraceDiffMode::Endpoints => "endpoints",
        }
    }
}

/// Configuration for [`diff_lockstep`], [`diff_endpoints`], and [`diff_fast_vs_reference`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TraceDiffConfig {
    /// Maximum number of forward steps per side.
    pub step_limit: u64,
    /// In endpoint mode, verify that reversing from each side's final state
    /// restores its initial state bit-for-bit.
    pub check_reverse_roundtrip: bool,
    /// Optional data-memory prefix length compared in endpoint mode (`None` = all).
    pub arch_mem_len: Option<usize>,
    /// Optional register indices compared in endpoint mode (`None` = all).
    pub arch_regs: Option<Vec<usize>>,
    /// Whether endpoint mode also requires matching final `pc` and `br`.
    pub compare_pc_br: bool,
    /// Maximum number of differing fields retained in a single snapshot diff.
    pub max_fields: usize,
    /// Human-readable label for the left (baseline) execution.
    pub left_label: String,
    /// Human-readable label for the right (candidate) execution.
    pub right_label: String,
}

impl Default for TraceDiffConfig {
    fn default() -> TraceDiffConfig {
        TraceDiffConfig {
            step_limit: DEFAULT_STEPS,
            check_reverse_roundtrip: true,
            arch_mem_len: None,
            arch_regs: None,
            compare_pc_br: false,
            max_fields: DEFAULT_DIFF_MAX_FIELDS,
            left_label: "baseline".to_string(),
            right_label: "candidate".to_string(),
        }
    }
}

impl TraceDiffConfig {
    /// Set the forward step limit for both sides.
    pub fn with_step_limit(mut self, step_limit: u64) -> TraceDiffConfig {
        self.step_limit = step_limit;
        self
    }

    /// Enable or disable reverse round-trip verification in endpoint mode.
    pub fn with_reverse_roundtrip(mut self, enabled: bool) -> TraceDiffConfig {
        self.check_reverse_roundtrip = enabled;
        self
    }

    /// Restrict endpoint memory comparison to `0..arch_mem_len`.
    pub fn with_arch_mem_len(mut self, arch_mem_len: usize) -> TraceDiffConfig {
        self.arch_mem_len = Some(arch_mem_len);
        self
    }

    /// Restrict endpoint register and park-flag comparison to `arch_regs`.
    pub fn with_arch_regs(mut self, arch_regs: Vec<usize>) -> TraceDiffConfig {
        self.arch_regs = Some(arch_regs);
        self
    }

    /// Require exact final `pc` and `br` equality in endpoint mode.
    pub fn with_compare_pc_br(mut self, compare: bool) -> TraceDiffConfig {
        self.compare_pc_br = compare;
        self
    }

    /// Set the maximum number of field diffs retained per snapshot.
    pub fn with_max_fields(mut self, max_fields: usize) -> TraceDiffConfig {
        self.max_fields = max_fields.max(1);
        self
    }

    /// Set display labels for the left and right traces.
    pub fn with_labels(
        mut self,
        left: impl Into<String>,
        right: impl Into<String>,
    ) -> TraceDiffConfig {
        self.left_label = left.into();
        self.right_label = right.into();
        self
    }
}

/// One pinpointed field-level discrepancy between two machine states.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DiffField {
    /// Different stopping traps (`None` means running / step limit).
    Trap {
        /// Left trap.
        left: Option<Trap>,
        /// Right trap.
        right: Option<Trap>,
    },
    /// Different program counters.
    Pc {
        /// Left PC.
        left: u32,
        /// Right PC.
        right: u32,
    },
    /// Different branch registers.
    Br {
        /// Left BR.
        left: u32,
        /// Right BR.
        right: u32,
    },
    /// Different execution directions.
    Dir {
        /// Left direction.
        left: Dir,
        /// Right direction.
        right: Dir,
    },
    /// Register file lengths differ.
    RegLen {
        /// Left register count.
        left: usize,
        /// Right register count.
        right: usize,
    },
    /// Register `index` holds different values.
    Reg {
        /// Register index (`0..32`).
        index: usize,
        /// Left register word.
        left: u32,
        /// Right register word.
        right: u32,
    },
    /// Park-flag array lengths differ.
    ParkLen {
        /// Left park-flag count.
        left: usize,
        /// Right park-flag count.
        right: usize,
    },
    /// Park flag of register `index` differs.
    Park {
        /// Register index.
        index: usize,
        /// Left park flag.
        left: u32,
        /// Right park flag.
        right: u32,
    },
    /// Data-memory lengths differ.
    MemLen {
        /// Left memory capacity in words.
        left: usize,
        /// Right memory capacity in words.
        right: usize,
    },
    /// Data-memory word at `addr` differs.
    Mem {
        /// Word address.
        addr: usize,
        /// Left memory word.
        left: u32,
        /// Right memory word.
        right: u32,
    },
    /// Remaining input stream differs.
    Input {
        /// Left remaining input length.
        left_len: usize,
        /// Right remaining input length.
        right_len: usize,
    },
    /// Output log differs at entry `index`.
    Output {
        /// Output word index.
        index: usize,
        /// Left output word (if present).
        left: Option<u32>,
        /// Right output word (if present).
        right: Option<u32>,
    },
}

/// Exact first diverging cycle found by [`diff_lockstep`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CycleDivergence {
    /// Cycle index at which divergence first appeared (`0` = initial state).
    pub cycle: u64,
    /// Left machine PC at `cycle`.
    pub left_pc: u32,
    /// Right machine PC at `cycle`.
    pub right_pc: u32,
    /// Pinpointed differing fields at `cycle`.
    pub fields: Vec<DiffField>,
    /// Whether additional differing fields were omitted past `max_fields`.
    pub truncated: bool,
}

/// Reverse round-trip restoration results for both sides in endpoint mode.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReverseRoundtripSummary {
    /// Whether reversing `left` restored its exact initial state.
    pub left_restored: bool,
    /// Whether reversing `right` restored its exact initial state.
    pub right_restored: bool,
    /// Unexpected trap encountered while reversing `left`, if any.
    pub left_backward_trap: Option<Trap>,
    /// Unexpected trap encountered while reversing `right`, if any.
    pub right_backward_trap: Option<Trap>,
    /// Residual differences on `left` after reversal (empty when restored).
    pub left_diffs: Vec<DiffField>,
    /// Residual differences on `right` after reversal (empty when restored).
    pub right_diffs: Vec<DiffField>,
}

/// Complete deterministic trace-diff report with JSON and Markdown renderers.
#[derive(Clone, Debug, PartialEq)]
pub struct TraceDiffReport {
    /// Canonical JSON schema version (`TRACE_DIFF_SCHEMA_VERSION`).
    pub schema_version: String,
    /// Comparison mode (`Lockstep` or `Endpoints`).
    pub mode: TraceDiffMode,
    /// Label of the left (baseline) execution.
    pub left_label: String,
    /// Label of the right (candidate) execution.
    pub right_label: String,
    /// Overall equivalence verdict.
    pub equivalent: bool,
    /// Completed steps on the left execution.
    pub left_steps: u64,
    /// Completed steps on the right execution.
    pub right_steps: u64,
    /// Signed step delta (`right_steps - left_steps`).
    pub step_delta: i128,
    /// Finite ratio `left_steps / right_steps` (`1.0` when both are 0).
    pub speedup_ratio: f64,
    /// Trap that ended the left execution, if any.
    pub left_trap: Option<Trap>,
    /// Trap that ended the right execution, if any.
    pub right_trap: Option<Trap>,
    /// Exact first divergence in lockstep mode (`None` if equivalent or endpoint mode).
    pub first_divergence: Option<CycleDivergence>,
    /// Architectural endpoint differences in endpoint mode (empty if equivalent).
    pub endpoint_diffs: Vec<DiffField>,
    /// Whether `endpoint_diffs` was truncated at `max_fields`.
    pub endpoint_diffs_truncated: bool,
    /// Optional reverse round-trip restoration summary (endpoint mode).
    pub reverse_roundtrip: Option<ReverseRoundtripSummary>,
}
