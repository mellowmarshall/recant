//! Deterministic standalone SVG audit card and canonical JSON serializer for
//! `recant_spice::audit::AuditReport` structural verification results.

mod json;
mod render;

use std::fmt;

use recant_spice::audit::{AuditReport, DualRailBalance, ViolationKind};

pub use json::render_spice_audit_json;
pub use render::{SPICE_AUDIT_SVG_CSS, render_spice_audit_svg};

/// Canonical JSON schema version for SPICE structural audit summaries.
pub const SPICE_AUDIT_JSON_SCHEMA: &str = "recant.viz.spice_audit.v1";

/// Fail-closed limit on violations accepted by the SPICE audit visualizer.
pub const MAX_AUDIT_VIOLATIONS: usize = 10_000;

/// Fail-closed limit on dual-rail signals accepted by the SPICE audit visualizer.
pub const MAX_AUDIT_SIGNALS: usize = 2_048;

/// Maximum concrete violation rows rendered inline in the SVG table.
pub const MAX_RENDERED_VIOLATIONS: usize = 12;

/// Maximum dual-rail balance bars rendered inline in the SVG chart.
pub const MAX_RENDERED_SIGNALS: usize = 16;

/// Severity tier assigned to each [`ViolationKind`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum AuditSeverity {
    /// Rail shorts, degenerate channels, invalid body ties, or malformed lines.
    Critical,
    /// Floating/undriven nodes or PDK transistor bounds violations.
    High,
    /// Dual-rail transistor count or sizing asymmetry.
    Symmetry,
}

impl AuditSeverity {
    /// Canonical lowercase JSON string key.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Critical => "critical",
            Self::High => "high",
            Self::Symmetry => "symmetry",
        }
    }

    /// Map a [`ViolationKind`] to its deterministic severity tier.
    pub const fn of(kind: ViolationKind) -> Self {
        match kind {
            ViolationKind::ShortedRails
            | ViolationKind::DegenerateTransistor
            | ViolationKind::InvalidBodyTie
            | ViolationKind::MalformedElement => Self::Critical,
            ViolationKind::FloatingNode | ViolationKind::DeviceBounds => Self::High,
            ViolationKind::DualRailImbalance | ViolationKind::SizingAsymmetry => Self::Symmetry,
        }
    }

    /// CSS fill class for severity bars.
    pub const fn css_class(self) -> &'static str {
        match self {
            Self::Critical => "sev-crit",
            Self::High => "sev-high",
            Self::Symmetry => "sev-sym",
        }
    }
}

/// Ordered violation categories displayed in the breakdown chart and JSON summary.
pub const ALL_VIOLATION_KINDS: [(ViolationKind, &str, &str); 8] = [
    (
        ViolationKind::FloatingNode,
        "floating_node",
        "Floating / Undriven",
    ),
    (
        ViolationKind::ShortedRails,
        "shorted_rails",
        "Shorted Rails",
    ),
    (
        ViolationKind::DegenerateTransistor,
        "degenerate_transistor",
        "Degenerate FET",
    ),
    (
        ViolationKind::InvalidBodyTie,
        "invalid_body_tie",
        "Invalid Body Tie",
    ),
    (
        ViolationKind::DualRailImbalance,
        "dual_rail_imbalance",
        "Dual-Rail Imbalance",
    ),
    (
        ViolationKind::SizingAsymmetry,
        "sizing_asymmetry",
        "Sizing Asymmetry",
    ),
    (ViolationKind::DeviceBounds, "device_bounds", "PDK Bounds"),
    (
        ViolationKind::MalformedElement,
        "malformed_element",
        "Malformed SPICE",
    ),
];

/// Input specification for rendering a SPICE structural audit card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpiceAuditSpec {
    /// Human-readable title for the audit report card.
    pub title: String,
    /// Logic family descriptor (e.g. `"2LAL"` or `"S2LAL"`).
    pub family_label: String,
    /// Real audit report emitted by `recant_spice::audit`.
    pub report: AuditReport,
}

/// Typed validation error returned when SPICE audit visualization inputs fail checks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpiceAuditSvgError {
    /// Title or family label was empty.
    EmptyLabel(&'static str),
    /// Violation list exceeded `MAX_AUDIT_VIOLATIONS`.
    TooManyViolations(usize),
    /// Dual-rail signal list exceeded `MAX_AUDIT_SIGNALS`.
    TooManySignals(usize),
    /// Transistor sub-counts (`nmos + pmos`) did not equal `transistor_count`.
    InconsistentTransistorCounts {
        /// Declared total.
        total: usize,
        /// NMOS count.
        nmos: usize,
        /// PMOS count.
        pmos: usize,
    },
}

impl fmt::Display for SpiceAuditSvgError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyLabel(field) => write!(f, "spice audit {field} must not be empty"),
            Self::TooManyViolations(n) => {
                write!(
                    f,
                    "violation count {n} exceeds limit {MAX_AUDIT_VIOLATIONS}"
                )
            }
            Self::TooManySignals(n) => {
                write!(
                    f,
                    "dual-rail signal count {n} exceeds limit {MAX_AUDIT_SIGNALS}"
                )
            }
            Self::InconsistentTransistorCounts { total, nmos, pmos } => write!(
                f,
                "inconsistent transistor counts: total={total}, nmos={nmos}, pmos={pmos}"
            ),
        }
    }
}

impl std::error::Error for SpiceAuditSvgError {}

/// Combined standalone SVG and canonical JSON bundle for a SPICE audit report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpiceAuditBundle {
    /// Standalone well-formed XML SVG audit card.
    pub svg: String,
    /// Deterministic RFC 8259 JSON summary.
    pub json: String,
}

impl SpiceAuditSpec {
    /// Construct a validated audit visualization spec from an [`AuditReport`].
    pub fn new(
        title: impl Into<String>,
        family_label: impl Into<String>,
        report: AuditReport,
    ) -> Self {
        Self {
            title: title.into(),
            family_label: family_label.into(),
            report,
        }
    }

    /// Validate label non-emptiness, element bounds, and count consistency fail-closed.
    pub fn validate(&self) -> Result<(), SpiceAuditSvgError> {
        if self.title.trim().is_empty() {
            return Err(SpiceAuditSvgError::EmptyLabel("title"));
        }
        if self.family_label.trim().is_empty() {
            return Err(SpiceAuditSvgError::EmptyLabel("family_label"));
        }
        if self.report.violations.len() > MAX_AUDIT_VIOLATIONS {
            return Err(SpiceAuditSvgError::TooManyViolations(
                self.report.violations.len(),
            ));
        }
        if self.report.dual_rail.len() > MAX_AUDIT_SIGNALS {
            return Err(SpiceAuditSvgError::TooManySignals(
                self.report.dual_rail.len(),
            ));
        }
        if self.report.nmos_count.checked_add(self.report.pmos_count)
            != Some(self.report.transistor_count)
        {
            return Err(SpiceAuditSvgError::InconsistentTransistorCounts {
                total: self.report.transistor_count,
                nmos: self.report.nmos_count,
                pmos: self.report.pmos_count,
            });
        }
        Ok(())
    }
}

pub(crate) fn severity_counts(report: &AuditReport) -> (usize, usize, usize) {
    let (mut crit, mut high, mut sym) = (0usize, 0usize, 0usize);
    for v in &report.violations {
        match AuditSeverity::of(v.kind) {
            AuditSeverity::Critical => crit += 1,
            AuditSeverity::High => high += 1,
            AuditSeverity::Symmetry => sym += 1,
        }
    }
    (crit, high, sym)
}

pub(crate) fn signal_balanced(sig: &DualRailBalance) -> bool {
    sig.symbol0_fets == sig.symbol1_fets
        && sig.symbol0_nmos == sig.symbol1_nmos
        && sig.symbol0_pmos == sig.symbol1_pmos
        && sig.symbol0_total_fins == sig.symbol1_total_fins
        && sig.quad_balanced
}

/// Render both standalone SVG audit card and canonical JSON export for `spec`.
pub fn render_spice_audit_bundle(
    spec: &SpiceAuditSpec,
) -> Result<SpiceAuditBundle, SpiceAuditSvgError> {
    let svg = render_spice_audit_svg(spec)?;
    let json = render_spice_audit_json(spec)?;
    Ok(SpiceAuditBundle { svg, json })
}
