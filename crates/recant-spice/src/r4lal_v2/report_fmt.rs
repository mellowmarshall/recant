#![doc = "Deterministic JSON and Markdown report formatters for R4LAL-v2 dual-node suites."]

use std::fmt::Write as _;

use super::report::{HARDWARE_READINESS_CAVEATS, R4lalV2Suite};
use super::spec::{AluCell, ClockArchitecture, ProcessNode};

fn matched_cmos_energy(suite: &R4lalV2Suite, node: ProcessNode, cell: AluCell) -> Option<f64> {
    suite
        .cmos_refs
        .iter()
        .find(|r| r.spec.node == node && r.spec.cell == cell)
        .and_then(|r| r.metrics.as_ref())
        .map(|m| m.energy_fj_per_op)
}

fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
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
    out
}

fn fmt_f64(v: f64) -> String {
    let clean = if v == 0.0 { 0.0 } else { v };
    format!("{clean:.6}")
}

#[doc = "Serialize `R4lalV2Suite` to deterministic, byte-identical JSON."]
pub fn suite_to_json(suite: &R4lalV2Suite) -> String {
    let mut out = String::with_capacity(8 * 1024);
    out.push_str("{\n");
    let _ = writeln!(out, "  \"schema\": {},", json_escape(suite.schema));
    let _ = writeln!(out, "  \"provenance\": {},", json_escape(suite.provenance));
    let _ = writeln!(out, "  \"readiness\": {},", json_escape(suite.readiness));
    out.push_str("  \"verdict\": {\n");
    let _ = writeln!(out, "    \"passed\": {},", suite.verdict.passed);
    let _ = writeln!(
        out,
        "    \"live_measured\": {},",
        suite.verdict.live_measured
    );
    out.push_str("    \"failures\": [");
    for (i, f) in suite.verdict.failures.iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        out.push_str(&json_escape(f));
    }
    out.push_str("]\n  },\n");
    out.push_str("  \"caveats\": [\n");
    for (i, cav) in HARDWARE_READINESS_CAVEATS.iter().enumerate() {
        let comma = if i + 1 < HARDWARE_READINESS_CAVEATS.len() {
            ","
        } else {
            ""
        };
        let _ = writeln!(out, "    {}{comma}", json_escape(cav));
    }
    out.push_str("  ],\n");

    out.push_str("  \"cmos_refs\": [\n");
    for (i, r) in suite.cmos_refs.iter().enumerate() {
        let comma = if i + 1 < suite.cmos_refs.len() {
            ","
        } else {
            ""
        };
        out.push_str("    {\n");
        let _ = writeln!(out, "      \"label\": {},", json_escape(&r.spec.label));
        let _ = writeln!(out, "      \"node\": {},", json_escape(r.spec.node.slug()));
        let _ = writeln!(out, "      \"cell\": {},", json_escape(r.spec.cell.slug()));
        let _ = writeln!(
            out,
            "      \"corner\": {},",
            json_escape(r.spec.corner.slug())
        );
        let _ = writeln!(out, "      \"vdd_v\": {},", fmt_f64(r.spec.vdd_v));
        let _ = writeln!(out, "      \"freq_hz\": {},", fmt_f64(r.spec.freq_hz));
        if let Some(m) = &r.metrics {
            let _ = writeln!(
                out,
                "      \"energy_fj_per_op\": {},",
                fmt_f64(m.energy_fj_per_op)
            );
            let _ = writeln!(
                out,
                "      \"worst_rail_err_mv\": {},",
                fmt_f64(m.worst_rail_err_mv)
            );
            let _ = writeln!(out, "      \"total_fets\": {}", m.total_fets);
        } else {
            out.push_str(
                "      \"energy_fj_per_op\": null,\n      \"worst_rail_err_mv\": null,\n      \"total_fets\": null\n",
            );
        }
        let _ = writeln!(out, "    }}{comma}");
    }
    out.push_str("  ],\n");

    out.push_str("  \"cases\": [\n");
    for (i, c) in suite.cases.iter().enumerate() {
        let comma = if i + 1 < suite.cases.len() { "," } else { "" };
        let mode_str = match c.spec.clock {
            ClockArchitecture::IdealPureSine => "ideal_pure_sine",
            ClockArchitecture::AutonomousStar { .. } => "autonomous_star",
        };
        out.push_str("    {\n");
        let _ = writeln!(out, "      \"label\": {},", json_escape(&c.spec.label));
        let _ = writeln!(out, "      \"node\": {},", json_escape(c.spec.node.slug()));
        let _ = writeln!(out, "      \"cell\": {},", json_escape(c.spec.cell.slug()));
        let _ = writeln!(
            out,
            "      \"corner\": {},",
            json_escape(c.spec.corner.slug())
        );
        let _ = writeln!(out, "      \"clock\": {},", json_escape(mode_str));
        let _ = writeln!(out, "      \"vdd_v\": {},", fmt_f64(c.spec.vdd_v));
        let _ = writeln!(
            out,
            "      \"target_freq_hz\": {},",
            fmt_f64(c.spec.freq_hz)
        );
        let _ = writeln!(out, "      \"copies\": {},", c.spec.copies);
        let _ = writeln!(out, "      \"init_word\": {},", c.spec.init_word);
        if let Some(m) = &c.metrics {
            let cmos_ratio = matched_cmos_energy(suite, c.spec.node, c.spec.cell)
                .map(|ce| ce / m.battery_fj_per_op);
            let _ = writeln!(
                out,
                "      \"measured_freq_hz\": {},",
                fmt_f64(m.measured_freq_hz)
            );
            let _ = writeln!(
                out,
                "      \"battery_fj_per_op\": {},",
                fmt_f64(m.battery_fj_per_op)
            );
            let _ = writeln!(
                out,
                "      \"active_fj_per_op\": {},",
                fmt_f64(m.active_fj_per_op)
            );
            let _ = writeln!(
                out,
                "      \"rf_loss_fj_per_op\": {},",
                fmt_f64(m.rf_loss_fj_per_op)
            );
            let _ = writeln!(
                out,
                "      \"divider_fj_per_op\": {},",
                fmt_f64(m.divider_fj_per_op)
            );
            let _ = writeln!(
                out,
                "      \"delta_star_fj_per_op\": {},",
                fmt_f64(m.delta_star_fj_per_op)
            );
            let _ = writeln!(
                out,
                "      \"delta_lc_fj_per_op\": {},",
                fmt_f64(m.delta_lc_fj_per_op)
            );
            let _ = writeln!(
                out,
                "      \"energy_residual_pct\": {},",
                fmt_f64(m.energy_residual_pct)
            );
            let _ = writeln!(out, "      \"phase_slips\": {},", m.phase_slips);
            let _ = writeln!(out, "      \"min_gap_deg\": {},", fmt_f64(m.min_gap_deg));
            let _ = writeln!(out, "      \"max_gap_deg\": {},", fmt_f64(m.max_gap_deg));
            let _ = writeln!(out, "      \"clk_min_v\": {},", fmt_f64(m.clk_min_v));
            let _ = writeln!(out, "      \"clk_max_v\": {},", fmt_f64(m.clk_max_v));
            let _ = writeln!(
                out,
                "      \"worst_rail_err_mv\": {},",
                fmt_f64(m.worst_rail_err_mv)
            );
            let _ = writeln!(out, "      \"bad_checks\": {},", m.bad_checks);
            let _ = writeln!(out, "      \"total_checks\": {},", m.total_checks);
            let _ = writeln!(out, "      \"total_fets\": {},", m.total_fets);
            if let Some(ratio) = cmos_ratio {
                let _ = writeln!(out, "      \"cmos_energy_ratio\": {}", fmt_f64(ratio));
            } else {
                out.push_str("      \"cmos_energy_ratio\": null\n");
            }
        } else {
            out.push_str("      \"metrics\": null\n");
        }
        let _ = writeln!(out, "    }}{comma}");
    }
    out.push_str("  ]\n}\n");
    out
}

#[doc = "Render `R4lalV2Suite` as deterministic Markdown tables with explicit provenance and caveats."]
pub fn suite_to_markdown(suite: &R4lalV2Suite) -> String {
    let mut out = String::with_capacity(4 * 1024);
    let _ = writeln!(out, "# R4LAL-v2 Dual-Node Autonomous Signoff Report\n");
    let _ = writeln!(out, "- **Schema:** `{}`", suite.schema);
    let _ = writeln!(out, "- **Provenance:** {}", suite.provenance);
    let _ = writeln!(out, "- **Readiness:** `{}`", suite.readiness);
    let _ = writeln!(
        out,
        "- **Verdict:** `{}`\n",
        if suite.verdict.passed {
            "PASS"
        } else if suite.verdict.live_measured {
            "FAIL"
        } else {
            "DECK_ONLY"
        }
    );

    out.push_str("## Matched Static CMOS Controls\n\n");
    out.push_str("| Label | Node | Cell | Vdd (V) | Freq | Energy | Worst Err (mV) | FETs |\n");
    out.push_str("|---|---|---|---:|---:|---:|---:|---:|\n");
    for r in &suite.cmos_refs {
        let freq_s = fmt_freq(r.spec.freq_hz);
        let unit = r.spec.cell.op_unit();
        if let Some(m) = &r.metrics {
            let _ = writeln!(
                out,
                "| `{}` | `{}` | `{}` | {:.2} | {} | {} /{} | {:.3} | {} |",
                r.spec.label,
                r.spec.node.slug(),
                r.spec.cell.slug(),
                r.spec.vdd_v,
                freq_s,
                fmt_energy(r.spec.node, m.energy_fj_per_op),
                unit,
                m.worst_rail_err_mv,
                m.total_fets
            );
        } else {
            let _ = writeln!(
                out,
                "| `{}` | `{}` | `{}` | {:.2} | {} | — | — | — |",
                r.spec.label,
                r.spec.node.slug(),
                r.spec.cell.slug(),
                r.spec.vdd_v,
                freq_s
            );
        }
    }

    out.push_str("\n## R4LAL-v2 Autonomous & Pure-Sine Results\n\n");
    out.push_str("| Label | Node | Cell | M | Freq | Total Battery | vs CMOS | Residual | Slips | Bad/Checks | Max Err (mV) |\n");
    out.push_str("|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|\n");
    for c in &suite.cases {
        let unit = c.spec.cell.op_unit();
        if let Some(m) = &c.metrics {
            let ratio_s = matched_cmos_energy(suite, c.spec.node, c.spec.cell).map_or_else(
                || "—".into(),
                |ce| format!("{:.2}x", ce / m.battery_fj_per_op),
            );
            let _ = writeln!(
                out,
                "| `{}` | `{}` | `{}` | {} | {} | {} /{} | {} | {:.4}% | {} | {}/{} | {:.2} |",
                c.spec.label,
                c.spec.node.slug(),
                c.spec.cell.slug(),
                c.spec.copies,
                fmt_freq(m.measured_freq_hz),
                fmt_energy(c.spec.node, m.battery_fj_per_op),
                unit,
                ratio_s,
                m.energy_residual_pct,
                m.phase_slips,
                m.bad_checks,
                m.total_checks,
                m.worst_rail_err_mv
            );
        } else {
            let _ = writeln!(
                out,
                "| `{}` | `{}` | `{}` | {} | {} | — | — | — | — | — | — |",
                c.spec.label,
                c.spec.node.slug(),
                c.spec.cell.slug(),
                c.spec.copies,
                fmt_freq(c.spec.freq_hz)
            );
        }
    }

    out.push_str("\n## Hardware Readiness Caveats\n\n");
    for cav in HARDWARE_READINESS_CAVEATS {
        let _ = writeln!(out, "- {cav}");
    }
    out
}

fn fmt_freq(hz: f64) -> String {
    if hz >= 1.0e9 {
        format!("{:.3} GHz", hz * 1.0e-9)
    } else {
        format!("{:.4} MHz", hz * 1.0e-6)
    }
}

fn fmt_energy(node: ProcessNode, fj: f64) -> String {
    match node {
        ProcessNode::Gf180mcu => format!("{fj:.2} fJ"),
        ProcessNode::Asap7 => format!("{:.1} aJ", fj * 1.0e3),
    }
}
