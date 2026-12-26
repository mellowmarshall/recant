#![doc = "Canonical RFC 8259 JSON and Markdown formatters for multi-architecture R-MIR cost reports."]

use super::analyze::{dir_name, refused_code_name};
use super::{
    ArchCostProjection, ArchRankEntry, BlamedRefusal, CostReport, OpBreakdown, OpCostEntry,
    ProcCostBound, ProcCostReport,
};
use crate::cost::CLASSES;
use crate::report_json::{
    md_cell, push_opt_bool, push_opt_f64, push_opt_str, push_opt_usize, push_site, push_str,
    site_label,
};
use std::fmt::Write;

fn push_op_entry(out: &mut String, entry: OpCostEntry) {
    let _ = write!(out, "{{\"count\":{},\"cost\":{}}}", entry.count, entry.cost);
}

fn push_breakdown(out: &mut String, b: OpBreakdown) {
    out.push_str("{\"arithmetic\":");
    push_op_entry(out, b.arithmetic);
    out.push_str(",\"xor_swap\":");
    push_op_entry(out, b.xor_swap);
    out.push_str(",\"control\":");
    push_op_entry(out, b.control);
    out.push_str(",\"memory\":");
    push_op_entry(out, b.memory);
    out.push_str(",\"call_uncall\":");
    push_op_entry(out, b.call_uncall);
    out.push_str(",\"park_wake\":");
    push_op_entry(out, b.park_wake);
    out.push_str(",\"burn\":");
    push_op_entry(out, b.burn);
    out.push_str(",\"io\":");
    push_op_entry(out, b.io);
    out.push('}');
}

fn push_arch_projection(out: &mut String, p: &ArchCostProjection) {
    out.push_str("{\"arch\":");
    push_str(out, p.arch.name());
    out.push_str(",\"provenance\":{\"model_id\":");
    push_str(out, p.provenance.model_id);
    out.push_str(",\"provenance_class\":");
    push_str(out, p.provenance.provenance_class);
    out.push_str(",\"units\":");
    push_str(out, p.provenance.units);
    out.push_str(",\"notes\":");
    push_str(out, p.provenance.notes);
    out.push_str("},\"events\":{");
    for (idx, class_name) in CLASSES.iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        push_str(out, class_name);
        let _ = write!(out, ":{}", p.projection.events.0[idx]);
    }
    let _ = write!(
        out,
        "}},\"event_cost\":{},\"execution_cost\":{},\"weighted_cost\":{},\"burn_penalty\":{},\"reversible_op_cost\":{},\"memory_cost\":{},\"depth\":{},\"hold_cost\":{},\"total_cost\":{},\"breakdown\":",
        p.projection.event_cost,
        p.projection.execution_cost,
        p.projection.weighted_cost,
        p.projection.burn_penalty,
        p.projection.reversible_op_cost,
        p.projection.memory_cost,
        p.projection.depth,
        p.projection.hold_cost,
        p.total_cost
    );
    push_breakdown(out, p.breakdown);
    out.push_str(",\"symbolic\":{\"expression\":");
    push_str(out, &p.symbolic.expression);
    let _ = write!(
        out,
        ",\"var_slots\":{},\"hold_per_slot_step\":{},\"terms\":[",
        p.symbolic.var_slots, p.symbolic.hold_per_slot_step
    );
    for (idx, term) in p.symbolic.terms.iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        out.push_str("{\"category\":");
        push_str(out, term.category);
        let _ = write!(out, ",\"count\":{},\"weight_formula\":", term.count);
        push_str(out, &term.weight_formula);
        let _ = write!(out, ",\"cost\":{}}}", term.cost);
    }
    out.push_str("]}}");
}

fn push_refusal(out: &mut String, r: &BlamedRefusal) {
    out.push_str("{\"kind\":");
    push_str(out, r.kind.as_str());
    out.push_str(",\"site\":");
    push_site(out, r.site);
    out.push_str(",\"callee_index\":");
    push_opt_usize(out, r.callee_index);
    out.push_str(",\"callee_name\":");
    push_opt_str(out, r.callee_name.as_deref());
    out.push_str(",\"direction\":");
    push_opt_str(out, r.direction.map(dir_name));
    out.push_str(",\"refused\":");
    push_opt_str(out, r.refused.map(refused_code_name));
    out.push_str(",\"other_direction_bounded\":");
    push_opt_bool(out, r.other_direction_bounded);
    out.push_str(",\"reason\":");
    push_str(out, &r.reason);
    out.push_str(",\"blamed_ir\":");
    push_opt_str(out, r.blamed_ir.as_deref());
    out.push('}');
}

fn push_ranking(out: &mut String, ranks: &[ArchRankEntry]) {
    out.push('[');
    for (idx, r) in ranks.iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        let _ = write!(out, "{{\"rank\":{},\"arch\":", r.rank);
        push_str(out, r.arch.name());
        let _ = write!(
            out,
            ",\"total_cost\":{},\"weighted_cost\":{},\"execution_cost\":{},\"burn_penalty\":{},\"depth\":{},\"relative_to_best\":",
            r.total_cost, r.weighted_cost, r.execution_cost, r.burn_penalty, r.depth
        );
        push_opt_f64(out, r.relative_to_best);
        out.push('}');
    }
    out.push(']');
}

fn push_proc(out: &mut String, p: &ProcCostReport) {
    out.push_str("{\"proc_index\":");
    push_opt_usize(out, p.proc_index);
    out.push_str(",\"name\":");
    push_str(out, &p.name);
    let _ = write!(
        out,
        ",\"block_count\":{},\"instr_count\":{},\"status\":",
        p.block_count, p.instr_count
    );
    match &p.bound {
        ProcCostBound::Bounded(list) => {
            out.push_str("\"bounded\",\"projections\":[");
            for (idx, arch) in list.iter().enumerate() {
                if idx > 0 {
                    out.push(',');
                }
                push_arch_projection(out, arch);
            }
            out.push_str("],\"ranking\":");
            push_ranking(out, &p.ranking());
            out.push_str(",\"refusal\":null");
        }
        ProcCostBound::Unbounded(r) => {
            out.push_str("\"unbounded\",\"projections\":[],\"ranking\":[],\"refusal\":");
            push_refusal(out, r);
        }
        ProcCostBound::Skipped => {
            out.push_str("\"skipped\",\"projections\":[],\"ranking\":[],\"refusal\":null");
        }
    }
    out.push('}');
}

pub(super) fn render_json(report: &CostReport) -> String {
    let mut out = String::with_capacity(2048);
    out.push_str("{\"schema\":");
    push_str(&mut out, report.schema);
    out.push_str(",\"module_name\":");
    push_str(&mut out, &report.module_name);
    let _ = write!(
        out,
        ",\"var_count\":{},\"proc_count\":{},\"wf_valid\":{},\"main_bounded\":{},\"all_bounded\":{},\"bounded_proc_count\":{},\"unbounded_proc_count\":{},\"provenance\":{{\"kind\":",
        report.var_count,
        report.proc_count,
        report.wf_valid,
        report.main_bounded(),
        report.all_bounded(),
        report.bounded_proc_count(),
        report.unbounded_proc_count(),
    );
    push_str(&mut out, report.provenance.kind);
    let _ = write!(
        out,
        ",\"measured_hardware_energy\":{},\"disclaimer\":",
        report.provenance.measured_hardware_energy
    );
    push_str(&mut out, report.provenance.disclaimer);
    out.push_str("},\"ranking_rule\":");
    push_str(&mut out, report.ranking_rule);
    out.push_str(",\"wf_errors\":[");
    for (idx, err) in report.wf_errors.iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        out.push_str("{\"proc\":");
        push_str(&mut out, &err.proc);
        out.push_str(",\"block\":");
        push_opt_usize(&mut out, err.block);
        out.push_str(",\"message\":");
        push_str(&mut out, &err.msg);
        out.push('}');
    }
    out.push_str("],\"main_ranking\":");
    push_ranking(&mut out, &report.main_ranking);
    out.push_str(",\"main\":");
    push_proc(&mut out, &report.main);
    out.push_str(",\"procs\":[");
    for (idx, p) in report.procs.iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        push_proc(&mut out, p);
    }
    out.push_str("]}");
    out
}

fn append_proc_markdown(out: &mut String, p: &ProcCostReport) {
    let _ = writeln!(
        out,
        "\n### Procedure `{}` (blocks: {}, instrs: {})\n",
        md_cell(&p.name),
        p.block_count,
        p.instr_count
    );
    match &p.bound {
        ProcCostBound::Unbounded(r) => {
            let _ = writeln!(
                out,
                "- Status: **UNBOUNDED** (`{}` at `{}`)",
                r.kind.as_str(),
                site_label(r.site)
            );
            let _ = writeln!(out, "- Reason: {}", md_cell(&r.reason));
            if let Some(refused) = r.refused {
                let _ = writeln!(
                    out,
                    "- Recursion Rule Refusal: `{}` (direction: `{}`, other_direction_bounded: `{}`)",
                    refused_code_name(refused),
                    r.direction.map_or("unknown", dir_name),
                    r.other_direction_bounded.unwrap_or(false)
                );
            }
            if let Some(ir) = &r.blamed_ir {
                let _ = writeln!(out, "- Blamed R-MIR: `{}`", md_cell(ir));
            }
        }
        ProcCostBound::Skipped => {
            let _ = writeln!(out, "- Status: skipped (module failed well-formedness).");
        }
        ProcCostBound::Bounded(list) if list.is_empty() => {
            let _ = writeln!(out, "- Status: bounded (no target cost models supplied).");
        }
        ProcCostBound::Bounded(list) => {
            let _ = writeln!(
                out,
                "| Arch | Model ID | Total | Weighted | Exec | Hold | Burn | Depth | Arith | XOR/Swap | Ctrl | Mem | Call/Uncall | Park/Wake |"
            );
            let _ = writeln!(
                out,
                "| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |"
            );
            for a in list {
                let b = a.breakdown;
                let _ = writeln!(
                    out,
                    "| `{}` | `{}` | {} | {} | {} | {} | {} | {} | {} ({}) | {} ({}) | {} ({}) | {} ({}) | {} ({}) | {} ({}) |",
                    a.arch.name(),
                    a.provenance.model_id,
                    a.total_cost,
                    a.projection.weighted_cost,
                    a.projection.execution_cost,
                    a.projection.hold_cost,
                    a.projection.burn_penalty,
                    a.projection.depth,
                    b.arithmetic.cost,
                    b.arithmetic.count,
                    b.xor_swap.cost,
                    b.xor_swap.count,
                    b.control.cost,
                    b.control.count,
                    b.memory.cost,
                    b.memory.count,
                    b.call_uncall.cost,
                    b.call_uncall.count,
                    b.park_wake.cost,
                    b.park_wake.count,
                );
            }
            let _ = writeln!(out);
            for a in list {
                let _ = writeln!(
                    out,
                    "- `{}` symbolic: `{}`",
                    a.arch.name(),
                    md_cell(&a.symbolic.expression)
                );
            }
        }
    }
}

pub(super) fn render_markdown(report: &CostReport) -> String {
    let mut out = String::with_capacity(2048);
    let _ = writeln!(
        out,
        "# Multi-Architecture Static Cost Projection Report: `{}`\n",
        md_cell(&report.module_name)
    );
    let _ = writeln!(
        out,
        "> **Provenance (`{}`):** {} (`measured_hardware_energy = {}`)\n",
        report.provenance.kind,
        report.provenance.disclaimer,
        report.provenance.measured_hardware_energy
    );
    let _ = writeln!(
        out,
        "- Schema: `{}`\n- Variables: `{}` | Procedures: `{}` (bounded: `{}`, unbounded: `{}`)\n- Well-Formed: `{}` | Main Bounded: `{}` | All Bounded: `{}`\n- Ranking Tie-Breaker: `{}`",
        report.schema,
        report.var_count,
        report.proc_count,
        report.bounded_proc_count(),
        report.unbounded_proc_count(),
        report.wf_valid,
        report.main_bounded(),
        report.all_bounded(),
        report.ranking_rule,
    );

    if !report.wf_errors.is_empty() {
        let _ = writeln!(out, "\n## Well-Formedness Errors\n");
        for err in &report.wf_errors {
            let _ = writeln!(out, "- {}", md_cell(&err.to_string()));
        }
    }

    if !report.main_ranking.is_empty() {
        let _ = writeln!(out, "\n## Architecture Ranking (`main`)\n");
        let _ = writeln!(
            out,
            "| Rank | Arch | Total Cost | Weighted Cost | Exec Cost | Burn Penalty | Active Depth | Relative to Best |"
        );
        let _ = writeln!(
            out,
            "| ---: | --- | ---: | ---: | ---: | ---: | ---: | ---: |"
        );
        for r in &report.main_ranking {
            let rel = match r.relative_to_best {
                Some(v) if v.is_finite() => format!("{v:.3}x"),
                _ => "n/a".to_string(),
            };
            let _ = writeln!(
                out,
                "| {} | `{}` | {} | {} | {} | {} | {} | {} |",
                r.rank,
                r.arch.name(),
                r.total_cost,
                r.weighted_cost,
                r.execution_cost,
                r.burn_penalty,
                r.depth,
                rel,
            );
        }
    }

    let _ = writeln!(out, "\n## Per-Procedure Projections");
    append_proc_markdown(&mut out, &report.main);
    for p in &report.procs {
        append_proc_markdown(&mut out, p);
    }
    out
}
