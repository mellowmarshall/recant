//! Canonical RFC 8259 JSON and Markdown formatters for [`crate::metrics`].

use std::fmt::Write as _;

use crate::metrics::{ModuleMetrics, ProcMetrics};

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

pub(crate) fn md_escape(s: &str) -> String {
    s.replace('|', "\\|").replace('\n', " ")
}

fn push_proc_json(proc_m: &ProcMetrics, out: &mut String) {
    out.push_str("{\"name\":");
    escape_json_str(&proc_m.name, out);
    let _ = write!(
        out,
        ",\"is_inverse\":{},\"start_pc\":{},\"end_pc\":{},\"block_count\":{},\"instruction_count\":{},\"code_bytes\":{},\"register_pressure_peak\":{},\"distinct_regs_used\":{},\"temp_regs_peak\":{},\"spill_exch_count\":{},\"spill_addr_setup_count\":{},\"spill_total_insns\":{},\"stack_link_insns\":{},\"branch_count\":{},\"call_count\":{},\"uncall_count\":{},\"calls_total\":{},\"stack_frame_words\":{}}}",
        proc_m.is_inverse,
        proc_m.start_pc,
        proc_m.end_pc,
        proc_m.block_count,
        proc_m.instruction_count,
        proc_m.code_bytes,
        proc_m.register_pressure_peak,
        proc_m.distinct_regs_used,
        proc_m.temp_regs_peak,
        proc_m.spill_exch_count,
        proc_m.spill_addr_setup_count,
        proc_m.spill_total_insns,
        proc_m.stack_link_insns,
        proc_m.branch_count,
        proc_m.call_count,
        proc_m.uncall_count,
        proc_m.calls_total,
        proc_m.stack_frame_words,
    );
}

pub(crate) fn push_module_metrics_json(m: &ModuleMetrics, out: &mut String) {
    let _ = write!(
        out,
        "{{\"total_instructions\":{},\"total_code_bytes\":{},\"proc_count\":{},\"total_blocks\":{},\"vars_total\":{},\"resident_vars\":{},\"spilled_vars\":{},\"is_spilled\":{},\"temp_slots\":{},\"stack_frame_words\":{},\"data_mem_words\":{},\"total_mem_words\":{},\"register_pressure_peak\":{},\"total_spill_exch\":{},\"total_spill_addr_setup\":{},\"total_spill_insns\":{},\"total_stack_link_insns\":{},\"total_branch_count\":{},\"total_call_count\":{},\"total_uncall_count\":{},\"procs\":[",
        m.total_instructions,
        m.total_code_bytes,
        m.proc_count,
        m.total_blocks,
        m.vars_total,
        m.resident_vars,
        m.spilled_vars,
        m.is_spilled,
        m.temp_slots,
        m.stack_frame_words,
        m.data_mem_words,
        m.total_mem_words,
        m.register_pressure_peak,
        m.total_spill_exch,
        m.total_spill_addr_setup,
        m.total_spill_insns,
        m.total_stack_link_insns,
        m.total_branch_count,
        m.total_call_count,
        m.total_uncall_count,
    );
    for (idx, proc_m) in m.procs.iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        push_proc_json(proc_m, out);
    }
    out.push_str("]}");
}

impl ModuleMetrics {
    /// Render this backend telemetry report as canonical RFC 8259 JSON.
    pub fn to_json(&self) -> String {
        let mut out = String::with_capacity(1024);
        push_module_metrics_json(self, &mut out);
        out
    }

    /// Render this backend telemetry report as Markdown.
    pub fn to_markdown(&self) -> String {
        let mut out = String::with_capacity(1024);
        let _ = writeln!(out, "# Backend Register-Pressure & Spill Telemetry");
        let _ = writeln!(out);
        let _ = writeln!(
            out,
            "- Total instructions: {} ({} bytes across {} procedure(s), {} block(s))",
            self.total_instructions, self.total_code_bytes, self.proc_count, self.total_blocks,
        );
        let _ = writeln!(
            out,
            "- Variables: {} total ({} resident, {} spilled, layout spilled={})",
            self.vars_total, self.resident_vars, self.spilled_vars, self.is_spilled,
        );
        let _ = writeln!(
            out,
            "- Frame & memory: {} stack-frame words ({} temp slots), {} data words, {} total mem words",
            self.stack_frame_words, self.temp_slots, self.data_mem_words, self.total_mem_words,
        );
        let _ = writeln!(
            out,
            "- Register-pressure peak: {}, spill insns: {} (`EXCH` {}, addr setup {}), branches: {}, calls/uncalls: {}/{}",
            self.register_pressure_peak,
            self.total_spill_insns,
            self.total_spill_exch,
            self.total_spill_addr_setup,
            self.total_branch_count,
            self.total_call_count,
            self.total_uncall_count,
        );
        if !self.procs.is_empty() {
            let _ = writeln!(out);
            let _ = writeln!(out, "## Per-Procedure Breakdown");
            let _ = writeln!(out);
            let _ = writeln!(
                out,
                "| Procedure | Insns | Bytes | Peak Regs | Spill EXCH | Spill Addr | Frame Words | Branches | Calls / Uncalls |"
            );
            let _ = writeln!(out, "|---|---:|---:|---:|---:|---:|---:|---:|---:|");
            for p in &self.procs {
                let _ = writeln!(
                    out,
                    "| `{}` | {} | {} | {} | {} | {} | {} | {} | {} / {} |",
                    md_escape(&p.name),
                    p.instruction_count,
                    p.code_bytes,
                    p.register_pressure_peak,
                    p.spill_exch_count,
                    p.spill_addr_setup_count,
                    p.stack_frame_words,
                    p.branch_count,
                    p.call_count,
                    p.uncall_count,
                );
            }
        }
        out
    }
}
