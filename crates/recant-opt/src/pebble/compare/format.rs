#![doc = "Deterministic RFC 8259 JSON and text table formatters for `ArchComparisonReport`."]

use super::{ArchComparisonReport, COMPARISON_SCHEMA};
use std::fmt::Write;

pub(crate) fn push_json_str(out: &mut String, s: &str) {
    out.push('"');
    let mut start = 0;
    for (i, byte) in s.bytes().enumerate() {
        let esc = match byte {
            b'"' => "\\\"",
            b'\\' => "\\\\",
            b'\n' => "\\n",
            b'\r' => "\\r",
            b'\t' => "\\t",
            b'<' => "\\u003c",
            b'>' => "\\u003e",
            b'&' => "\\u0026",
            0..=0x1f => {
                out.push_str(&s[start..i]);
                let _ = write!(out, "\\u{byte:04x}");
                start = i + 1;
                continue;
            }
            _ => continue,
        };
        out.push_str(&s[start..i]);
        out.push_str(esc);
        start = i + 1;
    }
    out.push_str(&s[start..]);
    out.push('"');
}

pub(super) fn render_json(report: &ArchComparisonReport) -> String {
    let mut out = String::with_capacity(256 + report.entries.len() * 320);
    out.push_str("{\"schema\":");
    push_json_str(&mut out, COMPARISON_SCHEMA);
    out.push_str(",\"kernel\":");
    push_json_str(&mut out, &report.kernel);
    let _ = write!(
        out,
        ",\"var_count\":{},\"zero_ancilla_count\":{},\"input_wf_valid\":{},\"input_checkpoint_depth\":{},\"with_park\":{},\"all_valid\":{},\"distinct_profiles\":{},\"architectures\":[",
        report.var_count,
        report.zero_ancilla_count,
        report.input_wf_valid,
        report.input_checkpoint_depth,
        report.with_park,
        report.all_valid(),
        report.distinct_profiles(),
    );
    for (idx, e) in report.entries.iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        out.push_str("{\"arch\":");
        push_json_str(&mut out, e.arch.name());
        let _ = write!(
            out,
            ",\"with_park\":{},\"wf_valid\":{},\"park_valid\":{},\"regions_discovered\":{},\"burn_count\":{},\"burns_added\":{},\"uncompute_count\":{},\"uncall_count\":{},\"removed_ops\":{},\"checkpoint_depth\":{},\"active_depth\":{},\"all_recant_cost\":{},\"all_burn_cost\":{},\"cost_without_park\":{},\"total_cost\":{},\"exec_cost\":{},\"cost_savings\":{},\"peak_parks\":{},\"zero_parks\":{},\"instruction_count\":{}}}",
            e.with_park,
            e.wf_valid,
            e.park_valid,
            e.regions_discovered,
            e.burn_count,
            e.burns_added,
            e.uncompute_count,
            e.uncall_count,
            e.removed_ops,
            e.checkpoint_depth,
            e.active_depth,
            e.all_recant_cost,
            e.all_burn_cost,
            e.cost_without_park,
            e.total_cost,
            e.exec_cost,
            e.cost_savings,
            e.peak_parks,
            e.zero_parks,
            e.instruction_count,
        );
    }
    out.push_str("]}");
    out
}

pub(super) fn render_table(report: &ArchComparisonReport) -> String {
    let mut out = String::with_capacity(256 + report.entries.len() * 96);
    let _ = writeln!(
        out,
        "kernel={} vars={} zero_ancillas={} with_park={} input_wf={}",
        report.kernel,
        report.var_count,
        report.zero_ancilla_count,
        report.with_park,
        report.input_wf_valid
    );
    let _ = writeln!(
        out,
        "{:<15} {:>5} {:>9} {:>7} {:>7} {:>10} {:>10} {:>6} {:>5}",
        "arch",
        "burns",
        "uncompute",
        "cp_dep",
        "act_dep",
        "total_cost",
        "all_recant",
        "parks",
        "wf_ok"
    );
    for e in &report.entries {
        let _ = writeln!(
            out,
            "{:<15} {:>5} {:>9} {:>7} {:>7} {:>10} {:>10} {:>6} {:>5}",
            e.arch.name(),
            e.burn_count,
            e.uncompute_count,
            e.checkpoint_depth,
            e.active_depth,
            e.total_cost,
            e.all_recant_cost,
            e.peak_parks.saturating_add(e.zero_parks),
            e.wf_valid && e.park_valid,
        );
    }
    out
}
