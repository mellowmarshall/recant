//! Canonical RFC 8259 JSON and Markdown formatters for [`crate::profile`].

use std::fmt::Write as _;

use crate::machine::{Dir, Trap};
use crate::profile::{
    HotPc, HotProc, MemoryProfile, OpcodeHistogram, ProfileReport, ProfileSymmetryReport,
    SymmetryMismatch,
};

pub(crate) fn escape_json_str(s: &str, out: &mut String) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{0008}' => out.push_str("\\b"),
            '\u{000c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if u32::from(c) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

pub(crate) fn push_finite_f64(val: f64, out: &mut String) {
    let clean = if val.is_finite() && val != 0.0 {
        val
    } else {
        0.0
    };
    let _ = write!(out, "{clean:.4}");
}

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

fn push_opt_str(val: Option<&str>, out: &mut String) {
    match val {
        Some(s) => escape_json_str(s, out),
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

fn push_histogram_json(hist: &OpcodeHistogram, out: &mut String) {
    out.push('{');
    for (idx, (class, count)) in hist.entries().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        escape_json_str(class.name(), out);
        let _ = write!(out, ":{count}");
    }
    out.push('}');
}

fn push_memory_json(mem: &MemoryProfile, out: &mut String) {
    let _ = write!(
        out,
        "{{\"total_accesses\":{},\"exch_count\":{},\"mxor_count\":{},\"touched_words\":{},\"written_words\":{},\"max_address_accessed\":",
        mem.total_accesses, mem.exch_count, mem.mxor_count, mem.touched_words, mem.written_words,
    );
    push_opt_u32(mem.max_address_accessed, out);
    let _ = write!(
        out,
        ",\"stack_high_water\":{},\"stack_depth_high_water\":{},\"mem_capacity_words\":{}}}",
        mem.stack_high_water, mem.stack_depth_high_water, mem.mem_capacity_words,
    );
}

fn push_hot_pc_json(pc: &HotPc, out: &mut String) {
    let _ = write!(
        out,
        "{{\"pc\":{},\"count\":{},\"share_pct\":",
        pc.pc, pc.count
    );
    push_finite_f64(pc.share_pct, out);
    out.push_str(",\"opcode_class\":");
    escape_json_str(pc.opcode_class.name(), out);
    out.push_str(",\"disasm\":");
    escape_json_str(&pc.disasm, out);
    out.push_str(",\"proc\":");
    push_opt_str(pc.proc_name.as_deref(), out);
    out.push('}');
}

fn push_hot_proc_json(proc_entry: &HotProc, out: &mut String) {
    out.push_str("{\"name\":");
    escape_json_str(&proc_entry.name, out);
    let _ = write!(
        out,
        ",\"start_pc\":{},\"end_pc\":{},\"steps\":{},\"share_pct\":",
        proc_entry.start_pc, proc_entry.end_pc, proc_entry.steps,
    );
    push_finite_f64(proc_entry.share_pct, out);
    let _ = write!(
        out,
        ",\"unique_pcs_executed\":{}}}",
        proc_entry.unique_pcs_executed
    );
}

fn push_mismatch_json(m: &SymmetryMismatch, out: &mut String) {
    out.push_str("{\"kind\":");
    escape_json_str(&m.kind, out);
    out.push_str(",\"detail\":");
    escape_json_str(&m.detail, out);
    out.push('}');
}

fn push_report_json(report: &ProfileReport, out: &mut String) {
    out.push_str("{\"dir\":");
    escape_json_str(dir_str(report.dir), out);
    let _ = write!(
        out,
        ",\"total_steps\":{},\"attempted_steps\":{},\"stop_trap\":",
        report.total_steps, report.attempted_steps
    );
    push_opt_trap(report.stop_trap, out);
    let _ = write!(
        out,
        ",\"final_pc\":{},\"final_br\":{},\"peak_parked\":{},\"final_parked\":{},\"program_words\":{},\"unique_pcs_executed\":{},\"hot_pcs_truncated\":{},\"hot_procs_truncated\":{},\"opcode_histogram\":",
        report.final_pc,
        report.final_br as i32,
        report.peak_parked,
        report.final_parked,
        report.program_words,
        report.unique_pcs_executed,
        report.hot_pcs_truncated,
        report.hot_procs_truncated,
    );
    push_histogram_json(&report.histogram, out);
    out.push_str(",\"memory\":");
    push_memory_json(&report.memory, out);
    out.push_str(",\"hot_pcs\":[");
    for (idx, item) in report.hot_pcs.iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        push_hot_pc_json(item, out);
    }
    out.push_str("],\"hot_procs\":[");
    for (idx, item) in report.hot_procs.iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        push_hot_proc_json(item, out);
    }
    out.push_str("]}");
}

fn md_escape(s: &str) -> String {
    s.replace('|', "\\|").replace('\n', " ")
}

impl ProfileReport {
    /// Render this profile report as canonical RFC 8259 JSON.
    pub fn to_json(&self) -> String {
        let mut out = String::with_capacity(1024);
        push_report_json(self, &mut out);
        out
    }

    /// Render this profile report as a Markdown hotspot summary.
    pub fn to_markdown(&self) -> String {
        let mut out = String::with_capacity(1024);
        let trap_label = self
            .stop_trap
            .map_or_else(|| "none".to_string(), |t| t.to_string());
        let max_addr = self
            .memory
            .max_address_accessed
            .map_or_else(|| "none".to_string(), |a| a.to_string());
        let _ = writeln!(out, "# PISA-T Execution Profile ({})", dir_str(self.dir));
        let _ = writeln!(out);
        let _ = writeln!(out, "- Completed steps: {}", self.total_steps);
        let _ = writeln!(out, "- Attempted steps: {}", self.attempted_steps);
        let _ = writeln!(out, "- Stop trap: `{trap_label}`");
        let _ = writeln!(
            out,
            "- Final PC / BR: `{}` / `{}`",
            self.final_pc, self.final_br as i32
        );
        let _ = writeln!(
            out,
            "- Unique PCs executed: {} / {} words",
            self.unique_pcs_executed, self.program_words
        );
        let _ = writeln!(
            out,
            "- Memory accesses: {} (`EXCH` {}, `MXOR` {}), touched words {}, written words {}, max addr `{}`",
            self.memory.total_accesses,
            self.memory.exch_count,
            self.memory.mxor_count,
            self.memory.touched_words,
            self.memory.written_words,
            max_addr,
        );
        let _ = writeln!(
            out,
            "- Stack high-water (`r30`): {} (depth {}), peak parked regs: {}",
            self.memory.stack_high_water, self.memory.stack_depth_high_water, self.peak_parked,
        );
        let _ = writeln!(out);
        let _ = writeln!(out, "## Opcode-Class Histogram");
        let _ = writeln!(out);
        let _ = writeln!(out, "| Class | Count | Share (%) |");
        let _ = writeln!(out, "|---|---:|---:|");
        for (class, count) in self.histogram.entries() {
            let pct = self.histogram.share_pct(class);
            let clean = if pct.is_finite() { pct } else { 0.0 };
            let _ = writeln!(out, "| `{}` | {} | {:.2} |", class.name(), count, clean);
        }
        if !self.hot_procs.is_empty() {
            let _ = writeln!(out);
            let _ = writeln!(out, "## Hot Procedures");
            let _ = writeln!(out);
            let _ = writeln!(
                out,
                "| Procedure | PC Range | Steps | Share (%) | Unique PCs |"
            );
            let _ = writeln!(out, "|---|---|---:|---:|---:|");
            for p in &self.hot_procs {
                let pct = if p.share_pct.is_finite() {
                    p.share_pct
                } else {
                    0.0
                };
                let _ = writeln!(
                    out,
                    "| `{}` | `{}..{}` | {} | {:.2} | {} |",
                    md_escape(&p.name),
                    p.start_pc,
                    p.end_pc,
                    p.steps,
                    pct,
                    p.unique_pcs_executed,
                );
            }
        }
        if !self.hot_pcs.is_empty() {
            let _ = writeln!(out);
            let _ = writeln!(out, "## Hot PCs");
            let _ = writeln!(out);
            let _ = writeln!(
                out,
                "| PC | Procedure | Class | Instruction | Count | Share (%) |"
            );
            let _ = writeln!(out, "|---:|---|---|---|---:|---:|");
            for item in &self.hot_pcs {
                let pct = if item.share_pct.is_finite() {
                    item.share_pct
                } else {
                    0.0
                };
                let proc_col = item.proc_name.as_deref().unwrap_or("-");
                let _ = writeln!(
                    out,
                    "| {} | `{}` | `{}` | `{}` | {} | {:.2} |",
                    item.pc,
                    md_escape(proc_col),
                    item.opcode_class.name(),
                    md_escape(&item.disasm),
                    item.count,
                    pct,
                );
            }
        }
        out
    }
}

impl ProfileSymmetryReport {
    /// Render this forward-vs-reverse symmetry report as canonical RFC 8259 JSON.
    pub fn to_json(&self) -> String {
        let mut out = String::with_capacity(2048);
        let _ = write!(
            out,
            "{{\"symmetric\":{},\"steps_symmetric\":{},\"histogram_symmetric\":{},\"hot_pcs_symmetric\":{},\"regs_restored\":{},\"mem_restored\":{},\"park_restored\":{},\"pc_br_restored\":{},\"mismatches\":[",
            self.symmetric,
            self.steps_symmetric,
            self.histogram_symmetric,
            self.hot_pcs_symmetric,
            self.regs_restored,
            self.mem_restored,
            self.park_restored,
            self.pc_br_restored,
        );
        for (idx, m) in self.mismatches.iter().enumerate() {
            if idx > 0 {
                out.push(',');
            }
            push_mismatch_json(m, &mut out);
        }
        out.push_str("],\"forward\":");
        push_report_json(&self.forward, &mut out);
        out.push_str(",\"backward\":");
        push_report_json(&self.backward, &mut out);
        out.push('}');
        out
    }

    /// Render this symmetry report as Markdown.
    pub fn to_markdown(&self) -> String {
        let mut out = String::with_capacity(1024);
        let verdict = if self.symmetric { "PASS" } else { "FAIL" };
        let _ = writeln!(out, "# Reversible Execution Symmetry Report ({verdict})");
        let _ = writeln!(out);
        let _ = writeln!(
            out,
            "- Forward / Backward steps: {} / {} (symmetric: {})",
            self.forward.total_steps, self.backward.total_steps, self.steps_symmetric
        );
        let _ = writeln!(out, "- Histogram symmetric: {}", self.histogram_symmetric);
        let _ = writeln!(out, "- Hot PCs symmetric: {}", self.hot_pcs_symmetric);
        let _ = writeln!(
            out,
            "- State restored: regs={}, mem={}, park={}, pc_br={}",
            self.regs_restored, self.mem_restored, self.park_restored, self.pc_br_restored
        );
        if !self.mismatches.is_empty() {
            let _ = writeln!(out);
            let _ = writeln!(out, "## Mismatches");
            let _ = writeln!(out);
            for m in &self.mismatches {
                let _ = writeln!(out, "- `{}`: {}", md_escape(&m.kind), md_escape(&m.detail));
            }
        }
        out
    }
}
