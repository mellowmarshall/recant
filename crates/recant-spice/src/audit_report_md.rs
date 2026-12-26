#![doc = "Markdown signoff table rendering backing [`crate::audit_report`]."]

use std::fmt::Write as _;

use crate::audit::{AuditReport, DualRailBalance, Violation};
use crate::audit_hier::{HierAuditReport, HierViolation};
use crate::audit_report::{
    breakdown_entries, hier_violation_kind_name, hier_violation_severity, nmos_pmos_ratio,
    violation_kind_name, violation_severity,
};

fn md_cell(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('|', "\\|")
        .replace('`', "\\`")
        .replace(['\r', '\n'], " ")
}

fn write_md_summary(out: &mut String, report: &AuditReport, status: &str, total_violations: usize) {
    let ratio = nmos_pmos_ratio(report.nmos_count, report.pmos_count);
    let ratio_str = if ratio.is_finite() {
        format!("{ratio:.3}")
    } else {
        "n/a".to_string()
    };
    let sub = report.subcircuit.as_deref().unwrap_or("<top>");
    let _ = writeln!(out, "## Deck Summary\n");
    let _ = writeln!(out, "| Metric | Value |");
    let _ = writeln!(out, "| --- | --- |");
    let _ = writeln!(out, "| Status | {status} |");
    let _ = writeln!(out, "| Scope | `{}` |", md_cell(sub));
    let _ = writeln!(out, "| Transistors | {} |", report.transistor_count);
    let _ = writeln!(out, "| NMOS | {} |", report.nmos_count);
    let _ = writeln!(out, "| PMOS | {} |", report.pmos_count);
    let _ = writeln!(out, "| N/P Ratio | {ratio_str} |");
    let _ = writeln!(out, "| Nodes | {} |", report.node_count);
    let _ = writeln!(out, "| Dual-Rail Signals | {} |", report.dual_rail.len());
    let _ = writeln!(out, "| Total Violations | {total_violations} |\n");
}

fn write_md_violations(out: &mut String, hier: &[HierViolation], flat: &[Violation]) {
    let breakdown = breakdown_entries(hier, flat);
    let _ = writeln!(out, "## Violation Breakdown\n");
    if breakdown.is_empty() {
        let _ = writeln!(out, "No structural violations detected.\n");
        return;
    }
    let _ = writeln!(out, "| Scope | Kind | Severity | Count |");
    let _ = writeln!(out, "| --- | --- | --- | ---: |");
    for (scope, kind, sev, count) in breakdown {
        let _ = writeln!(out, "| {scope} | `{kind}` | {} | {count} |", sev.as_str());
    }
    let _ = writeln!(out, "\n### Violation Details\n");
    let _ = writeln!(out, "| Scope | Kind | Severity | Target | Detail |");
    let _ = writeln!(out, "| --- | --- | --- | --- | --- |");
    for v in hier {
        let _ = writeln!(
            out,
            "| hierarchy | `{}` | {} | `{}` | {} |",
            hier_violation_kind_name(v.kind),
            hier_violation_severity(v.kind).as_str(),
            md_cell(&v.path),
            md_cell(&v.detail)
        );
    }
    for v in flat {
        let _ = writeln!(
            out,
            "| flat | `{}` | {} | `{}` | {} |",
            violation_kind_name(v.kind),
            violation_severity(v.kind).as_str(),
            md_cell(&v.subject),
            md_cell(&v.detail)
        );
    }
    out.push('\n');
}

fn write_md_dual_rail(out: &mut String, dual_rail: &[DualRailBalance]) {
    let _ = writeln!(out, "## Dual-Rail N/P Balance\n");
    if dual_rail.is_empty() {
        let _ = writeln!(out, "No dual-rail signals present.\n");
        return;
    }
    let _ = writeln!(
        out,
        "| Signal | Sym0 FETs (N/P) | Sym1 FETs (N/P) | Sym0 Fins | Sym1 Fins | Quad Balanced |"
    );
    let _ = writeln!(out, "| --- | --- | --- | ---: | ---: | --- |");
    for b in dual_rail {
        let _ = writeln!(
            out,
            "| `{}` | {} ({}N/{}P) | {} ({}N/{}P) | {} | {} | {} |",
            md_cell(&b.base),
            b.symbol0_fets,
            b.symbol0_nmos,
            b.symbol0_pmos,
            b.symbol1_fets,
            b.symbol1_nmos,
            b.symbol1_pmos,
            b.symbol0_total_fins,
            b.symbol1_total_fins,
            if b.quad_balanced { "yes" } else { "no" }
        );
    }
    out.push('\n');
}

pub(crate) fn render_flat_markdown(report: &AuditReport) -> String {
    let status = if report.is_clean() { "PASS" } else { "FAIL" };
    let mut out = String::new();
    let _ = writeln!(out, "# SPICE Structural Audit Signoff ({status})\n");
    write_md_summary(&mut out, report, status, report.violations.len());
    write_md_violations(&mut out, &[], &report.violations);
    write_md_dual_rail(&mut out, &report.dual_rail);
    out
}

pub(crate) fn render_hier_markdown(report: &HierAuditReport) -> String {
    let status = if report.is_clean() { "PASS" } else { "FAIL" };
    let st = &report.stats;
    let mut out = String::new();
    let _ = writeln!(out, "# Hierarchical SPICE Audit Signoff ({status})\n");
    write_md_summary(
        &mut out,
        &report.flat_report,
        status,
        report.total_violations(),
    );
    let _ = writeln!(out, "## Hierarchy Stats\n");
    let _ = writeln!(out, "| Metric | Value |");
    let _ = writeln!(out, "| --- | --- |");
    let _ = writeln!(
        out,
        "| Root | `{}` |",
        md_cell(st.root.as_deref().unwrap_or("<top>"))
    );
    let _ = writeln!(out, "| Defined `.SUBCKT`s | {} |", st.defined_subcircuits);
    let _ = writeln!(
        out,
        "| Expanded `X` Instances | {} |",
        st.expanded_instances
    );
    let _ = writeln!(out, "| Max Depth Reached | {} |", st.max_depth_reached);
    let _ = writeln!(out, "| Flattened Devices | {} |", st.flattened_devices);
    let _ = writeln!(
        out,
        "| Flattened Transistors | {} |",
        st.flattened_transistors
    );
    let _ = writeln!(out, "| Flattened Nodes | {} |", st.flattened_nodes);
    let _ = writeln!(
        out,
        "| Aborted By Limit | {} |",
        if st.aborted_by_limit { "yes" } else { "no" }
    );
    let _ = writeln!(
        out,
        "| Hierarchy Violations | {} |\n",
        report.hierarchy_violations.len()
    );
    write_md_violations(
        &mut out,
        &report.hierarchy_violations,
        &report.flat_report.violations,
    );
    write_md_dual_rail(&mut out, &report.flat_report.dual_rail);
    out
}
