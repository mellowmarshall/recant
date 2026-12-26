//! Canonical RFC 8259 JSON and escaped Markdown renderers for
//! [`SmtSweepReport`] and [`RetentionReport`].

use std::fmt::Write;

use super::{Gating, Hold, RetentionReport, RetentionRow, SmtPoint, SmtSweepReport};
use crate::pipeline::UnFetch;

fn gating_key(g: Gating) -> &'static str {
    match g {
        Gating::Clocked => "clocked",
        Gating::Ideal => "ideal",
    }
}

fn gating_label(g: Gating) -> &'static str {
    match g {
        Gating::Clocked => "Clocked",
        Gating::Ideal => "Ideal",
    }
}

fn hold_key(h: Hold) -> &'static str {
    match h {
        Hold::All => "all",
        Hold::Live => "live",
        Hold::Stopped => "stopped",
    }
}

fn unfetch_key(u: UnFetch) -> &'static str {
    match u {
        UnFetch::Carried => "carried",
        UnFetch::Reread => "reread",
    }
}

/// Append `s` as an RFC 8259 escaped JSON string literal.
pub(crate) fn push_json_str(out: &mut String, s: &str) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\x08' => out.push_str("\\b"),
            '\x0c' => out.push_str("\\f"),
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
}

/// Append a finite floating-point number in canonical scientific notation, or
/// JSON `null` when `v` is `NaN` or infinite.
pub(crate) fn push_json_f64(out: &mut String, v: f64) {
    if v.is_finite() {
        let normalized = if v == 0.0 { 0.0 } else { v };
        let _ = write!(out, "{normalized:.6e}");
    } else {
        out.push_str("null");
    }
}

/// Append a finite floating-point number with fixed decimal precision, or
/// JSON `null` when `v` is `NaN` or infinite.
pub(crate) fn push_json_f64_fixed(out: &mut String, v: f64, prec: usize) {
    if v.is_finite() {
        let normalized = if v == 0.0 { 0.0 } else { v };
        let _ = write!(out, "{normalized:.prec$}");
    } else {
        out.push_str("null");
    }
}

/// Escape Markdown table special characters (`\`, `|`, `` ` ``) and flatten
/// line breaks so cell content cannot break table structure.
pub(crate) fn escape_md_cell(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '|' => out.push_str("\\|"),
            '`' => out.push_str("\\`"),
            '\r' | '\n' => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

fn fmt_md_f64(v: f64, scale: f64, prec: usize) -> String {
    let x = v * scale;
    if x.is_finite() {
        let normalized = if x == 0.0 { 0.0 } else { x };
        format!("{normalized:.prec$}")
    } else {
        "n/a".into()
    }
}

fn push_smt_point_json(out: &mut String, pt: &SmtPoint) {
    let _ = write!(
        out,
        "{{\"threads\":{},\"barrel_slots\":{},\"family\":",
        pt.threads, pt.barrel_slots
    );
    push_json_str(out, pt.family.name());
    let _ = write!(
        out,
        ",\"phases_per_cycle\":{},\"total_retired\":{},\"total_cycles\":{},\"ipc\":",
        pt.phases_per_cycle, pt.total_retired, pt.total_cycles
    );
    push_json_f64_fixed(out, pt.ipc, 6);
    let _ = write!(
        out,
        ",\"stall_cycles\":{},\"pair_blocked_cycles\":{},\"peak_parked_regs\":{},\"forward_core_j\":",
        pt.stall_cycles, pt.pair_blocked_cycles, pt.peak_parked_regs
    );
    push_json_f64(out, pt.forward_core_j);
    out.push_str(",\"reverse_core_j\":");
    push_json_f64(out, pt.reverse_core_j);
    out.push_str(",\"energy_per_retired_j\":");
    push_json_f64(out, pt.energy_per_retired_j);
    let _ = write!(
        out,
        ",\"tank_input_aj\":{},\"tank_recovered_aj\":{},\"tank_dissipated_aj\":{},\"tank_stored_delta_aj\":{},\"effective_eta\":",
        pt.tank_input_aj, pt.tank_recovered_aj, pt.tank_dissipated_aj, pt.tank_stored_delta_aj
    );
    push_json_f64_fixed(out, pt.effective_eta, 6);
    let _ = write!(
        out,
        ",\"conservation_ok\":{},\"symmetry_ok\":{}}}",
        pt.conservation_ok, pt.symmetry_ok
    );
}

/// Render an [`SmtSweepReport`] as deterministic compact RFC 8259 JSON.
pub fn render_smt_sweep_json(report: &SmtSweepReport) -> String {
    let mut out = String::new();
    out.push_str("{\"schema_version\":");
    push_json_str(&mut out, report.schema_version);
    out.push_str(",\"workload\":");
    push_json_str(&mut out, &report.workload);
    out.push_str(",\"provenance_label\":");
    push_json_str(&mut out, &report.provenance_label);
    out.push_str(",\"clock_hz\":");
    push_json_f64(&mut out, report.clock_hz);
    out.push_str(",\"reference_eta\":");
    push_json_f64_fixed(&mut out, report.reference_eta, 6);
    out.push_str(",\"config\":{\"thread_counts\":[");
    for (idx, &t) in report.config.thread_counts.iter().enumerate() {
        if idx != 0 {
            out.push(',');
        }
        let _ = write!(out, "{t}");
    }
    out.push_str("],\"family\":");
    push_json_str(&mut out, report.config.family.name());
    let _ = write!(
        out,
        ",\"limit_per_thread\":{},\"gating\":",
        report.config.limit_per_thread
    );
    push_json_str(&mut out, gating_key(report.config.gating));
    out.push_str(",\"hold\":");
    push_json_str(&mut out, hold_key(report.config.hold));
    let _ = write!(
        out,
        ",\"dual_issue\":{},\"unfetch\":",
        report.config.dual_issue
    );
    push_json_str(&mut out, unfetch_key(report.config.unfetch));
    let _ = write!(
        out,
        ",\"stagger_stride_turns\":{}}},\"points\":[",
        report.config.stagger_stride_turns
    );
    for (idx, pt) in report.points.iter().enumerate() {
        if idx != 0 {
            out.push(',');
        }
        push_smt_point_json(&mut out, pt);
    }
    out.push_str("]}\n");
    out
}

/// Render an [`SmtSweepReport`] as a deterministic Markdown report with escaped
/// table cells.
pub fn render_smt_sweep_markdown(report: &SmtSweepReport) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "# Multi-Thread Barrel-Core Sweep: {}\n",
        escape_md_cell(&report.workload)
    );
    let _ = writeln!(out, "- Schema: `{}`", escape_md_cell(report.schema_version));
    let _ = writeln!(
        out,
        "- Provenance: {}",
        escape_md_cell(&report.provenance_label)
    );
    let _ = writeln!(
        out,
        "- Family: {} ({} phases), Gating: {}, Hold: `{}`, Dual Issue: {}\n",
        escape_md_cell(report.config.family.name()),
        super::phases_per_cycle(report.config.family),
        gating_label(report.config.gating),
        hold_key(report.config.hold),
        report.config.dual_issue
    );
    let _ = writeln!(
        out,
        "| Threads | Slots | Family | Retired | Cycles | IPC | Stalls | Pair Blocked | Peak Parked | Fwd Core (pJ) | Rev Core (pJ) | E/Retired (pJ) | Effective η | Conservation | Symmetry |"
    );
    let _ = writeln!(
        out,
        "| ---: | ---: | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | --- | --- |"
    );
    for pt in &report.points {
        let _ = writeln!(
            out,
            "| {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} |",
            pt.threads,
            pt.barrel_slots,
            escape_md_cell(pt.family.name()),
            pt.total_retired,
            pt.total_cycles,
            fmt_md_f64(pt.ipc, 1.0, 4),
            pt.stall_cycles,
            pt.pair_blocked_cycles,
            pt.peak_parked_regs,
            fmt_md_f64(pt.forward_core_j, 1e12, 3),
            fmt_md_f64(pt.reverse_core_j, 1e12, 3),
            fmt_md_f64(pt.energy_per_retired_j, 1e12, 4),
            fmt_md_f64(pt.effective_eta, 1.0, 5),
            pt.conservation_ok,
            pt.symmetry_ok
        );
    }
    out
}

fn push_retention_row_json(out: &mut String, row: &RetentionRow) {
    out.push_str("{\"gating\":");
    push_json_str(out, gating_key(row.gating));
    let _ = write!(out, ",\"idle_cycles\":{},\"held_core_j\":", row.idle_cycles);
    push_json_f64(out, row.held_core_j);
    out.push_str(",\"stopped_core_j\":");
    push_json_f64(out, row.stopped_core_j);
    out.push_str(",\"policy_gated_core_j\":");
    push_json_f64(out, row.policy_gated_core_j);
    out.push_str(",\"delta_j\":");
    push_json_f64(out, row.delta_j);
    out.push_str(",\"winner\":");
    push_json_str(out, row.winner.key());
    let _ = write!(out, ",\"wake_verified\":{}}}", row.wake_verified);
}

/// Render a [`RetentionReport`] as deterministic compact RFC 8259 JSON.
pub fn render_retention_json(report: &RetentionReport) -> String {
    let mut out = String::new();
    out.push_str("{\"schema_version\":");
    push_json_str(&mut out, report.schema_version);
    out.push_str(",\"provenance_label\":");
    push_json_str(&mut out, &report.provenance_label);
    out.push_str(",\"clock_hz\":");
    push_json_f64(&mut out, report.clock_hz);
    out.push_str(",\"reference_eta\":");
    push_json_f64_fixed(&mut out, report.reference_eta, 6);
    out.push_str(",\"breakeven_cycles\":");
    push_json_f64_fixed(&mut out, report.breakeven_cycles, 6);
    let _ = write!(
        out,
        ",\"context_bits\":{},\"hold_per_bit_cycle_j\":",
        report.context_bits
    );
    push_json_f64(&mut out, report.hold_per_bit_cycle_j);
    out.push_str(",\"stopped_per_bit_cycle_j\":");
    push_json_f64(&mut out, report.stopped_per_bit_cycle_j);
    out.push_str(",\"restart_charge_per_bit_j\":");
    push_json_f64(&mut out, report.restart_charge_per_bit_j);
    let _ = write!(
        out,
        ",\"crossover_verified\":{},\"rows\":[",
        report.crossover_verified
    );
    for (idx, row) in report.rows.iter().enumerate() {
        if idx != 0 {
            out.push(',');
        }
        push_retention_row_json(&mut out, row);
    }
    out.push_str("]}\n");
    out
}

/// Render a [`RetentionReport`] as a deterministic Markdown report with escaped
/// table cells.
pub fn render_retention_markdown(report: &RetentionReport) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "# Park-at-Peak Retention Policy Breakeven Report\n");
    let _ = writeln!(out, "- Schema: `{}`", escape_md_cell(report.schema_version));
    let _ = writeln!(
        out,
        "- Provenance: {}",
        escape_md_cell(&report.provenance_label)
    );
    let _ = writeln!(
        out,
        "- Exact Breakeven Threshold: {} cycles (crossover verified: {})\n",
        fmt_md_f64(report.breakeven_cycles, 1.0, 3),
        report.crossover_verified
    );
    let _ = writeln!(
        out,
        "| Gating | Idle Cycles | Held Core (pJ) | Stopped Core (pJ) | Gated Core (pJ) | Delta (pJ) | Winner | Wake Verified |"
    );
    let _ = writeln!(
        out,
        "| --- | ---: | ---: | ---: | ---: | ---: | --- | --- |"
    );
    for row in &report.rows {
        let _ = writeln!(
            out,
            "| {} | {} | {} | {} | {} | {} | {} | {} |",
            gating_label(row.gating),
            row.idle_cycles,
            fmt_md_f64(row.held_core_j, 1e12, 3),
            fmt_md_f64(row.stopped_core_j, 1e12, 3),
            fmt_md_f64(row.policy_gated_core_j, 1e12, 3),
            fmt_md_f64(row.delta_j, 1e12, 3),
            escape_md_cell(row.winner.label()),
            row.wake_verified
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_escaping_and_non_finite_guards_follow_rfc8259() {
        let mut s = String::new();
        push_json_str(&mut s, "a\"b\\c\n\r\t\x08\x0c\x00\x1f");
        assert_eq!(s, "\"a\\\"b\\\\c\\n\\r\\t\\b\\f\\u0000\\u001f\"");

        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let mut a = String::new();
            let mut b = String::new();
            push_json_f64(&mut a, bad);
            push_json_f64_fixed(&mut b, bad, 4);
            assert_eq!(a, "null");
            assert_eq!(b, "null");
        }
        let mut neg_zero = String::new();
        push_json_f64_fixed(&mut neg_zero, -0.0, 2);
        assert_eq!(neg_zero, "0.00");
    }

    #[test]
    fn markdown_cell_escaping_neutralizes_table_metacharacters() {
        assert_eq!(
            escape_md_cell("foo|bar\\baz`qux\nline2\rline3"),
            "foo\\|bar\\\\baz\\`qux line2 line3"
        );
    }
}
