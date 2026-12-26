//! Canonical RFC 8259 JSON and deterministic Markdown renderers for [`crate::trace_diff`].

use std::fmt::Write as _;

use crate::machine::{Dir, Trap};
use crate::profile_format::{escape_json_str, push_finite_f64};
use crate::trace_diff::{CycleDivergence, DiffField, ReverseRoundtripSummary, TraceDiffReport};

fn dir_str(dir: Dir) -> &'static str {
    match dir {
        Dir::Forward => "forward",
        Dir::Backward => "backward",
    }
}

fn push_opt_trap(trap: Option<Trap>, out: &mut String) {
    match trap {
        Some(t) => escape_json_str(&t.to_string(), out),
        None => out.push_str("null"),
    }
}

fn push_opt_u32(val: Option<u32>, out: &mut String) {
    match val {
        Some(v) => {
            let _ = write!(out, "{v}");
        }
        None => out.push_str("null"),
    }
}

fn md_escape(s: &str) -> String {
    s.replace('|', "\\|")
        .replace(['\r', '\n'], " ")
        .replace('`', "'")
}

fn push_diff_field_json(field: &DiffField, out: &mut String) {
    match field {
        DiffField::Trap { left, right } => {
            out.push_str("{\"kind\":\"trap\",\"left\":");
            push_opt_trap(*left, out);
            out.push_str(",\"right\":");
            push_opt_trap(*right, out);
            out.push('}');
        }
        DiffField::Pc { left, right } => {
            let _ = write!(out, "{{\"kind\":\"pc\",\"left\":{left},\"right\":{right}}}");
        }
        DiffField::Br { left, right } => {
            let _ = write!(
                out,
                "{{\"kind\":\"br\",\"left\":{},\"right\":{}}}",
                *left as i32, *right as i32
            );
        }
        DiffField::Dir { left, right } => {
            out.push_str("{\"kind\":\"dir\",\"left\":");
            escape_json_str(dir_str(*left), out);
            out.push_str(",\"right\":");
            escape_json_str(dir_str(*right), out);
            out.push('}');
        }
        DiffField::RegLen { left, right } => {
            let _ = write!(
                out,
                "{{\"kind\":\"reg_len\",\"left\":{left},\"right\":{right}}}"
            );
        }
        DiffField::Reg { index, left, right } => {
            let _ = write!(
                out,
                "{{\"kind\":\"reg\",\"index\":{index},\"left\":{left},\"right\":{right}}}"
            );
        }
        DiffField::ParkLen { left, right } => {
            let _ = write!(
                out,
                "{{\"kind\":\"park_len\",\"left\":{left},\"right\":{right}}}"
            );
        }
        DiffField::Park { index, left, right } => {
            let _ = write!(
                out,
                "{{\"kind\":\"park\",\"index\":{index},\"left\":{left},\"right\":{right}}}"
            );
        }
        DiffField::MemLen { left, right } => {
            let _ = write!(
                out,
                "{{\"kind\":\"mem_len\",\"left\":{left},\"right\":{right}}}"
            );
        }
        DiffField::Mem { addr, left, right } => {
            let _ = write!(
                out,
                "{{\"kind\":\"mem\",\"addr\":{addr},\"left\":{left},\"right\":{right}}}"
            );
        }
        DiffField::Input {
            left_len,
            right_len,
        } => {
            let _ = write!(
                out,
                "{{\"kind\":\"input\",\"left_len\":{left_len},\"right_len\":{right_len}}}"
            );
        }
        DiffField::Output { index, left, right } => {
            let _ = write!(out, "{{\"kind\":\"output\",\"index\":{index},\"left\":");
            push_opt_u32(*left, out);
            out.push_str(",\"right\":");
            push_opt_u32(*right, out);
            out.push('}');
        }
    }
}

fn push_diff_list_json(fields: &[DiffField], out: &mut String) {
    out.push('[');
    for (idx, f) in fields.iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        push_diff_field_json(f, out);
    }
    out.push(']');
}

fn push_divergence_json(div: &CycleDivergence, out: &mut String) {
    let _ = write!(
        out,
        "{{\"cycle\":{},\"left_pc\":{},\"right_pc\":{},\"truncated\":{},\"fields\":",
        div.cycle, div.left_pc, div.right_pc, div.truncated,
    );
    push_diff_list_json(&div.fields, out);
    out.push('}');
}

fn push_roundtrip_json(rt: &ReverseRoundtripSummary, out: &mut String) {
    let _ = write!(
        out,
        "{{\"left_restored\":{},\"right_restored\":{},\"left_backward_trap\":",
        rt.left_restored, rt.right_restored,
    );
    push_opt_trap(rt.left_backward_trap, out);
    out.push_str(",\"right_backward_trap\":");
    push_opt_trap(rt.right_backward_trap, out);
    out.push_str(",\"left_diffs\":");
    push_diff_list_json(&rt.left_diffs, out);
    out.push_str(",\"right_diffs\":");
    push_diff_list_json(&rt.right_diffs, out);
    out.push('}');
}

fn format_diff_field_md(field: &DiffField) -> String {
    match field {
        DiffField::Trap { left, right } => format!("trap: `{left:?}` vs `{right:?}`"),
        DiffField::Pc { left, right } => format!("pc: `{left}` vs `{right}`"),
        DiffField::Br { left, right } => format!("br: `{}` vs `{}`", *left as i32, *right as i32),
        DiffField::Dir { left, right } => {
            format!("dir: `{}` vs `{}`", dir_str(*left), dir_str(*right))
        }
        DiffField::RegLen { left, right } => format!("reg_len: `{left}` vs `{right}`"),
        DiffField::Reg { index, left, right } => {
            format!("r{index}: `{left:#010x}` vs `{right:#010x}`")
        }
        DiffField::ParkLen { left, right } => format!("park_len: `{left}` vs `{right}`"),
        DiffField::Park { index, left, right } => format!("park[r{index}]: `{left}` vs `{right}`"),
        DiffField::MemLen { left, right } => format!("mem_len: `{left}` vs `{right}`"),
        DiffField::Mem { addr, left, right } => {
            format!("mem[{addr}]: `{left:#010x}` vs `{right:#010x}`")
        }
        DiffField::Input {
            left_len,
            right_len,
        } => format!("input_len: `{left_len}` vs `{right_len}`"),
        DiffField::Output { index, left, right } => {
            format!("output[{index}]: `{left:?}` vs `{right:?}`")
        }
    }
}

impl TraceDiffReport {
    /// Render this trace-diff report as canonical RFC 8259 JSON.
    pub fn to_json(&self) -> String {
        let mut out = String::with_capacity(1024);
        out.push_str("{\"schema_version\":");
        escape_json_str(&self.schema_version, &mut out);
        out.push_str(",\"mode\":");
        escape_json_str(self.mode.name(), &mut out);
        out.push_str(",\"left_label\":");
        escape_json_str(&self.left_label, &mut out);
        out.push_str(",\"right_label\":");
        escape_json_str(&self.right_label, &mut out);
        let _ = write!(
            out,
            ",\"equivalent\":{},\"left_steps\":{},\"right_steps\":{},\"step_delta\":{},\"speedup_ratio\":",
            self.equivalent, self.left_steps, self.right_steps, self.step_delta,
        );
        push_finite_f64(self.speedup_ratio, &mut out);
        out.push_str(",\"left_trap\":");
        push_opt_trap(self.left_trap, &mut out);
        out.push_str(",\"right_trap\":");
        push_opt_trap(self.right_trap, &mut out);
        out.push_str(",\"first_divergence\":");
        match &self.first_divergence {
            Some(div) => push_divergence_json(div, &mut out),
            None => out.push_str("null"),
        }
        let _ = write!(
            out,
            ",\"endpoint_diffs_truncated\":{},\"endpoint_diffs\":",
            self.endpoint_diffs_truncated
        );
        push_diff_list_json(&self.endpoint_diffs, &mut out);
        out.push_str(",\"reverse_roundtrip\":");
        match &self.reverse_roundtrip {
            Some(rt) => push_roundtrip_json(rt, &mut out),
            None => out.push_str("null"),
        }
        out.push('}');
        out
    }

    /// Render this trace-diff report as deterministic Markdown.
    pub fn to_markdown(&self) -> String {
        let mut out = String::with_capacity(1024);
        let verdict = if self.equivalent {
            "EQUIVALENT"
        } else {
            "DIVERGED"
        };
        let left_trap = self
            .left_trap
            .map_or_else(|| "none".to_string(), |t| t.to_string());
        let right_trap = self
            .right_trap
            .map_or_else(|| "none".to_string(), |t| t.to_string());
        let ratio = if self.speedup_ratio.is_finite() {
            self.speedup_ratio
        } else {
            0.0
        };

        let _ = writeln!(
            out,
            "# PISA-T Trace Diff Report ({}, {verdict})",
            self.mode.name()
        );
        let _ = writeln!(out);
        let _ = writeln!(
            out,
            "- Schema version: `{}`",
            md_escape(&self.schema_version)
        );
        let _ = writeln!(
            out,
            "- Comparison: `{}` vs `{}`",
            md_escape(&self.left_label),
            md_escape(&self.right_label),
        );
        let _ = writeln!(
            out,
            "- Steps: {} vs {} (delta {}, ratio {:.4}x)",
            self.left_steps, self.right_steps, self.step_delta, ratio,
        );
        let _ = writeln!(out, "- Traps: `{left_trap}` vs `{right_trap}`");

        if let Some(div) = &self.first_divergence {
            let _ = writeln!(out);
            let _ = writeln!(out, "## First Lockstep Divergence");
            let _ = writeln!(out);
            let _ = writeln!(
                out,
                "- Cycle: {}, left PC: `{}`, right PC: `{}`",
                div.cycle, div.left_pc, div.right_pc
            );
            for field in &div.fields {
                let _ = writeln!(out, "- {}", format_diff_field_md(field));
            }
        }

        if !self.endpoint_diffs.is_empty() {
            let _ = writeln!(out);
            let _ = writeln!(out, "## Endpoint Architectural Differences");
            let _ = writeln!(out);
            for field in &self.endpoint_diffs {
                let _ = writeln!(out, "- {}", format_diff_field_md(field));
            }
        }

        if let Some(rt) = &self.reverse_roundtrip {
            let _ = writeln!(out);
            let _ = writeln!(out, "## Reverse Round-Trip Verification");
            let _ = writeln!(out);
            let _ = writeln!(
                out,
                "- `{}` restored: {} (trap: `{:?}`)",
                md_escape(&self.left_label),
                rt.left_restored,
                rt.left_backward_trap,
            );
            let _ = writeln!(
                out,
                "- `{}` restored: {} (trap: `{:?}`)",
                md_escape(&self.right_label),
                rt.right_restored,
                rt.right_backward_trap,
            );
        }

        out
    }
}
