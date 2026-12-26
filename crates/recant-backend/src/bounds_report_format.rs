//! Canonical RFC 8259 JSON and deterministic Markdown formatters for [`crate::bounds_report`].

use std::fmt::Write as _;

use crate::bounds_report::{BoundsGuardReport, BoundsParityCheck, ProcBoundsSummary};
use crate::metrics_format::{escape_json_str, push_finite_f64};

fn md_escape(s: &str) -> String {
    s.replace('|', "\\|")
        .replace(['\r', '\n'], " ")
        .replace('`', "'")
}

fn push_proc_summary_json(p: &ProcBoundsSummary, out: &mut String) {
    out.push_str("{\"name\":");
    escape_json_str(&p.name, out);
    let _ = write!(
        out,
        ",\"guarded_accesses\":{},\"shared_accesses\":{},\"per_access_insns\":{},\"shared_per_proc_insns\":{},\"insns_saved\":{},\"savings_pct\":",
        p.guarded_accesses,
        p.shared_accesses,
        p.per_access_insns,
        p.shared_per_proc_insns,
        p.insns_saved,
    );
    push_finite_f64(p.savings_pct, out);
    let _ = write!(
        out,
        ",\"per_access_stubs\":{},\"shared_per_proc_stubs\":{},\"helper_count\":{}}}",
        p.per_access_stubs, p.shared_per_proc_stubs, p.helper_count,
    );
}

fn push_parity_json(p: &BoundsParityCheck, out: &mut String) {
    let _ = write!(
        out,
        "{{\"checked_in_bounds\":{},\"checked_oob\":{},\"forward_parity\":{},\"reverse_roundtrip_parity\":{},\"oob_trap_parity\":{},\"all_passed\":{},\"details\":[",
        p.checked_in_bounds,
        p.checked_oob,
        p.forward_parity,
        p.reverse_roundtrip_parity,
        p.oob_trap_parity,
        p.all_passed,
    );
    for (idx, msg) in p.details.iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        escape_json_str(msg, out);
    }
    out.push_str("]}");
}

impl BoundsGuardReport {
    /// Render this bounds-guard comparison report as canonical RFC 8259 JSON.
    pub fn to_json(&self) -> String {
        let mut out = String::with_capacity(1024);
        out.push_str("{\"schema_version\":");
        escape_json_str(&self.schema_version, &mut out);
        let _ = write!(
            out,
            ",\"msize\":{},\"per_access_instructions\":{},\"shared_per_proc_instructions\":{},\"instructions_saved\":{},\"code_bytes_saved\":{},\"savings_pct\":",
            self.msize,
            self.per_access_instructions,
            self.shared_per_proc_instructions,
            self.instructions_saved,
            self.code_bytes_saved,
        );
        push_finite_f64(self.savings_pct, &mut out);
        let _ = write!(
            out,
            ",\"per_access_stub_count\":{},\"shared_per_proc_stub_count\":{},\"shared_helper_count\":{},\"total_guarded_accesses\":{},\"total_shared_accesses\":{},\"procs\":[",
            self.per_access_stub_count,
            self.shared_per_proc_stub_count,
            self.shared_helper_count,
            self.total_guarded_accesses,
            self.total_shared_accesses,
        );
        for (idx, p) in self.procs.iter().enumerate() {
            if idx > 0 {
                out.push(',');
            }
            push_proc_summary_json(p, &mut out);
        }
        out.push_str("],\"parity\":");
        match &self.parity {
            Some(p) => push_parity_json(p, &mut out),
            None => out.push_str("null"),
        }
        out.push('}');
        out
    }

    /// Render this bounds-guard comparison report as deterministic Markdown.
    pub fn to_markdown(&self) -> String {
        let mut out = String::with_capacity(1024);
        let clean_pct = if self.savings_pct.is_finite() {
            self.savings_pct
        } else {
            0.0
        };
        let _ = writeln!(out, "# Shared Per-Procedure Bounds-Guard Report");
        let _ = writeln!(out);
        let _ = writeln!(
            out,
            "- Schema version: `{}`",
            md_escape(&self.schema_version)
        );
        let _ = writeln!(out, "- Data memory (`msize`): {} words", self.msize);
        let _ = writeln!(
            out,
            "- Static instructions: {} (`PerAccess`) -> {} (`SharedPerProc`), saved {} ({:.2}%, {} bytes)",
            self.per_access_instructions,
            self.shared_per_proc_instructions,
            self.instructions_saved,
            clean_pct,
            self.code_bytes_saved,
        );
        let _ = writeln!(
            out,
            "- Guard trap stubs: {} -> {} across {} shared helper(s) ({} / {} guarded accesses shared)",
            self.per_access_stub_count,
            self.shared_per_proc_stub_count,
            self.shared_helper_count,
            self.total_shared_accesses,
            self.total_guarded_accesses,
        );
        if let Some(p) = &self.parity {
            let verdict = if p.all_passed { "PASS" } else { "FAIL" };
            let _ = writeln!(
                out,
                "- Parity ({verdict}): in_bounds={}, oob={}, forward={}, reverse_roundtrip={}, oob_trap={}",
                p.checked_in_bounds,
                p.checked_oob,
                p.forward_parity,
                p.reverse_roundtrip_parity,
                p.oob_trap_parity,
            );
        }
        if !self.procs.is_empty() {
            let _ = writeln!(out);
            let _ = writeln!(out, "## Per-Procedure Breakdown");
            let _ = writeln!(out);
            let _ = writeln!(
                out,
                "| Procedure | Guarded | Shared | Helpers | PerAccess Insns | Shared Insns | Saved | Savings (%) | Stubs |"
            );
            let _ = writeln!(out, "|---|---:|---:|---:|---:|---:|---:|---:|---|");
            for p in &self.procs {
                let pct = if p.savings_pct.is_finite() {
                    p.savings_pct
                } else {
                    0.0
                };
                let _ = writeln!(
                    out,
                    "| `{}` | {} | {} | {} | {} | {} | {} | {:.2} | {} -> {} |",
                    md_escape(&p.name),
                    p.guarded_accesses,
                    p.shared_accesses,
                    p.helper_count,
                    p.per_access_insns,
                    p.shared_per_proc_insns,
                    p.insns_saved,
                    pct,
                    p.per_access_stubs,
                    p.shared_per_proc_stubs,
                );
            }
        }
        out
    }
}
