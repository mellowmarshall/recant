#![doc = "Static charge-lifecycle, park-soundness, burn-classification, and inversion audit certificates for R-MIR modules."]

mod analyze;
mod format;
mod inventory;
mod verify;

use crate::interp::{Site, Stop};
use crate::ir::Module;
use recant_ast::diag::Code;

#[doc = "Canonical schema identifier for R-MIR charge-lifecycle and inversion audit certificates."]
pub const CHARGE_AUDIT_SCHEMA: &str = "recant.mir.charge_audit.v1";

#[doc = "Top-level static charge-lifecycle classification of an audited R-MIR module."]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChargeClassification {
    #[doc = "Well-formed, park-sound, involutive, and completely free of `burn` or `unburn` sites."]
    ZeroBurn,
    #[doc = "Well-formed, park-sound, involutive, with one or more `burn` sites bounded statically by `cost::infer`."]
    BoundedBurn,
    #[doc = "Failed well-formedness, park-flag soundness, involution, or static burn boundedness."]
    ChargeFault,
}

impl ChargeClassification {
    #[doc = "Canonical identifier string of this classification."]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ZeroBurn => "ZeroBurn",
            Self::BoundedBurn => "BoundedBurn",
            Self::ChargeFault => "ChargeFault",
        }
    }
}

#[doc = "Kind of inventoried charge-lifecycle site in an R-MIR block."]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChargeSiteKind {
    #[doc = "Peak-charge park (`park`)."]
    Park,
    #[doc = "NullZero park (`parkz`)."]
    ParkZero,
    #[doc = "Peak-charge wake (`wake`)."]
    Wake,
    #[doc = "NullZero wake (`wakez`)."]
    WakeZero,
    #[doc = "Irreversible 32-bit erasure horizon (`burn`)."]
    Burn,
    #[doc = "Inverse erasure horizon marker (`unburn`)."]
    Unburn,
}

impl ChargeSiteKind {
    #[doc = "Canonical R-MIR keyword of this site kind."]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Park => "park",
            Self::ParkZero => "parkz",
            Self::Wake => "wake",
            Self::WakeZero => "wakez",
            Self::Burn => "burn",
            Self::Unburn => "unburn",
        }
    }

    #[doc = "Broad lifecycle group (`park`, `wake`, or `burn`)."]
    pub const fn group(self) -> &'static str {
        match self {
            Self::Park | Self::ParkZero => "park",
            Self::Wake | Self::WakeZero => "wake",
            Self::Burn | Self::Unburn => "burn",
        }
    }

    #[doc = "Return true for `park` or `parkz`."]
    pub const fn is_park(self) -> bool {
        matches!(self, Self::Park | Self::ParkZero)
    }

    #[doc = "Return true for `wake` or `wakez`."]
    pub const fn is_wake(self) -> bool {
        matches!(self, Self::Wake | Self::WakeZero)
    }

    #[doc = "Return true for `burn` or `unburn`."]
    pub const fn is_burn(self) -> bool {
        matches!(self, Self::Burn | Self::Unburn)
    }
}

#[doc = "One statically inventoried `park`, `wake`, or `burn` instruction site."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChargeSite {
    #[doc = "Procedure table index (`None` for `main`)."]
    pub proc_index: Option<usize>,
    #[doc = "Procedure name."]
    pub proc_name: String,
    #[doc = "Basic-block index inside the procedure."]
    pub block: usize,
    #[doc = "Zero-based instruction index within the block."]
    pub instr_index: usize,
    #[doc = "Site instruction kind."]
    pub kind: ChargeSiteKind,
    #[doc = "Resolved store variable slot index when statically determinable."]
    pub slot: Option<usize>,
    #[doc = "Resolved store variable name when statically determinable."]
    pub var_name: Option<String>,
    #[doc = "Consumed SSA value identifier."]
    pub src_value: u32,
    #[doc = "Defined SSA value identifier."]
    pub dst_value: u32,
    #[doc = "Canonical printed R-MIR instruction text."]
    pub instruction: String,
}

#[doc = "Structured well-formedness violation recorded without panicking."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WfViolation {
    #[doc = "Procedure name."]
    pub proc: String,
    #[doc = "Block index when localized to one block."]
    pub block: Option<usize>,
    #[doc = "Diagnostic message."]
    pub message: String,
}

#[doc = "Structured park-flag or shared-borrow violation from `park::check`."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParkViolation {
    #[doc = "Structured `recant_ast::diag::Code` (`R-CHG` family)."]
    pub code: Code,
    #[doc = "Diagnostic code identifier (for example `R-CHG-001`)."]
    pub code_id: String,
    #[doc = "Diagnostic code kebab-case name (for example `park-parked`)."]
    pub code_name: String,
    #[doc = "Procedure table index (`None` for `main`)."]
    pub proc_index: Option<usize>,
    #[doc = "Procedure name."]
    pub proc_name: String,
    #[doc = "Exact R-MIR site of the violation."]
    pub site: Site,
    #[doc = "Human-readable explanation."]
    pub message: String,
}

#[doc = "Per-variable static park-flag contract for one procedure in both call directions."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VarChargeRule {
    #[doc = "Store variable slot index."]
    pub slot: usize,
    #[doc = "Store variable name."]
    pub var_name: String,
    #[doc = "Required entry charge state for `call`."]
    pub call_need: String,
    #[doc = "Guaranteed exit charge state for `call`."]
    pub call_gives: String,
    #[doc = "Required entry charge state for `uncall`."]
    pub uncall_need: String,
    #[doc = "Guaranteed exit charge state for `uncall`."]
    pub uncall_gives: String,
    #[doc = "Whether this variable is declared read-only borrowed by the procedure."]
    pub borrowed: bool,
}

#[doc = "Per-procedure static charge-lifecycle, SSA cleanliness, and burn summary."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProcChargeSummary {
    #[doc = "Procedure table index (`None` for `main`)."]
    pub proc_index: Option<usize>,
    #[doc = "Procedure name."]
    pub name: String,
    #[doc = "Total SSA values defined in the procedure (0 when malformed)."]
    pub ssa_value_count: usize,
    #[doc = "SSA values verified `Live` on definition and `Clean` on single consumption via `charge::Lifetime`."]
    pub clean_exit_values: usize,
    #[doc = "True when every SSA value in the procedure transitions cleanly from `Live` to `Clean`."]
    pub all_values_clean: bool,
    #[doc = "Whether the procedure's park-flag summary settled in `park::summaries`."]
    pub summary_settled: bool,
    #[doc = "Static reversible instruction count in this procedure."]
    pub reversible_ops: u64,
    #[doc = "Static `burn`/`unburn` instruction count in this procedure."]
    pub burn_ops: u64,
    #[doc = "Static `park`/`parkz` instruction count in this procedure."]
    pub park_ops: u64,
    #[doc = "Static `wake`/`wakez` instruction count in this procedure."]
    pub wake_ops: u64,
    #[doc = "Static I/O horizon instruction count in this procedure."]
    pub io_ops: u64,
    #[doc = "Worst-case dynamic burned 32-bit words from `cost::infer` when bounded."]
    pub worst_case_burn_words: Option<u64>,
    #[doc = "Reason why dynamic burn count could not be bounded, if applicable."]
    pub burn_unbounded_reason: Option<String>,
    #[doc = "Per-variable static charge rules in store order."]
    pub var_rules: Vec<VarChargeRule>,
}

#[doc = "Module-wide reversible-versus-burn operation counts and exact ratios."]
#[derive(Clone, Debug, PartialEq)]
pub struct OpRatioSummary {
    #[doc = "Static reversible data ops (`Update` + `Swap`)."]
    pub reversible_data_ops: u64,
    #[doc = "Static memory ops (`EXCH` + `MXOR`)."]
    pub memory_ops: u64,
    #[doc = "Static `call` and `uncall` instructions."]
    pub call_ops: u64,
    #[doc = "Static `park`, `parkz`, `wake`, and `wakez` instructions."]
    pub park_wake_ops: u64,
    #[doc = "Total static reversible instructions (`data + memory + call + park_wake`)."]
    pub reversible_ops: u64,
    #[doc = "Total static irreversible erasure instructions (`burn + unburn`)."]
    pub burn_ops: u64,
    #[doc = "Static erased bits (`burn_ops * 32`)."]
    pub erased_bits: u64,
    #[doc = "Static I/O horizon instructions."]
    pub io_ops: u64,
    #[doc = "Total static instructions across the module (`reversible + burn + io`)."]
    pub total_ops: u64,
    #[doc = "Share of non-I/O instructions that are reversible (`1.0` when there are no non-I/O ops)."]
    pub reversible_fraction: f64,
    #[doc = "Share of non-I/O instructions that are burns (`0.0` when there are no non-I/O ops)."]
    pub burn_fraction: f64,
    #[doc = "Ratio `reversible_ops / burn_ops`, or `None` (JSON `null`) when `burn_ops == 0`."]
    pub reversible_to_burn_ratio: Option<f64>,
    #[doc = "Worst-case dynamic burned 32-bit words for `main` from `cost::infer` when bounded."]
    pub worst_case_burn_words: Option<u64>,
    #[doc = "Worst-case dynamic erased bits for `main` (`worst_case_burn_words * 32`) when bounded."]
    pub worst_case_erased_bits: Option<u64>,
}

#[doc = "Structural involution verification (`invert(invert(m)) == m`) and inverse check summary."]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvolutionCheck {
    #[doc = "Exact IR equality `invert::module(&invert::module(m)) == *m`."]
    pub module_ir_equal: bool,
    #[doc = "Exact canonical printed R-MIR equality `print(invert(invert(m))) == print(m)`."]
    pub module_text_equal: bool,
    #[doc = "Exact IR equality `invert::proc(&invert::proc(p)) == *p` for every table procedure."]
    pub all_procs_ir_equal: bool,
    #[doc = "Whether `invert::module(m)` passes `wf::check`."]
    pub inverse_wf_valid: bool,
    #[doc = "Whether `invert::module(m)` passes both `wf::check` and `park::check`."]
    pub inverse_park_valid: bool,
    #[doc = "True iff `module_ir_equal && module_text_equal && all_procs_ir_equal`."]
    pub holds: bool,
}

#[doc = "Configuration for an optional bounded forward+reverse `interp` roundtrip parity check."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoundtripConfig {
    #[doc = "Initial flat store words (store variables in order, followed by optional data memory)."]
    pub initial_store: Vec<u32>,
    #[doc = "Hard instruction/block-end step, fuel, and loop-budget limit for `interp::run_bounded`."]
    pub step_limit: u32,
}

impl RoundtripConfig {
    #[doc = "Construct a roundtrip check configuration with an initial flat store and step limit."]
    pub fn new(initial_store: impl Into<Vec<u32>>, step_limit: u32) -> Self {
        Self {
            initial_store: initial_store.into(),
            step_limit,
        }
    }
}

#[doc = "Typed outcome of the optional bounded forward+reverse `interp` roundtrip check."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RoundtripOutcome {
    #[doc = "Forward, backward, and forward-on-`invert(m)` all completed and restored the exact initial store."]
    Matched,
    #[doc = "Forward execution stopped before completion."]
    ForwardStopped {
        #[doc = "Interpreter stop code encountered during forward execution."]
        stop: Stop,
    },
    #[doc = "Forward execution succeeded, then reverse execution stopped (for example `SHorizon` at `unburn`)."]
    BackwardStopped {
        #[doc = "Stop code from backward execution of the original module."]
        stop: Stop,
        #[doc = "Stop code from forward execution of `invert::module(m)`, when checked."]
        inverse_stop: Option<Stop>,
    },
    #[doc = "Reverse execution completed but failed to restore the exact initial state."]
    Mismatch {
        #[doc = "Initial flat words supplied to the roundtrip check."]
        expected: Vec<u32>,
        #[doc = "Flat words produced by backward execution of the module."]
        actual: Vec<u32>,
        #[doc = "Flat words produced by forward execution of `invert::module(m)`, when available."]
        inverse_actual: Option<Vec<u32>>,
    },
    #[doc = "The supplied initial store contained fewer words than the module's declared variables."]
    InvalidStoreWidth {
        #[doc = "Minimum required words (`m.vars.len()`)."]
        expected_min: usize,
        #[doc = "Number of words supplied."]
        provided: usize,
    },
    #[doc = "Skipped because the module failed `wf::check`."]
    SkippedMalformed,
    #[doc = "Inverse module `invert::module(m)` failed `wf::check`, so inverse parity could not be verified."]
    InverseMalformed,
}

impl RoundtripOutcome {
    #[doc = "Canonical snake_case status tag of this roundtrip outcome."]
    pub const fn kind_str(&self) -> &'static str {
        match self {
            Self::Matched => "matched",
            Self::ForwardStopped { .. } => "forward_stopped",
            Self::BackwardStopped { .. } => "backward_stopped",
            Self::Mismatch { .. } => "mismatch",
            Self::InvalidStoreWidth { .. } => "invalid_store_width",
            Self::SkippedMalformed => "skipped_malformed",
            Self::InverseMalformed => "inverse_malformed",
        }
    }
}

#[doc = "Detailed result of the optional bounded forward+reverse `interp` roundtrip parity check."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoundtripCheck {
    #[doc = "Initial flat store words supplied."]
    pub initial_store: Vec<u32>,
    #[doc = "Step limit passed to `interp::run_bounded`."]
    pub step_limit: u32,
    #[doc = "Steps executed during the forward pass."]
    pub forward_steps: u64,
    #[doc = "Steps executed during the backward pass on the original module."]
    pub backward_steps: u64,
    #[doc = "Steps executed during the forward pass on `invert::module(m)`."]
    pub inverse_module_steps: u64,
    #[doc = "Flat words observed after the forward pass when it completed."]
    pub forward_result: Option<Vec<u32>>,
    #[doc = "Typed roundtrip outcome."]
    pub outcome: RoundtripOutcome,
    #[doc = "True iff `outcome == RoundtripOutcome::Matched`."]
    pub parity_verified: bool,
}

#[doc = "Complete deterministic static charge-lifecycle and inversion audit certificate for an R-MIR module."]
#[derive(Clone, Debug, PartialEq)]
pub struct ChargeAudit {
    #[doc = "Canonical audit certificate schema identifier."]
    pub schema: &'static str,
    #[doc = "Module or kernel label."]
    pub module_name: String,
    #[doc = "Number of declared store variables."]
    pub var_count: usize,
    #[doc = "Total procedures in the module (table plus `main`)."]
    pub proc_count: usize,
    #[doc = "Module charge classification (`ZeroBurn`, `BoundedBurn`, or `ChargeFault`)."]
    pub classification: ChargeClassification,
    #[doc = "Human-readable justification for `classification`."]
    pub classification_reason: String,
    #[doc = "Whether `wf::check` succeeded."]
    pub wf_valid: bool,
    #[doc = "Whether `park::check` succeeded (false whenever `wf_valid` is false)."]
    pub park_valid: bool,
    #[doc = "Structured well-formedness violations."]
    pub wf_violations: Vec<WfViolation>,
    #[doc = "Structured park-flag and borrow violations."]
    pub park_violations: Vec<ParkViolation>,
    #[doc = "Every `park`, `parkz`, `wake`, `wakez`, `burn`, and `unburn` site in deterministic module order."]
    pub sites: Vec<ChargeSite>,
    #[doc = "Module-wide reversible-versus-burn operation counts and ratios."]
    pub op_ratios: OpRatioSummary,
    #[doc = "Per-procedure charge summaries in procedure-table order."]
    pub procs: Vec<ProcChargeSummary>,
    #[doc = "Charge summary of `main`."]
    pub main: ProcChargeSummary,
    #[doc = "Structural involution check (`invert(invert(m)) == m`) and inverse soundness."]
    pub involution: InvolutionCheck,
    #[doc = "Optional bounded forward+reverse `interp` roundtrip parity check."]
    pub roundtrip: Option<RoundtripCheck>,
}

impl ChargeAudit {
    #[doc = "Return true when the module is well-formed, park-sound, involutive, and not `ChargeFault`."]
    pub fn is_sound(&self) -> bool {
        self.classification != ChargeClassification::ChargeFault
    }

    #[doc = "Iterate over all inventoried `park` and `parkz` sites."]
    pub fn park_sites(&self) -> impl Iterator<Item = &ChargeSite> {
        self.sites.iter().filter(|s| s.kind.is_park())
    }

    #[doc = "Iterate over all inventoried `wake` and `wakez` sites."]
    pub fn wake_sites(&self) -> impl Iterator<Item = &ChargeSite> {
        self.sites.iter().filter(|s| s.kind.is_wake())
    }

    #[doc = "Iterate over all inventoried `burn` and `unburn` sites."]
    pub fn burn_sites(&self) -> impl Iterator<Item = &ChargeSite> {
        self.sites.iter().filter(|s| s.kind.is_burn())
    }

    #[doc = "Serialize this audit certificate as canonical RFC 8259 JSON."]
    pub fn to_json(&self) -> String {
        format::render_json(self)
    }

    #[doc = "Render this audit certificate as deterministic GitHub-Flavored Markdown."]
    pub fn to_markdown(&self) -> String {
        format::render_markdown(self)
    }
}

#[doc = "Audit `m` statically for well-formedness, park soundness, charge lifecycle, burn bounds, and involution."]
pub fn audit(m: &Module) -> ChargeAudit {
    audit_named(m.main.name.clone(), m)
}

#[doc = "Audit `m` statically with an explicit module label."]
pub fn audit_named(name: impl Into<String>, m: &Module) -> ChargeAudit {
    analyze::run_audit(name.into(), m, None)
}

#[doc = "Audit `m` statically and run an additional bounded forward+reverse `interp` roundtrip parity check."]
pub fn audit_with_roundtrip(
    name: impl Into<String>,
    m: &Module,
    cfg: &RoundtripConfig,
) -> ChargeAudit {
    analyze::run_audit(name.into(), m, Some(cfg))
}
