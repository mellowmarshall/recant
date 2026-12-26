use super::{LAW_AUDIT_SCHEMA_VERSION, LawAuditReport};
use crate::report_json::{md_cell, push_opt_str, push_str};
use std::fmt::Write;

pub(super) fn json(r: &LawAuditReport) -> String {
    let mut out = format!(
        r#"{{"all_passed":{},"comparisons":{},"horizons":{},"input_count":{},"laws":{{"#,
        r.all_passed, r.comparisons, r.horizons, r.input_count
    );
    for (idx, (law, verdict)) in r.verdicts().into_iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        let (status, reason) = verdict.parts();
        let _ = write!(out, r#""{law}":{{"reason":"#);
        push_opt_str(&mut out, reason);
        let _ = write!(out, r#","status":"{status}"}}"#);
    }
    out.push_str(r#"},"module_name":"#);
    push_str(&mut out, &r.module_name);
    let _ = write!(
        out,
        r#","restored":{},"schema_version":"{LAW_AUDIT_SCHEMA_VERSION}","step_limit":{}}}"#,
        r.restored, r.step_limit
    );
    out
}

pub(super) fn markdown(r: &LawAuditReport) -> String {
    let mut out = format!(
        "# R-MIR law audit for {}\n\nSchema {LAW_AUDIT_SCHEMA_VERSION} · all passed {} · {} inputs · {} steps per direction\n\n{} restored · {} horizons · {} secret comparisons\n\n| Law | Verdict | Reason |\n|---|---|---|\n",
        md_cell(&r.module_name),
        r.all_passed,
        r.input_count,
        r.step_limit,
        r.restored,
        r.horizons,
        r.comparisons
    );
    for (law, verdict) in r.verdicts() {
        let (status, reason) = verdict.parts();
        let _ = writeln!(
            out,
            "| {law} | {status} | {} |",
            md_cell(reason.unwrap_or(""))
        );
    }
    out
}
