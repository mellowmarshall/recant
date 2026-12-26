//! R-MIR law certificates for finite, deterministic sets of flat input stores.
//! A passing L8 check describes the supplied pairs and the direct static
//! dependencies checked here. Each public input group needs at least two
//! different secret assignments. The static check conservatively joins
//! call sites by procedure and direction and follows constant-address memory reads.
//! Indirect memory flows rely on the samples.
//!
//! ```
//! use recant_mir::{cost_tightness, law_audit::{self, LawAuditConfig}, parse};
//!
//! let text = "vars x y\n\nproc main\nbegin(%0, %1)\n  %2 := %0 += %1\n  end(%2, %1)\n";
//! let m = parse::parse(text).map_err(|e| e.to_string())?;
//! let mut cfg = LawAuditConfig::new(vec![vec![2, 1], vec![2, 8]], 16);
//! cfg.secret_vars.insert(1);
//! let laws = law_audit::audit(&m, &cfg)?;
//! assert!(laws.all_passed);
//! let costs = cost_tightness::verify(&m, &cfg.inputs, cfg.step_limit)?;
//! assert!(costs.sound);
//! # Ok::<(), String>(())
//! ```

mod checks;
mod l8_trace;
mod render;

use crate::ir::Module;
use std::collections::BTreeSet;

/// Version of the law and cost tightness certificate formats.
pub const LAW_AUDIT_SCHEMA_VERSION: &str = "1.0.0";

/// Each vector starts with live variables in store order, then data memory.
/// The interpreter uses empty I/O streams and a fresh step budget per direction.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LawAuditConfig {
    /// The order determines witness indices.
    pub inputs: Vec<Vec<u32>>,
    /// Positive cap on instructions plus block ends, fuel, and loop budget.
    pub step_limit: u32,
    /// Zero-based indices in the variable table.
    pub secret_vars: BTreeSet<usize>,
    /// Zero-based data memory addresses, relative to the end of the variables.
    pub secret_memory: BTreeSet<usize>,
}

impl LawAuditConfig {
    /// Start with all inputs public. Validation runs at the audit boundary.
    pub fn new(inputs: Vec<Vec<u32>>, step_limit: u32) -> Self {
        Self {
            inputs,
            step_limit,
            secret_vars: BTreeSet::new(),
            secret_memory: BTreeSet::new(),
        }
    }

    /// Reject empty samples, unusable budgets and invalid store positions.
    pub fn validate(&self, m: &Module) -> Result<(), String> {
        validate_inputs(m, &self.inputs, self.step_limit)?;
        if let Some(slot) = self.secret_vars.last().filter(|&&i| i >= m.vars.len()) {
            return Err(format!("secret variable {slot} outside variable table"));
        }
        if let Some(&addr) = self.secret_memory.last()
            && let Some(i) = self
                .inputs
                .iter()
                .position(|v| addr >= v.len() - m.vars.len())
        {
            return Err(format!("secret address {addr} outside memory of input {i}"));
        }
        Ok(())
    }

    fn has_secrets(&self) -> bool {
        !self.secret_vars.is_empty() || !self.secret_memory.is_empty()
    }
}

pub(crate) fn validate_inputs(
    m: &Module,
    inputs: &[Vec<u32>],
    step_limit: u32,
) -> Result<(), String> {
    if step_limit == 0 {
        return Err("step_limit must be positive".into());
    }
    if inputs.is_empty() {
        return Err("at least one input vector is required".into());
    }
    if let Some(i) = inputs.iter().position(|v| v.len() < m.vars.len()) {
        return Err(format!(
            "input {i} has fewer than {} variables",
            m.vars.len()
        ));
    }
    Ok(())
}

/// Result for one law. A failure always takes precedence over an exemption.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LawVerdict {
    /// All applicable checks succeeded.
    Pass,
    /// A static or dynamic counterexample, or incomplete evidence.
    Fail {
        /// First failure in deterministic audit order.
        reason: String,
    },
    /// The law has no checkable assertion for this module or configuration.
    NotApplicable {
        /// Why no claim is made.
        reason: String,
    },
}

impl LawVerdict {
    fn fail(&mut self, reason: impl Into<String>) {
        if !matches!(self, Self::Fail { .. }) {
            *self = Self::Fail {
                reason: reason.into(),
            };
        }
    }

    fn exempt(&mut self, reason: &str) {
        if *self == Self::Pass {
            *self = Self::NotApplicable {
                reason: reason.into(),
            };
        }
    }

    fn parts(&self) -> (&'static str, Option<&str>) {
        match self {
            Self::Pass => ("Pass", None),
            Self::Fail { reason } => ("Fail", Some(reason)),
            Self::NotApplicable { reason } => ("NotApplicable", Some(reason)),
        }
    }
}

/// Law verdicts and evidence counts. Certificates never include input words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LawAuditReport {
    /// Name of the entry procedure.
    pub module_name: String,
    /// Number of supplied vectors.
    pub input_count: usize,
    /// Per-direction step budget.
    pub step_limit: u32,
    /// Number of exact restorations, including park flags.
    pub restored: usize,
    /// Reverse runs stopped at the inverse of the last executed horizon.
    pub horizons: usize,
    /// Number of paired trace comparisons, including repeated samples.
    pub comparisons: usize,
    /// Reversibility and structural involution.
    pub l1: LawVerdict,
    /// No update or address reads its target.
    pub l2: LawVerdict,
    /// Erasure is statically bounded and charged.
    pub l3: LawVerdict,
    /// Charge lifetimes and park balance.
    pub l4: LawVerdict,
    /// Inferred event bounds hold.
    pub l5: LawVerdict,
    /// Constant control and memory access traces for secret variants.
    pub l8: LawVerdict,
    /// True only if none of the applicable laws failed.
    pub all_passed: bool,
}

impl LawAuditReport {
    /// Applicable R-MIR checks in law order. Source constructs for L6 and L7
    /// have already been lowered to ordinary instructions and assertions.
    pub fn verdicts(&self) -> [(&'static str, &LawVerdict); 6] {
        [
            ("L1", &self.l1),
            ("L2", &self.l2),
            ("L3", &self.l3),
            ("L4", &self.l4),
            ("L5", &self.l5),
            ("L8", &self.l8),
        ]
    }

    /// Canonical JSON with lexicographically ordered object members.
    pub fn to_json(&self) -> String {
        render::json(self)
    }

    /// Deterministic Markdown summary.
    pub fn to_markdown(&self) -> String {
        render::markdown(self)
    }
}

/// Validate the inputs and run the static and bounded dynamic checks.
/// Malformed modules produce failing verdicts. Invalid configurations return an error.
pub fn audit(m: &Module, cfg: &LawAuditConfig) -> Result<LawAuditReport, String> {
    cfg.validate(m)?;
    let mut report = LawAuditReport {
        module_name: m.main.name.clone(),
        input_count: cfg.inputs.len(),
        step_limit: cfg.step_limit,
        restored: 0,
        horizons: 0,
        comparisons: 0,
        l1: LawVerdict::Pass,
        l2: LawVerdict::Pass,
        l3: LawVerdict::Pass,
        l4: LawVerdict::Pass,
        l5: LawVerdict::Pass,
        l8: LawVerdict::Pass,
        all_passed: false,
    };
    if !cfg.has_secrets() {
        report.l8.exempt("no secret inputs declared");
    }
    checks::run(m, cfg, &mut report);
    report.all_passed = report
        .verdicts()
        .iter()
        .all(|(_, v)| !matches!(v, LawVerdict::Fail { .. }));
    Ok(report)
}
