#![doc = "Canonical RFC 8259 JSON and Markdown formatters for R-MIR charge-lifecycle audit certificates."]

use super::{ChargeAudit, ChargeSite, ProcChargeSummary, RoundtripCheck, RoundtripOutcome};
use crate::report_json::{
    md_cell, push_f64, push_opt_f64, push_opt_str, push_opt_u64, push_opt_usize, push_site,
    push_str, push_u32_slice, site_label,
};
use std::fmt::Write;

fn push_site_record(out: &mut String, s: &ChargeSite) {
    out.push_str("{\"proc_index\":");
    push_opt_usize(out, s.proc_index);
    out.push_str(",\"proc_name\":");
    push_str(out, &s.proc_name);
    let _ = write!(
        out,
        ",\"block\":{},\"instr_index\":{},\"kind\":",
        s.block, s.instr_index
    );
    push_str(out, s.kind.as_str());
    out.push_str(",\"group\":");
    push_str(out, s.kind.group());
    out.push_str(",\"slot\":");
    push_opt_usize(out, s.slot);
    out.push_str(",\"var_name\":");
    push_opt_str(out, s.var_name.as_deref());
    let _ = write!(
        out,
        ",\"src_value\":{},\"dst_value\":{},\"instruction\":",
        s.src_value, s.dst_value
    );
    push_str(out, &s.instruction);
    out.push('}');
}

fn push_proc_summary(out: &mut String, p: &ProcChargeSummary) {
    out.push_str("{\"proc_index\":");
    push_opt_usize(out, p.proc_index);
    out.push_str(",\"name\":");
    push_str(out, &p.name);
    let _ = write!(
        out,
        ",\"ssa_value_count\":{},\"clean_exit_values\":{},\"all_values_clean\":{},\"summary_settled\":{},\"reversible_ops\":{},\"burn_ops\":{},\"park_ops\":{},\"wake_ops\":{},\"io_ops\":{},\"worst_case_burn_words\":",
        p.ssa_value_count,
        p.clean_exit_values,
        p.all_values_clean,
        p.summary_settled,
        p.reversible_ops,
        p.burn_ops,
        p.park_ops,
        p.wake_ops,
        p.io_ops,
    );
    push_opt_u64(out, p.worst_case_burn_words);
    out.push_str(",\"burn_unbounded_reason\":");
    push_opt_str(out, p.burn_unbounded_reason.as_deref());
    out.push_str(",\"var_rules\":[");
    for (idx, rule) in p.var_rules.iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        let _ = write!(out, "{{\"slot\":{},\"var_name\":", rule.slot);
        push_str(out, &rule.var_name);
        out.push_str(",\"call_need\":");
        push_str(out, &rule.call_need);
        out.push_str(",\"call_gives\":");
        push_str(out, &rule.call_gives);
        out.push_str(",\"uncall_need\":");
        push_str(out, &rule.uncall_need);
        out.push_str(",\"uncall_gives\":");
        push_str(out, &rule.uncall_gives);
        let _ = write!(out, ",\"borrowed\":{}}}", rule.borrowed);
    }
    out.push_str("]}");
}

fn push_roundtrip(out: &mut String, rt: &RoundtripCheck) {
    out.push_str("{\"initial_store\":");
    push_u32_slice(out, &rt.initial_store);
    let _ = write!(
        out,
        ",\"step_limit\":{},\"forward_steps\":{},\"backward_steps\":{},\"inverse_module_steps\":{},\"parity_verified\":{},\"forward_result\":",
        rt.step_limit,
        rt.forward_steps,
        rt.backward_steps,
        rt.inverse_module_steps,
        rt.parity_verified
    );
    match &rt.forward_result {
        Some(words) => push_u32_slice(out, words),
        None => out.push_str("null"),
    }
    out.push_str(",\"outcome\":{\"kind\":");
    push_str(out, rt.outcome.kind_str());
    match &rt.outcome {
        RoundtripOutcome::Matched
        | RoundtripOutcome::SkippedMalformed
        | RoundtripOutcome::InverseMalformed => {}
        RoundtripOutcome::ForwardStopped { stop } => {
            out.push_str(",\"stop\":");
            push_str(out, stop.name());
        }
        RoundtripOutcome::BackwardStopped { stop, inverse_stop } => {
            out.push_str(",\"stop\":");
            push_str(out, stop.name());
            out.push_str(",\"inverse_stop\":");
            push_opt_str(out, inverse_stop.map(|s| s.name()));
        }
        RoundtripOutcome::Mismatch {
            expected,
            actual,
            inverse_actual,
        } => {
            out.push_str(",\"expected\":");
            push_u32_slice(out, expected);
            out.push_str(",\"actual\":");
            push_u32_slice(out, actual);
            out.push_str(",\"inverse_actual\":");
            match inverse_actual {
                Some(w) => push_u32_slice(out, w),
                None => out.push_str("null"),
            }
        }
        RoundtripOutcome::InvalidStoreWidth {
            expected_min,
            provided,
        } => {
            let _ = write!(
                out,
                ",\"expected_min\":{expected_min},\"provided\":{provided}"
            );
        }
    }
    out.push_str("}}");
}

pub(super) fn render_json(audit: &ChargeAudit) -> String {
    let mut out = String::with_capacity(2048);
    out.push_str("{\"schema\":");
    push_str(&mut out, audit.schema);
    out.push_str(",\"module_name\":");
    push_str(&mut out, &audit.module_name);
    let _ = write!(
        out,
        ",\"var_count\":{},\"proc_count\":{},\"classification\":",
        audit.var_count, audit.proc_count
    );
    push_str(&mut out, audit.classification.as_str());
    out.push_str(",\"classification_reason\":");
    push_str(&mut out, &audit.classification_reason);
    let _ = write!(
        out,
        ",\"sound\":{},\"wf_valid\":{},\"park_valid\":{},\"wf_violations\":[",
        audit.is_sound(),
        audit.wf_valid,
        audit.park_valid
    );
    for (idx, v) in audit.wf_violations.iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        out.push_str("{\"proc\":");
        push_str(&mut out, &v.proc);
        out.push_str(",\"block\":");
        push_opt_usize(&mut out, v.block);
        out.push_str(",\"message\":");
        push_str(&mut out, &v.message);
        out.push('}');
    }
    out.push_str("],\"park_violations\":[");
    for (idx, v) in audit.park_violations.iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        out.push_str("{\"code_id\":");
        push_str(&mut out, &v.code_id);
        out.push_str(",\"code_name\":");
        push_str(&mut out, &v.code_name);
        out.push_str(",\"proc_index\":");
        push_opt_usize(&mut out, v.proc_index);
        out.push_str(",\"proc_name\":");
        push_str(&mut out, &v.proc_name);
        out.push_str(",\"site\":");
        push_site(&mut out, v.site);
        out.push_str(",\"message\":");
        push_str(&mut out, &v.message);
        out.push('}');
    }
    out.push_str("],\"sites\":[");
    for (idx, s) in audit.sites.iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        push_site_record(&mut out, s);
    }
    let r = &audit.op_ratios;
    let _ = write!(
        out,
        "],\"op_ratios\":{{\"reversible_data_ops\":{},\"memory_ops\":{},\"call_ops\":{},\"park_wake_ops\":{},\"reversible_ops\":{},\"burn_ops\":{},\"erased_bits\":{},\"io_ops\":{},\"total_ops\":{},\"reversible_fraction\":",
        r.reversible_data_ops,
        r.memory_ops,
        r.call_ops,
        r.park_wake_ops,
        r.reversible_ops,
        r.burn_ops,
        r.erased_bits,
        r.io_ops,
        r.total_ops,
    );
    push_f64(&mut out, r.reversible_fraction);
    out.push_str(",\"burn_fraction\":");
    push_f64(&mut out, r.burn_fraction);
    out.push_str(",\"reversible_to_burn_ratio\":");
    push_opt_f64(&mut out, r.reversible_to_burn_ratio);
    out.push_str(",\"worst_case_burn_words\":");
    push_opt_u64(&mut out, r.worst_case_burn_words);
    out.push_str(",\"worst_case_erased_bits\":");
    push_opt_u64(&mut out, r.worst_case_erased_bits);
    let inv = audit.involution;
    let _ = write!(
        out,
        "}},\"involution\":{{\"module_ir_equal\":{},\"module_text_equal\":{},\"all_procs_ir_equal\":{},\"inverse_wf_valid\":{},\"inverse_park_valid\":{},\"holds\":{}}},\"roundtrip\":",
        inv.module_ir_equal,
        inv.module_text_equal,
        inv.all_procs_ir_equal,
        inv.inverse_wf_valid,
        inv.inverse_park_valid,
        inv.holds,
    );
    match &audit.roundtrip {
        Some(rt) => push_roundtrip(&mut out, rt),
        None => out.push_str("null"),
    }
    out.push_str(",\"main\":");
    push_proc_summary(&mut out, &audit.main);
    out.push_str(",\"procs\":[");
    for (idx, p) in audit.procs.iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        push_proc_summary(&mut out, p);
    }
    out.push_str("]}");
    out
}

pub(super) fn render_markdown(audit: &ChargeAudit) -> String {
    let mut out = String::with_capacity(2048);
    let _ = writeln!(
        out,
        "# Static Charge-Lifecycle & Inversion Audit Certificate: `{}`\n",
        md_cell(&audit.module_name)
    );
    let _ = writeln!(
        out,
        "- Schema: `{}`\n- Classification: **`{}`** ({})\n- Well-Formed: `{}` | Park-Sound: `{}` | Involution Holds: `{}`\n- Variables: `{}` | Procedures: `{}`",
        audit.schema,
        audit.classification.as_str(),
        md_cell(&audit.classification_reason),
        audit.wf_valid,
        audit.park_valid,
        audit.involution.holds,
        audit.var_count,
        audit.proc_count,
    );

    let r = &audit.op_ratios;
    let ratio_text = match r.reversible_to_burn_ratio {
        Some(v) if v.is_finite() => format!("{v:.3}:1"),
        _ => "inf (zero burns)".to_string(),
    };
    let _ = writeln!(out, "\n## Reversible vs. Burn Operation Ratios\n");
    let _ = writeln!(
        out,
        "| Reversible Ops | Data | Memory | Call/Uncall | Park/Wake | Burn Ops | Erased Bits | I/O Ops | Reversible Share | Rev:Burn Ratio | Worst-Case Burn Words |"
    );
    let _ = writeln!(
        out,
        "| ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |"
    );
    let _ = writeln!(
        out,
        "| {} | {} | {} | {} | {} | {} | {} | {} | {:.2}% | {} | {} |",
        r.reversible_ops,
        r.reversible_data_ops,
        r.memory_ops,
        r.call_ops,
        r.park_wake_ops,
        r.burn_ops,
        r.erased_bits,
        r.io_ops,
        r.reversible_fraction * 100.0,
        ratio_text,
        r.worst_case_burn_words.map_or_else(
            || {
                if audit.wf_valid {
                    "unbounded".to_string()
                } else {
                    "n/a".to_string()
                }
            },
            |w| w.to_string(),
        ),
    );

    if !audit.wf_violations.is_empty() {
        let _ = writeln!(out, "\n## Well-Formedness Violations\n");
        for v in &audit.wf_violations {
            let blk = v
                .block
                .map_or_else(|| "proc".to_string(), |b| format!("block {b}"));
            let _ = writeln!(
                out,
                "- `{}` ({blk}): {}",
                md_cell(&v.proc),
                md_cell(&v.message)
            );
        }
    }

    if !audit.park_violations.is_empty() {
        let _ = writeln!(out, "\n## Park-Flag & Charge Violations\n");
        for v in &audit.park_violations {
            let _ = writeln!(
                out,
                "- `{}` `{}` at `{}` `{}`: {}",
                md_cell(&v.code_id),
                md_cell(&v.code_name),
                md_cell(&v.proc_name),
                site_label(v.site),
                md_cell(&v.message)
            );
        }
    }

    let _ = writeln!(out, "\n## Park / Wake / Burn Site Inventory\n");
    if audit.sites.is_empty() {
        let _ = writeln!(out, "No `park`, `wake`, or `burn` sites in this module.");
    } else {
        let _ = writeln!(
            out,
            "| Proc | Block | Instr | Kind | Slot | Variable | Instruction |"
        );
        let _ = writeln!(out, "| --- | ---: | ---: | --- | ---: | --- | --- |");
        for s in &audit.sites {
            let slot = s
                .slot
                .map_or_else(|| "?".to_string(), |idx| idx.to_string());
            let var = s.var_name.as_deref().unwrap_or("?");
            let _ = writeln!(
                out,
                "| `{}` | {} | {} | `{}` | {} | `{}` | `{}` |",
                md_cell(&s.proc_name),
                s.block,
                s.instr_index,
                s.kind.as_str(),
                slot,
                md_cell(var),
                md_cell(&s.instruction),
            );
        }
    }

    let _ = writeln!(out, "\n## Per-Procedure Charge Summaries\n");
    let _ = writeln!(
        out,
        "| Proc | SSA Values | Clean Exit | Settled | Reversible | Burn | Park | Wake | Worst Burn Words |"
    );
    let _ = writeln!(
        out,
        "| --- | ---: | ---: | --- | ---: | ---: | ---: | ---: | ---: |"
    );
    for p in std::iter::once(&audit.main).chain(audit.procs.iter()) {
        let _ = writeln!(
            out,
            "| `{}` | {} | {} | `{}` | {} | {} | {} | {} | {} |",
            md_cell(&p.name),
            p.ssa_value_count,
            p.clean_exit_values,
            p.summary_settled,
            p.reversible_ops,
            p.burn_ops,
            p.park_ops,
            p.wake_ops,
            p.worst_case_burn_words
                .map_or_else(|| "n/a".to_string(), |w| w.to_string()),
        );
    }

    let inv = audit.involution;
    let _ = writeln!(out, "\n## Involution & Roundtrip Verification\n");
    let _ = writeln!(
        out,
        "- `invert(invert(m)) == m` (IR): `{}` | (Text): `{}` | All table procs involutive: `{}`\n- `invert(m)` well-formed: `{}` | `invert(m)` park-sound: `{}`",
        inv.module_ir_equal,
        inv.module_text_equal,
        inv.all_procs_ir_equal,
        inv.inverse_wf_valid,
        inv.inverse_park_valid,
    );
    if let Some(rt) = &audit.roundtrip {
        let _ = writeln!(
            out,
            "- Bounded roundtrip (`step_limit = {}`): outcome = `{}`, parity_verified = `{}`, steps (fwd={}, bwd={}, inv_fwd={})",
            rt.step_limit,
            rt.outcome.kind_str(),
            rt.parity_verified,
            rt.forward_steps,
            rt.backward_steps,
            rt.inverse_module_steps,
        );
    }
    out
}
