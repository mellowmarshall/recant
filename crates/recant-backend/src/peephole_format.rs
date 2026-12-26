//! Canonical RFC 8259 JSON and Markdown formatters for [`crate::peephole`].

use std::fmt::Write as _;

use crate::metrics_format::{escape_json_str, push_finite_f64, push_module_metrics_json};
use crate::peephole::{PeepholeCompiled, PeepholeDelta};

pub(crate) fn push_delta_json(delta: &PeepholeDelta, out: &mut String) {
    let _ = write!(
        out,
        "{{\"instructions_before\":{},\"instructions_after\":{},\"instructions_removed\":{},\"pairs_removed\":{},\"spill_exch_before\":{},\"spill_exch_after\":{},\"spill_exch_removed\":{},\"spill_addr_before\":{},\"spill_addr_after\":{},\"spill_addr_removed\":{},\"code_bytes_saved\":{},\"reduction_pct\":",
        delta.instructions_before,
        delta.instructions_after,
        delta.instructions_removed,
        delta.pairs_removed,
        delta.spill_exch_before,
        delta.spill_exch_after,
        delta.spill_exch_removed,
        delta.spill_addr_before,
        delta.spill_addr_after,
        delta.spill_addr_removed,
        delta.code_bytes_saved,
    );
    push_finite_f64(delta.reduction_pct, out);
    out.push_str(",\"by_kind\":{");
    for (idx, (kind, count)) in delta.by_kind().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        escape_json_str(kind.name(), out);
        let _ = write!(out, ":{count}");
    }
    out.push_str("}}");
}

impl PeepholeDelta {
    /// Render this peephole delta summary as canonical RFC 8259 JSON.
    pub fn to_json(&self) -> String {
        let mut out = String::with_capacity(512);
        push_delta_json(self, &mut out);
        out
    }

    /// Render this peephole delta summary as Markdown.
    pub fn to_markdown(&self) -> String {
        let mut out = String::with_capacity(512);
        let pct = if self.reduction_pct.is_finite() {
            self.reduction_pct
        } else {
            0.0
        };
        let _ = writeln!(out, "# Reversible Backend Peephole Delta");
        let _ = writeln!(out);
        let _ = writeln!(
            out,
            "- Instructions: {} -> {} (removed {}, {:.2}%, saved {} bytes)",
            self.instructions_before,
            self.instructions_after,
            self.instructions_removed,
            pct,
            self.code_bytes_saved,
        );
        let _ = writeln!(
            out,
            "- Self-canceling pairs removed: {}",
            self.pairs_removed
        );
        let _ = writeln!(
            out,
            "- Spill EXCH: {} -> {} (removed {})",
            self.spill_exch_before, self.spill_exch_after, self.spill_exch_removed,
        );
        let _ = writeln!(
            out,
            "- Spill addr setup: {} -> {} (removed {})",
            self.spill_addr_before, self.spill_addr_after, self.spill_addr_removed,
        );
        let _ = writeln!(out);
        let _ = writeln!(out, "| Pair Kind | Pairs Removed |");
        let _ = writeln!(out, "|---|---:|");
        for (kind, count) in self.by_kind() {
            if count > 0 {
                let _ = writeln!(out, "| `{}` | {} |", kind.name(), count);
            }
        }
        out
    }
}

impl PeepholeCompiled {
    /// Render this before/after peephole report as canonical RFC 8259 JSON.
    pub fn to_json(&self) -> String {
        let mut out = String::with_capacity(2048);
        out.push_str("{\"delta\":");
        push_delta_json(&self.delta, &mut out);
        out.push_str(",\"before\":");
        push_module_metrics_json(&self.before, &mut out);
        out.push_str(",\"after\":");
        push_module_metrics_json(&self.after, &mut out);
        out.push('}');
        out
    }

    /// Render this before/after peephole report as Markdown.
    pub fn to_markdown(&self) -> String {
        let mut out = self.delta.to_markdown();
        out.push('\n');
        out.push_str(&self.after.to_markdown());
        out
    }
}
