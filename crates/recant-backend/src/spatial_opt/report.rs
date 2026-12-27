#![doc = "Deterministic comparisons of measured emulator steps and modeled switching activity."]

use crate::metrics_format::escape_json_str;
use recant_mir::spatial::SchedulePolicy;
use std::fmt::Write;

/// Relative switching model following the active-symbol convention used by
/// recant-energy's adiabatic model. One unit represents one rail pulse.
pub const PROVENANCE: &str = "[I] UNCALIBRATED relative switching energy. Each successful fstep or bstep drives one 32-bit stage, with one rail pulse per bit for 2LAL and two for S2LAL. Excludes clocks, leakage, memory and links. No hardware measurements.";

/// Counts for one specialized binary.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Metrics {
    /// Encoded instructions including HALT.
    pub instructions: usize,
    /// Successful forward steps, excluding the stopping attempt.
    pub fstep: usize,
    /// Successful reverse steps, zero for a refused reversal.
    pub bstep: usize,
    /// Physical EXCH-RAM allocation including receipts.
    pub ram_words: usize,
}

impl Metrics {
    /// Relative 2LAL switching energy in active rail pulses.
    pub fn lal2(self) -> u128 {
        (self.fstep as u128 + self.bstep as u128) * 32
    }

    /// Relative S2LAL switching energy in active rail pulses.
    pub fn s2lal(self) -> u128 {
        self.lal2() * 2
    }

    fn json(self) -> String {
        format!(
            r#"{{"instructions":{},"fstep":{},"bstep":{},"ram_words":{},"2lal_pulses":{},"s2lal_pulses":{}}}"#,
            self.instructions,
            self.fstep,
            self.bstep,
            self.ram_words,
            self.lal2(),
            self.s2lal()
        )
    }
}

/// One successful three-way comparison for a specific network and policy.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Comparison {
    /// Network label.
    pub network: String,
    /// Issue policy used for all executions.
    pub policy: SchedulePolicy,
    /// True for full restoration, false for verified commit refusal.
    pub restored: bool,
    /// Baseline lowering.
    pub before: Metrics,
    /// Optimized lowering.
    pub after: Metrics,
}

impl Comparison {
    fn reverse(&self) -> &'static str {
        if self.restored { "restored" } else { "refused" }
    }
}

/// Serialize verified rows in the supplied order as RFC 8259 JSON.
pub fn to_json(rows: &[Comparison]) -> String {
    let mut out = String::from(r#"{"schema":"recant.backend.spatial_pisa_opt.v1","provenance":"#);
    escape_json_str(PROVENANCE, &mut out);
    out.push_str(r#","runs":["#);
    for (i, row) in rows.iter().enumerate() {
        if i != 0 {
            out.push_str(",\n");
        }
        out.push_str(r#"{"network":"#);
        escape_json_str(&row.network, &mut out);
        write!(
            out,
            r#","policy":"{:?}","mir_parity":true,"reverse":"{}","before":{},"after":{}}}"#,
            row.policy,
            row.reverse(),
            row.before.json(),
            row.after.json()
        )
        .unwrap();
    }
    out.push_str("]}\n");
    out
}

pub(crate) fn cell(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            c if c.is_control() || matches!(c, '\u{2028}' | '\u{2029}') => out.push(' '),
            '|' | '\\' | '`' | '[' | ']' | '_' | '*' | '~' => {
                out.push('\\');
                out.push(c);
            }
            _ => out.push(c),
        }
    }
    out
}

/// Render verified rows as a Markdown table.
pub fn to_markdown(rows: &[Comparison]) -> String {
    let mut out = format!("# Spatial PISA-T optimization\n\n{PROVENANCE}\n\n");
    out.push_str("Each row passed MIR parity. Counts show baseline → optimized. Instructions include HALT. Steps exclude its stopping attempt.\n\n");
    out.push_str("| Network | Policy | Instructions | fstep | bstep | RAM words | 2LAL pulses | S2LAL pulses | Reverse |\n|---|---|---:|---:|---:|---:|---:|---:|---|\n");
    for row in rows {
        let (a, b) = (row.before, row.after);
        writeln!(
            out,
            "| {} | {:?} | {} → {} | {} → {} | {} → {} | {} → {} | {} → {} | {} → {} | {} |",
            cell(&row.network),
            row.policy,
            a.instructions,
            b.instructions,
            a.fstep,
            b.fstep,
            a.bstep,
            b.bstep,
            a.ram_words,
            b.ram_words,
            a.lal2(),
            b.lal2(),
            a.s2lal(),
            b.s2lal(),
            row.reverse()
        )
        .unwrap();
    }
    out
}
