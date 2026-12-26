#![doc = "Deterministic multi-architecture static cost projection reports for R-MIR modules."]

mod analyze;
mod breakdown;
mod format;

pub(crate) use breakdown::ModelPricing;

use crate::cost::{ProcId, Refused, Unbounded};
use crate::cost_target::Projection;
use crate::interp::Site;
use crate::ir::{Dir, Module};
use crate::target::{TargetArch, TargetCostModel};
use crate::wf::{self, Checked, WfError};

#[doc = "Canonical schema identifier for multi-architecture R-MIR cost projection reports."]
pub const COST_REPORT_SCHEMA: &str = "recant.mir.cost_report.v1";

#[doc = "Deterministic architecture ranking tie-breaker specification."]
pub const RANKING_TIE_BREAKER_RULE: &str =
    "total_cost asc, execution_cost asc, burn_penalty asc, depth asc, canonical_arch_order asc";

#[doc = "Top-level analytical provenance metadata stating that numbers are static model bounds, not measured hardware energy."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReportProvenance {
    #[doc = "Machine-readable provenance classification."]
    pub kind: &'static str,
    #[doc = "Always false: static analytical model projections are never measured silicon or photonic hardware energy."]
    pub measured_hardware_energy: bool,
    #[doc = "Human-readable provenance disclaimer."]
    pub disclaimer: &'static str,
}

impl Default for ReportProvenance {
    fn default() -> Self {
        Self {
            kind: "analytical_static_model",
            measured_hardware_energy: false,
            disclaimer: "Static analytical worst-case cost projection computed from pluggable TargetCostModel weights over R-MIR bidirectional control-flow plans; dimensionless model units, NOT measured silicon or photonic hardware energy.",
        }
    }
}

#[doc = "Analytical model provenance for one evaluated target architecture."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelProvenance {
    #[doc = "Target architecture identifier."]
    pub arch: TargetArch,
    #[doc = "Versioned analytical model profile identifier."]
    pub model_id: &'static str,
    #[doc = "Provenance classification label."]
    pub provenance_class: &'static str,
    #[doc = "Unit description emphasizing analytical unmeasured model units."]
    pub units: &'static str,
    #[doc = "Concise physical-model assumption summary."]
    pub notes: &'static str,
}

#[doc = "Worst-case count and analytical cost for one operation category."]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OpCostEntry {
    #[doc = "Worst-case dynamic operation count across forward and backward runs."]
    pub count: u64,
    #[doc = "Worst-case analytical target model cost for this category."]
    pub cost: u64,
}

#[doc = "Per-target worst-case operation breakdown across all seven R-MIR cost buckets plus I/O."]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OpBreakdown {
    #[doc = "Arithmetic, carry-propagating, bitwise-nonlinear, and shift-rotate updates."]
    pub arithmetic: OpCostEntry,
    #[doc = "Linear GF(2) XOR updates and register swaps."]
    pub xor_swap: OpCostEntry,
    #[doc = "Basic-block ends, jumps, and structured conditional branches."]
    pub control: OpCostEntry,
    #[doc = "Data-memory exchanges (`EXCH`) and XOR reads (`MXOR`)."]
    pub memory: OpCostEntry,
    #[doc = "Procedure `call` and `uncall` linkage transitions (callee bodies counted separately in total)."]
    pub call_uncall: OpCostEntry,
    #[doc = "Idle-slot `park`, `parkz`, `wake`, and `wakez` transitions priced via `ParkWeights`."]
    pub park_wake: OpCostEntry,
    #[doc = "Irreversible 32-bit `burn` and `unburn` horizon erasures."]
    pub burn: OpCostEntry,
    #[doc = "I/O horizon crossings (`in_exch`, `in_end`, `out_commit`, and inverses)."]
    pub io: OpCostEntry,
}

#[doc = "One weighted term in the symbolic cost decomposition of a target projection."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CostTerm {
    #[doc = "Operation or pressure category name."]
    pub category: &'static str,
    #[doc = "Concrete worst-case bound factor (count or active depth)."]
    pub count: u64,
    #[doc = "Symbolic unit weight formula from the target cost model."]
    pub weight_formula: String,
    #[doc = "Evaluated analytical cost contribution of this term."]
    pub cost: u64,
}

#[doc = "Symbolic and concrete analytical cost decomposition for one target projection."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SymbolicCost {
    #[doc = "Canonical symbolic-plus-concrete cost formula string."]
    pub expression: String,
    #[doc = "Individual weighted cost terms contributing to the projection."]
    pub terms: Vec<CostTerm>,
    #[doc = "Declared module store variable count used for slot-hold pressure."]
    pub var_slots: usize,
    #[doc = "Per-slot per-active-depth-step hold weight of the target model."]
    pub hold_per_slot_step: u64,
}

#[doc = "Complete analytical cost projection for one procedure under one target architecture."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArchCostProjection {
    #[doc = "Target architecture identifier."]
    pub arch: TargetArch,
    #[doc = "Explicit analytical provenance label for this model."]
    pub provenance: ModelProvenance,
    #[doc = "Exact bidirectional `cost_target::Projection` from `#2453`."]
    pub projection: Projection,
    #[doc = "Per-category worst-case operation count and cost breakdown."]
    pub breakdown: OpBreakdown,
    #[doc = "Tight bidirectional worst-case total cost (`weighted_cost` jointly with `park_wake` transitions)."]
    pub total_cost: u64,
    #[doc = "Symbolic and concrete cost formula decomposition."]
    pub symbolic: SymbolicCost,
}

#[doc = "One ranked entry in the deterministic multi-architecture comparison."]
#[derive(Clone, Debug, PartialEq)]
pub struct ArchRankEntry {
    #[doc = "1-indexed deterministic rank (`1` is lowest projected analytical cost)."]
    pub rank: usize,
    #[doc = "Ranked target architecture."]
    pub arch: TargetArch,
    #[doc = "Primary sort key: tight worst-case analytical total cost."]
    pub total_cost: u64,
    #[doc = "Weighted execution-plus-hold cost from `cost_target::Projection`."]
    pub weighted_cost: u64,
    #[doc = "Tie-breaker 1: pure execution cost."]
    pub execution_cost: u64,
    #[doc = "Tie-breaker 2: irreversible burn penalty."]
    pub burn_penalty: u64,
    #[doc = "Tie-breaker 3: active optical depth or clocked work steps."]
    pub depth: u64,
    #[doc = "Ratio `total_cost / best_total_cost`, or `None` when `best_total_cost == 0` and `total_cost > 0`."]
    pub relative_to_best: Option<f64>,
}

#[doc = "Structured refusal classification mirroring `cost::Unbounded`."]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RefusalKind {
    #[doc = "A loop without a proven counter/window bound."]
    UnboundedLoop,
    #[doc = "A mutual recursion cycle of calls across procedures."]
    MutualRecursion,
    #[doc = "A call to another procedure that has no proven worst-case bound."]
    UnboundedCallee,
    #[doc = "A self-recursive procedure refused by the recursion rule (`cost::Refused`)."]
    SelfCallRefused,
    #[doc = "A bounded procedure whose event count saturates past `u64::MAX - 1`."]
    CountOverflow,
}

impl RefusalKind {
    #[doc = "Canonical snake_case string name of this refusal kind."]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::UnboundedLoop => "unbounded_loop",
            Self::MutualRecursion => "mutual_recursion",
            Self::UnboundedCallee => "unbounded_callee",
            Self::SelfCallRefused => "self_call_refused",
            Self::CountOverflow => "count_overflow",
        }
    }
}

#[doc = "Exact blamed refusal capturing why a procedure has no static worst-case cost bound."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlamedRefusal {
    #[doc = "Structured refusal kind."]
    pub kind: RefusalKind,
    #[doc = "Exact blamed R-MIR site."]
    pub site: Site,
    #[doc = "Callee table index when blamed on a call or mutual recursion cycle."]
    pub callee_index: Option<usize>,
    #[doc = "Callee procedure name when blamed on a call or mutual recursion cycle."]
    pub callee_name: Option<String>,
    #[doc = "Refused run direction (`Forward` or `Backward`) for self-call refusals."]
    pub direction: Option<Dir>,
    #[doc = "Exact recursion-rule `cost::Refused` condition for self-call refusals."]
    pub refused: Option<Refused>,
    #[doc = "Whether the opposite direction of a refused self-call was bounded."]
    pub other_direction_bounded: Option<bool>,
    #[doc = "Human-readable refusal explanation from `Unbounded::reason`."]
    pub reason: String,
    #[doc = "Printed R-MIR head, instruction, or tail at the blamed site."]
    pub blamed_ir: Option<String>,
    #[doc = "Original `cost::Unbounded` value preserved losslessly."]
    pub unbounded: Unbounded,
}

#[doc = "Static cost projection outcome for one procedure."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProcCostBound {
    #[doc = "Every evaluated target architecture produced a finite worst-case bound."]
    Bounded(Vec<ArchCostProjection>),
    #[doc = "Static cost inference refused the procedure with an exact blamed site and reason."]
    Unbounded(BlamedRefusal),
    #[doc = "Cost projection was skipped because the module failed well-formedness."]
    Skipped,
}

#[doc = "Per-procedure static multi-architecture cost report."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProcCostReport {
    #[doc = "Procedure table index (`None` for `main`)."]
    pub proc_index: Option<usize>,
    #[doc = "Procedure name."]
    pub name: String,
    #[doc = "Static basic-block count."]
    pub block_count: usize,
    #[doc = "Static instruction count across all blocks."]
    pub instr_count: usize,
    #[doc = "Bounded multi-architecture projections or blamed refusal."]
    pub bound: ProcCostBound,
}

impl ProcCostReport {
    #[doc = "Return true when this procedure has a proven static cost bound."]
    pub fn is_bounded(&self) -> bool {
        matches!(self.bound, ProcCostBound::Bounded(_))
    }

    #[doc = "Look up the projected metrics for one target architecture if bounded."]
    pub fn arch_projection(&self, arch: TargetArch) -> Option<&ArchCostProjection> {
        match &self.bound {
            ProcCostBound::Bounded(list) => list.iter().find(|p| p.arch == arch),
            ProcCostBound::Unbounded(_) | ProcCostBound::Skipped => None,
        }
    }

    #[doc = "Return the blamed refusal when this procedure is unbounded."]
    pub fn refusal(&self) -> Option<&BlamedRefusal> {
        match &self.bound {
            ProcCostBound::Unbounded(r) => Some(r),
            ProcCostBound::Bounded(_) | ProcCostBound::Skipped => None,
        }
    }

    #[doc = "Deterministically rank all evaluated architectures for this procedure."]
    pub fn ranking(&self) -> Vec<ArchRankEntry> {
        match &self.bound {
            ProcCostBound::Bounded(list) => rank_projections(list),
            ProcCostBound::Unbounded(_) | ProcCostBound::Skipped => Vec::new(),
        }
    }
}

#[doc = "Complete deterministic multi-architecture static cost projection report for an R-MIR module."]
#[derive(Clone, Debug, PartialEq)]
pub struct CostReport {
    #[doc = "Canonical report schema identifier."]
    pub schema: &'static str,
    #[doc = "Module or kernel label."]
    pub module_name: String,
    #[doc = "Number of declared store variables."]
    pub var_count: usize,
    #[doc = "Total procedures in the module (table procedures plus `main`)."]
    pub proc_count: usize,
    #[doc = "Whether the module passed `wf::check`."]
    pub wf_valid: bool,
    #[doc = "Structured well-formedness errors when `wf_valid` is false."]
    pub wf_errors: Vec<WfError>,
    #[doc = "Explicit analytical provenance disclaiming measured hardware energy."]
    pub provenance: ReportProvenance,
    #[doc = "Deterministic tie-breaking rule string used for architecture ranking."]
    pub ranking_rule: &'static str,
    #[doc = "Module-wide entry (`main`) static cost projection report."]
    pub main: ProcCostReport,
    #[doc = "Per-procedure reports in procedure-table order."]
    pub procs: Vec<ProcCostReport>,
    #[doc = "Deterministic architecture ranking for `main` (empty when malformed or unbounded)."]
    pub main_ranking: Vec<ArchRankEntry>,
}

impl CostReport {
    #[doc = "Return true when the module is well-formed and `main` has a bounded projection."]
    pub fn main_bounded(&self) -> bool {
        self.wf_valid && self.main.is_bounded()
    }

    #[doc = "Return true when the module is well-formed and every procedure (including `main`) is bounded."]
    pub fn all_bounded(&self) -> bool {
        self.wf_valid && self.main.is_bounded() && self.procs.iter().all(ProcCostReport::is_bounded)
    }

    #[doc = "Count of procedures (table plus `main`) with finite static cost bounds."]
    pub fn bounded_proc_count(&self) -> usize {
        if !self.wf_valid {
            return 0;
        }
        self.procs.iter().filter(|p| p.is_bounded()).count() + usize::from(self.main.is_bounded())
    }

    #[doc = "Count of procedures (table plus `main`) refused as unbounded."]
    pub fn unbounded_proc_count(&self) -> usize {
        if !self.wf_valid {
            return 0;
        }
        self.procs.iter().filter(|p| !p.is_bounded()).count() + usize::from(!self.main.is_bounded())
    }

    #[doc = "Look up a procedure report by `ProcId` (`None` for `main`, `Some(i)` for table index `i`)."]
    pub fn proc_report(&self, proc: ProcId) -> Option<&ProcCostReport> {
        match proc {
            None => Some(&self.main),
            Some(i) => self.procs.get(i),
        }
    }

    #[doc = "Serialize this report as canonical RFC 8259 JSON."]
    pub fn to_json(&self) -> String {
        format::render_json(self)
    }

    #[doc = "Render this report as deterministic GitHub-Flavored Markdown."]
    pub fn to_markdown(&self) -> String {
        format::render_markdown(self)
    }
}

#[doc = "Deterministically rank a slice of target architecture projections using `RANKING_TIE_BREAKER_RULE`."]
pub fn rank_projections(projections: &[ArchCostProjection]) -> Vec<ArchRankEntry> {
    analyze::rank_projections(projections)
}

#[doc = "Project `m` across all four default `TargetCostModel` architectures (`PisaT`, `Adiabatic2Lal`, `OpticalMzi`, `NativeHost`)."]
pub fn report(m: &Module) -> CostReport {
    report_named(m.main.name.clone(), m)
}

#[doc = "Project `m` with an explicit module label across all four default `TargetCostModel` architectures."]
pub fn report_named(name: impl Into<String>, m: &Module) -> CostReport {
    let name = name.into();
    match wf::check(m) {
        Ok(checked) => report_checked(name, &checked),
        Err(errs) => analyze::malformed_report(name, m, errs),
    }
}

#[doc = "Project a well-formed checked module across all four default `TargetCostModel` architectures."]
pub fn report_checked(name: impl Into<String>, checked: &Checked<'_>) -> CostReport {
    analyze::build_default_report(name.into(), checked)
}

#[doc = "Project `m` across an arbitrary slice of pluggable `TargetCostModel` implementations."]
pub fn report_with_models(
    name: impl Into<String>,
    m: &Module,
    models: &[&dyn TargetCostModel],
) -> CostReport {
    let name = name.into();
    match wf::check(m) {
        Ok(checked) => analyze::build_custom_report(name, &checked, models),
        Err(errs) => analyze::malformed_report(name, m, errs),
    }
}
