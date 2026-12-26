#![doc = "Canonical RFC 8259 JSON and Markdown signoff report export for flat and hierarchical SPICE audits."]

use std::collections::BTreeMap;
use std::fmt::Write as _;

use crate::audit::{AuditReport, DualRailBalance, Violation, ViolationKind};
use crate::audit_hier::{HierAuditReport, HierViolation, HierViolationKind};
use crate::audit_report_md::{render_flat_markdown, render_hier_markdown};

#[doc = "Signoff severity level of an audit violation."]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Severity {
    #[doc = "Fatal topology, rail-short, cycle, or flattening-cap violation."]
    Critical,
    #[doc = "Structural, geometry, arity, or dual-rail symmetry violation."]
    Error,
}

impl Severity {
    #[doc = "Lowercase canonical severity label."]
    pub fn as_str(self) -> &'static str {
        match self {
            Severity::Critical => "critical",
            Severity::Error => "error",
        }
    }
}

#[doc = "Canonical snake_case name of a flat [`ViolationKind`]."]
pub fn violation_kind_name(kind: ViolationKind) -> &'static str {
    match kind {
        ViolationKind::FloatingNode => "floating_node",
        ViolationKind::ShortedRails => "shorted_rails",
        ViolationKind::DegenerateTransistor => "degenerate_transistor",
        ViolationKind::InvalidBodyTie => "invalid_body_tie",
        ViolationKind::DualRailImbalance => "dual_rail_imbalance",
        ViolationKind::SizingAsymmetry => "sizing_asymmetry",
        ViolationKind::DeviceBounds => "device_bounds",
        ViolationKind::MalformedElement => "malformed_element",
    }
}

#[doc = "Signoff [`Severity`] for a flat [`ViolationKind`]."]
pub fn violation_severity(kind: ViolationKind) -> Severity {
    match kind {
        ViolationKind::ShortedRails => Severity::Critical,
        ViolationKind::FloatingNode
        | ViolationKind::DegenerateTransistor
        | ViolationKind::InvalidBodyTie
        | ViolationKind::DualRailImbalance
        | ViolationKind::SizingAsymmetry
        | ViolationKind::DeviceBounds
        | ViolationKind::MalformedElement => Severity::Error,
    }
}

#[doc = "Canonical snake_case name of a [`HierViolationKind`]."]
pub fn hier_violation_kind_name(kind: HierViolationKind) -> &'static str {
    match kind {
        HierViolationKind::UndefinedSubcircuit => "undefined_subcircuit",
        HierViolationKind::DuplicateSubcircuit => "duplicate_subcircuit",
        HierViolationKind::DuplicateInstance => "duplicate_instance",
        HierViolationKind::PortArityMismatch => "port_arity_mismatch",
        HierViolationKind::RecursionCycle => "recursion_cycle",
        HierViolationKind::DepthLimitExceeded => "depth_limit_exceeded",
        HierViolationKind::InstanceLimitExceeded => "instance_limit_exceeded",
        HierViolationKind::DeviceLimitExceeded => "device_limit_exceeded",
        HierViolationKind::MissingRootSubcircuit => "missing_root_subcircuit",
        HierViolationKind::InvalidLimits => "invalid_limits",
    }
}

#[doc = "Signoff [`Severity`] for a [`HierViolationKind`]."]
pub fn hier_violation_severity(kind: HierViolationKind) -> Severity {
    match kind {
        HierViolationKind::UndefinedSubcircuit
        | HierViolationKind::RecursionCycle
        | HierViolationKind::DepthLimitExceeded
        | HierViolationKind::InstanceLimitExceeded
        | HierViolationKind::DeviceLimitExceeded
        | HierViolationKind::MissingRootSubcircuit
        | HierViolationKind::InvalidLimits => Severity::Critical,
        HierViolationKind::DuplicateSubcircuit
        | HierViolationKind::DuplicateInstance
        | HierViolationKind::PortArityMismatch => Severity::Error,
    }
}

#[doc = "Format `s` as an RFC 8259 JSON string literal with control and quote escaping."]
pub fn escape_json_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{0008}' => out.push_str("\\b"),
            '\u{000C}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[doc = "Format an `f64` as a canonical RFC 8259 JSON number, or `null` when non-finite."]
pub fn format_json_f64(v: f64) -> String {
    if !v.is_finite() {
        return "null".to_string();
    }
    if v == 0.0 {
        return "0.0".to_string();
    }
    let s = format!("{v}");
    if s.contains('.') || s.contains('e') || s.contains('E') {
        s
    } else {
        format!("{s}.0")
    }
}

fn json_opt_str(val: Option<&str>) -> String {
    match val {
        Some(s) => escape_json_str(s),
        None => "null".to_string(),
    }
}

pub(crate) fn nmos_pmos_ratio(nmos: usize, pmos: usize) -> f64 {
    if pmos == 0 {
        f64::NAN
    } else {
        nmos as f64 / pmos as f64
    }
}

pub(crate) fn breakdown_entries(
    hier: &[HierViolation],
    flat: &[Violation],
) -> Vec<(&'static str, &'static str, Severity, usize)> {
    let mut counts: BTreeMap<(&'static str, &'static str, Severity), usize> = BTreeMap::new();
    for v in hier {
        *counts
            .entry((
                "hierarchy",
                hier_violation_kind_name(v.kind),
                hier_violation_severity(v.kind),
            ))
            .or_insert(0) += 1;
    }
    for v in flat {
        *counts
            .entry((
                "flat",
                violation_kind_name(v.kind),
                violation_severity(v.kind),
            ))
            .or_insert(0) += 1;
    }
    counts
        .into_iter()
        .map(|((scope, kind, sev), count)| (scope, kind, sev, count))
        .collect()
}

fn write_json_summary(out: &mut String, report: &AuditReport, total_violations: usize) {
    let ratio = format_json_f64(nmos_pmos_ratio(report.nmos_count, report.pmos_count));
    let _ = writeln!(out, "  \"summary\": {{");
    let _ = writeln!(
        out,
        "    \"subcircuit\": {},",
        json_opt_str(report.subcircuit.as_deref())
    );
    let _ = writeln!(
        out,
        "    \"transistor_count\": {},",
        report.transistor_count
    );
    let _ = writeln!(out, "    \"nmos_count\": {},", report.nmos_count);
    let _ = writeln!(out, "    \"pmos_count\": {},", report.pmos_count);
    let _ = writeln!(out, "    \"nmos_pmos_ratio\": {ratio},");
    let _ = writeln!(out, "    \"node_count\": {},", report.node_count);
    let _ = writeln!(
        out,
        "    \"dual_rail_signals\": {},",
        report.dual_rail.len()
    );
    let _ = writeln!(out, "    \"violation_count\": {total_violations}");
    let _ = writeln!(out, "  }},");
}

fn write_json_breakdown(
    out: &mut String,
    entries: &[(&'static str, &'static str, Severity, usize)],
) {
    if entries.is_empty() {
        let _ = writeln!(out, "  \"violation_breakdown\": [],");
        return;
    }
    let _ = writeln!(out, "  \"violation_breakdown\": [");
    for (idx, &(scope, kind, sev, count)) in entries.iter().enumerate() {
        let comma = if idx + 1 < entries.len() { "," } else { "" };
        let _ = writeln!(
            out,
            "    {{\"scope\": {}, \"kind\": {}, \"severity\": {}, \"count\": {count}}}{comma}",
            escape_json_str(scope),
            escape_json_str(kind),
            escape_json_str(sev.as_str())
        );
    }
    let _ = writeln!(out, "  ],");
}

fn write_json_hier_violations(out: &mut String, violations: &[HierViolation]) {
    if violations.is_empty() {
        let _ = writeln!(out, "  \"hierarchy_violations\": [],");
        return;
    }
    let _ = writeln!(out, "  \"hierarchy_violations\": [");
    for (idx, v) in violations.iter().enumerate() {
        let comma = if idx + 1 < violations.len() { "," } else { "" };
        let _ = writeln!(
            out,
            "    {{\"scope\": \"hierarchy\", \"kind\": {}, \"severity\": {}, \"path\": {}, \"detail\": {}}}{comma}",
            escape_json_str(hier_violation_kind_name(v.kind)),
            escape_json_str(hier_violation_severity(v.kind).as_str()),
            escape_json_str(&v.path),
            escape_json_str(&v.detail)
        );
    }
    let _ = writeln!(out, "  ],");
}

fn write_json_flat_violations(out: &mut String, violations: &[Violation]) {
    if violations.is_empty() {
        let _ = writeln!(out, "  \"violations\": [],");
        return;
    }
    let _ = writeln!(out, "  \"violations\": [");
    for (idx, v) in violations.iter().enumerate() {
        let comma = if idx + 1 < violations.len() { "," } else { "" };
        let _ = writeln!(
            out,
            "    {{\"scope\": \"flat\", \"kind\": {}, \"severity\": {}, \"subject\": {}, \"detail\": {}}}{comma}",
            escape_json_str(violation_kind_name(v.kind)),
            escape_json_str(violation_severity(v.kind).as_str()),
            escape_json_str(&v.subject),
            escape_json_str(&v.detail)
        );
    }
    let _ = writeln!(out, "  ],");
}

fn write_json_dual_rail(out: &mut String, dual_rail: &[DualRailBalance]) {
    if dual_rail.is_empty() {
        let _ = writeln!(out, "  \"dual_rail\": []");
        return;
    }
    let _ = writeln!(out, "  \"dual_rail\": [");
    for (idx, b) in dual_rail.iter().enumerate() {
        let comma = if idx + 1 < dual_rail.len() { "," } else { "" };
        let _ = writeln!(
            out,
            "    {{\"base\": {}, \"symbol0_fets\": {}, \"symbol1_fets\": {}, \"symbol0_nmos\": {}, \"symbol0_pmos\": {}, \"symbol1_nmos\": {}, \"symbol1_pmos\": {}, \"symbol0_total_fins\": {}, \"symbol1_total_fins\": {}, \"quad_balanced\": {}}}{comma}",
            escape_json_str(&b.base),
            b.symbol0_fets,
            b.symbol1_fets,
            b.symbol0_nmos,
            b.symbol0_pmos,
            b.symbol1_nmos,
            b.symbol1_pmos,
            b.symbol0_total_fins,
            b.symbol1_total_fins,
            b.quad_balanced
        );
    }
    let _ = writeln!(out, "  ]");
}

#[doc = "Export a flat [`AuditReport`] as canonical RFC 8259 JSON."]
pub fn flat_to_json(report: &AuditReport) -> String {
    let status = if report.is_clean() { "PASS" } else { "FAIL" };
    let breakdown = breakdown_entries(&[], &report.violations);
    let mut out = String::new();
    let _ = writeln!(out, "{{");
    let _ = writeln!(out, "  \"schema_version\": 1,");
    let _ = writeln!(out, "  \"kind\": \"flat\",");
    let _ = writeln!(out, "  \"status\": {},", escape_json_str(status));
    let _ = writeln!(out, "  \"clean\": {},", report.is_clean());
    write_json_summary(&mut out, report, report.violations.len());
    write_json_breakdown(&mut out, &breakdown);
    write_json_flat_violations(&mut out, &report.violations);
    write_json_dual_rail(&mut out, &report.dual_rail);
    let _ = writeln!(out, "}}");
    out
}

#[doc = "Export a [`HierAuditReport`] as canonical RFC 8259 JSON."]
pub fn hier_to_json(report: &HierAuditReport) -> String {
    let status = if report.is_clean() { "PASS" } else { "FAIL" };
    let breakdown = breakdown_entries(&report.hierarchy_violations, &report.flat_report.violations);
    let st = &report.stats;
    let mut out = String::new();
    let _ = writeln!(out, "{{");
    let _ = writeln!(out, "  \"schema_version\": 1,");
    let _ = writeln!(out, "  \"kind\": \"hierarchical\",");
    let _ = writeln!(out, "  \"status\": {},", escape_json_str(status));
    let _ = writeln!(out, "  \"clean\": {},", report.is_clean());
    let _ = writeln!(out, "  \"hierarchy\": {{");
    let _ = writeln!(out, "    \"root\": {},", json_opt_str(st.root.as_deref()));
    let _ = writeln!(
        out,
        "    \"defined_subcircuits\": {},",
        st.defined_subcircuits
    );
    let _ = writeln!(
        out,
        "    \"expanded_instances\": {},",
        st.expanded_instances
    );
    let _ = writeln!(out, "    \"max_depth_reached\": {},", st.max_depth_reached);
    let _ = writeln!(out, "    \"flattened_devices\": {},", st.flattened_devices);
    let _ = writeln!(
        out,
        "    \"flattened_transistors\": {},",
        st.flattened_transistors
    );
    let _ = writeln!(out, "    \"flattened_nodes\": {},", st.flattened_nodes);
    let _ = writeln!(out, "    \"aborted_by_limit\": {},", st.aborted_by_limit);
    let _ = writeln!(
        out,
        "    \"hierarchy_violation_count\": {}",
        report.hierarchy_violations.len()
    );
    let _ = writeln!(out, "  }},");
    write_json_summary(&mut out, &report.flat_report, report.total_violations());
    write_json_breakdown(&mut out, &breakdown);
    write_json_hier_violations(&mut out, &report.hierarchy_violations);
    write_json_flat_violations(&mut out, &report.flat_report.violations);
    write_json_dual_rail(&mut out, &report.flat_report.dual_rail);
    let _ = writeln!(out, "}}");
    out
}

#[doc = "Export a flat [`AuditReport`] as a deterministic Markdown signoff report."]
pub fn flat_to_markdown(report: &AuditReport) -> String {
    render_flat_markdown(report)
}

#[doc = "Export a [`HierAuditReport`] as a deterministic Markdown signoff report."]
pub fn hier_to_markdown(report: &HierAuditReport) -> String {
    render_hier_markdown(report)
}

impl AuditReport {
    #[doc = "Export this flat audit report as canonical RFC 8259 JSON."]
    pub fn to_json(&self) -> String {
        flat_to_json(self)
    }

    #[doc = "Export this flat audit report as deterministic Markdown signoff tables."]
    pub fn to_markdown(&self) -> String {
        flat_to_markdown(self)
    }
}

impl HierAuditReport {
    #[doc = "Export this hierarchical audit report as canonical RFC 8259 JSON."]
    pub fn to_json(&self) -> String {
        hier_to_json(self)
    }

    #[doc = "Export this hierarchical audit report as deterministic Markdown signoff tables."]
    pub fn to_markdown(&self) -> String {
        hier_to_markdown(self)
    }
}

#[cfg(test)]
#[path = "audit_report_tests.rs"]
mod tests;
