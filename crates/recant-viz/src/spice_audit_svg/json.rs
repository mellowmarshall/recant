//! Deterministic RFC 8259 JSON summary serializer for SPICE audit reports.

use std::fmt::Write;

use super::{
    ALL_VIOLATION_KINDS, AuditSeverity, SPICE_AUDIT_JSON_SCHEMA, SpiceAuditSpec,
    SpiceAuditSvgError, severity_counts, signal_balanced,
};
use crate::markup::push_json_str;

/// Serialize `spec` and its [`recant_spice::audit::AuditReport`] to RFC 8259 JSON.
pub fn render_spice_audit_json(spec: &SpiceAuditSpec) -> Result<String, SpiceAuditSvgError> {
    spec.validate()?;
    let r = &spec.report;
    let (crit, high, sym) = severity_counts(r);
    let mut out = String::with_capacity(1024 + r.dual_rail.len() * 160 + r.violations.len() * 140);
    out.push_str("{\"schema\":");
    push_json_str(&mut out, SPICE_AUDIT_JSON_SCHEMA);
    out.push_str(",\"title\":");
    push_json_str(&mut out, &spec.title);
    out.push_str(",\"family\":");
    push_json_str(&mut out, &spec.family_label);
    out.push_str(",\"subcircuit\":");
    match &r.subcircuit {
        Some(name) => push_json_str(&mut out, name),
        None => out.push_str("null"),
    }
    let verdict = if r.is_clean() { "PASS" } else { "FAIL" };
    out.push_str(",\"verdict\":");
    push_json_str(&mut out, verdict);
    let _ = write!(
        out,
        ",\"is_clean\":{},\"counts\":{{\"transistors\":{},\"nmos\":{},\"pmos\":{},\"nodes\":{},\"dual_rail_signals\":{},\"violations\":{}}},\"severity\":{{\"critical\":{},\"high\":{},\"symmetry\":{}}},\"violation_counts\":{{",
        r.is_clean(),
        r.transistor_count,
        r.nmos_count,
        r.pmos_count,
        r.node_count,
        r.dual_rail.len(),
        r.violations.len(),
        crit,
        high,
        sym,
    );
    for (i, &(kind, key, _)) in ALL_VIOLATION_KINDS.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        push_json_str(&mut out, key);
        let _ = write!(out, ":{}", r.count_kind(kind));
    }
    out.push_str("},\"dual_rail\":[");
    for (i, sig) in r.dual_rail.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str("{\"base\":");
        push_json_str(&mut out, &sig.base);
        let fet_delta = sig.symbol0_fets.abs_diff(sig.symbol1_fets);
        let fin_delta = sig.symbol0_total_fins.abs_diff(sig.symbol1_total_fins);
        let _ = write!(
            out,
            ",\"symbol0_fets\":{},\"symbol1_fets\":{},\"symbol0_nmos\":{},\"symbol0_pmos\":{},\"symbol1_nmos\":{},\"symbol1_pmos\":{},\"symbol0_total_fins\":{},\"symbol1_total_fins\":{},\"fet_delta\":{},\"fin_delta\":{},\"quad_balanced\":{},\"balanced\":{}}}",
            sig.symbol0_fets,
            sig.symbol1_fets,
            sig.symbol0_nmos,
            sig.symbol0_pmos,
            sig.symbol1_nmos,
            sig.symbol1_pmos,
            sig.symbol0_total_fins,
            sig.symbol1_total_fins,
            fet_delta,
            fin_delta,
            sig.quad_balanced,
            signal_balanced(sig)
        );
    }
    out.push_str("],\"violations\":[");
    for (i, v) in r.violations.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str("{\"kind\":");
        push_json_str(&mut out, &format!("{:?}", v.kind));
        out.push_str(",\"severity\":");
        push_json_str(&mut out, AuditSeverity::of(v.kind).as_str());
        out.push_str(",\"subject\":");
        push_json_str(&mut out, &v.subject);
        out.push_str(",\"detail\":");
        push_json_str(&mut out, &v.detail);
        out.push('}');
    }
    out.push_str("]}");
    Ok(out)
}
