#![doc = "Deterministic JSON and Markdown report formatters for R4LAL-v2 dual-node suites."]

use std::collections::BTreeSet;
use std::fmt::Write as _;

use super::report::{
    CmosRefResult, ComparisonMode, HARDWARE_READINESS_CAVEATS, R4lalV2Suite, find_matched_cmos_ref,
};
use super::spec::{ClockArchitecture, ProcessNode, V2Spec};

fn safe_ratio(cmos_ref: Option<&CmosRefResult>, battery_fj: f64) -> Option<(&str, f64, f64)> {
    let r = cmos_ref?;
    let ce = r.metrics.as_ref()?.energy_fj_per_op;
    if !ce.is_finite() || ce <= 0.0 || !battery_fj.is_finite() || battery_fj <= 0.0 {
        return None;
    }
    let ratio = ce / battery_fj;
    if !ratio.is_finite() || ratio <= 0.0 {
        return None;
    }
    Some((r.spec.label.as_str(), r.spec.vdd_v, ratio))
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

fn normalize_rounded_zero(s: String) -> String {
    if let Some(rest) = s.strip_prefix('-')
        && rest.bytes().all(|b| b == b'0' || b == b'.')
    {
        return rest.to_string();
    }
    s
}

fn fmt_json_f64(v: f64) -> String {
    if !v.is_finite() {
        return "null".to_string();
    }
    normalize_rounded_zero(format!("{v:.6}"))
}

fn fmt_md_f64(v: f64, prec: usize) -> String {
    if !v.is_finite() {
        return "—".to_string();
    }
    normalize_rounded_zero(format!("{v:.prec$}"))
}

fn matched_ref<'a>(suite: &'a R4lalV2Suite, spec: &V2Spec) -> Option<&'a CmosRefResult> {
    find_matched_cmos_ref(&suite.cmos_refs, spec)
}

#[doc = "Serialize `R4lalV2Suite` to deterministic, byte-identical, RFC 8259-valid JSON."]
pub fn suite_to_json(suite: &R4lalV2Suite) -> String {
    let mut out = String::with_capacity(12 * 1024);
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
    let _ = writeln!(
        out,
        "    \"comparison_mode\": {},",
        json_escape(suite.verdict.comparison_mode.slug())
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
        let _ = writeln!(out, "      \"vdd_v\": {},", fmt_json_f64(r.spec.vdd_v));
        let _ = writeln!(out, "      \"freq_hz\": {},", fmt_json_f64(r.spec.freq_hz));
        let _ = writeln!(
            out,
            "      \"c_wire_ff\": {},",
            fmt_json_f64(r.spec.c_wire_ff)
        );
        if let Some(m) = &r.metrics {
            let _ = writeln!(
                out,
                "      \"energy_fj_per_op\": {},",
                fmt_json_f64(m.energy_fj_per_op)
            );
            let _ = writeln!(
                out,
                "      \"worst_rail_err_mv\": {},",
                fmt_json_f64(m.worst_rail_err_mv)
            );
            let _ = writeln!(out, "      \"mos_instances\": {}", m.mos_instances);
        } else {
            out.push_str(
                "      \"energy_fj_per_op\": null,\n      \"worst_rail_err_mv\": null,\n      \"mos_instances\": null\n",
            );
        }
        let _ = writeln!(out, "    }}{comma}");
    }
    out.push_str("  ],\n");

    out.push_str("  \"cases\": [\n");
    for (i, c) in suite.cases.iter().enumerate() {
        let comma = if i + 1 < suite.cases.len() { "," } else { "" };
        let (mode_str, assist_units) = match c.spec.clock {
            ClockArchitecture::IdealPureSine => ("ideal_pure_sine", 0u32),
            ClockArchitecture::AutonomousStar { assist_units, .. } => {
                ("autonomous_star", assist_units)
            }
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
        let _ = writeln!(out, "      \"assist_units\": {},", assist_units);
        let _ = writeln!(out, "      \"vdd_v\": {},", fmt_json_f64(c.spec.vdd_v));
        let _ = writeln!(
            out,
            "      \"target_freq_hz\": {},",
            fmt_json_f64(c.spec.freq_hz)
        );
        let _ = writeln!(out, "      \"copies\": {},", c.spec.copies);
        let _ = writeln!(out, "      \"init_word\": {},", c.spec.init_word);
        let _ = writeln!(
            out,
            "      \"measure_window_cycles\": [{}, {}],",
            c.spec.measure_start_cycle, c.spec.measure_end_cycle
        );
        let mref = matched_ref(suite, &c.spec);
        if let Some(m) = &c.metrics {
            let ratio_info = safe_ratio(mref, m.battery_fj_per_op);
            let _ = writeln!(
                out,
                "      \"measured_freq_hz\": {},",
                fmt_json_f64(m.measured_freq_hz)
            );
            let _ = writeln!(
                out,
                "      \"battery_fj_per_op\": {},",
                fmt_json_f64(m.battery_fj_per_op)
            );
            let _ = writeln!(
                out,
                "      \"active_fj_per_op\": {},",
                fmt_json_f64(m.active_fj_per_op)
            );
            let _ = writeln!(
                out,
                "      \"rf_loss_fj_per_op\": {},",
                fmt_json_f64(m.rf_loss_fj_per_op)
            );
            let _ = writeln!(
                out,
                "      \"divider_fj_per_op\": {},",
                fmt_json_f64(m.divider_fj_per_op)
            );
            let _ = writeln!(
                out,
                "      \"delta_star_fj_per_op\": {},",
                fmt_json_f64(m.delta_star_fj_per_op)
            );
            let _ = writeln!(
                out,
                "      \"delta_lc_fj_per_op\": {},",
                fmt_json_f64(m.delta_lc_fj_per_op)
            );
            let _ = writeln!(
                out,
                "      \"energy_residual_pct\": {},",
                fmt_json_f64(m.energy_residual_pct)
            );
            let _ = writeln!(out, "      \"phase_slips\": {},", m.phase_slips);
            let _ = writeln!(
                out,
                "      \"all_min_gap_deg\": {},",
                fmt_json_f64(m.all_min_gap_deg)
            );
            let _ = writeln!(
                out,
                "      \"all_max_gap_deg\": {},",
                fmt_json_f64(m.all_max_gap_deg)
            );
            let _ = writeln!(
                out,
                "      \"settled_min_gap_deg\": {},",
                fmt_json_f64(m.settled_min_gap_deg)
            );
            let _ = writeln!(
                out,
                "      \"settled_max_gap_deg\": {},",
                fmt_json_f64(m.settled_max_gap_deg)
            );
            let _ = writeln!(out, "      \"clk_min_v\": {},", fmt_json_f64(m.clk_min_v));
            let _ = writeln!(out, "      \"clk_max_v\": {},", fmt_json_f64(m.clk_max_v));
            let _ = writeln!(
                out,
                "      \"worst_rail_err_mv\": {},",
                fmt_json_f64(m.worst_rail_err_mv)
            );
            let _ = writeln!(out, "      \"bad_checks\": {},", m.bad_checks);
            let _ = writeln!(out, "      \"total_checks\": {},", m.total_checks);
            let _ = writeln!(out, "      \"mos_instances\": {},", m.mos_instances);
            if let Some((lbl, ref_vdd, ratio)) = ratio_info {
                let _ = writeln!(out, "      \"matched_cmos_label\": {},", json_escape(lbl));
                let _ = writeln!(
                    out,
                    "      \"matched_cmos_vdd_v\": {},",
                    fmt_json_f64(ref_vdd)
                );
                let _ = writeln!(out, "      \"cmos_energy_ratio\": {}", fmt_json_f64(ratio));
            } else {
                out.push_str(
                    "      \"matched_cmos_label\": null,\n      \"matched_cmos_vdd_v\": null,\n      \"cmos_energy_ratio\": null\n",
                );
            }
        } else {
            out.push_str("      \"metrics\": null\n");
        }
        let _ = writeln!(out, "    }}{comma}");
    }
    out.push_str("  ]\n}\n");
    out
}

#[doc = "Render `R4lalV2Suite` as deterministic Markdown tables with explicit provenance, supply disclosure, phase gaps, and caveats."]
pub fn suite_to_markdown(suite: &R4lalV2Suite) -> String {
    let mut out = String::with_capacity(6 * 1024);
    let _ = writeln!(out, "# R4LAL-v2 Dual-Node Autonomous Signoff Report\n");
    let _ = writeln!(out, "- **Schema:** `{}`", suite.schema);
    let _ = writeln!(out, "- **Provenance:** {}", suite.provenance);
    let _ = writeln!(out, "- **Readiness:** `{}`", suite.readiness);
    let _ = writeln!(
        out,
        "- **Comparison:** `{}`",
        suite.verdict.comparison_mode.slug()
    );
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

    if !suite.cmos_refs.is_empty() {
        let heading = match suite.verdict.comparison_mode {
            ComparisonMode::Matched => "## Matched Static CMOS Controls\n\n",
            ComparisonMode::Partial | ComparisonMode::Standalone => {
                "## Supplied Static CMOS Controls\n\n"
            }
        };
        out.push_str(heading);
        match suite.verdict.comparison_mode {
            ComparisonMode::Matched => {
                let mut notes = BTreeSet::new();
                for c in &suite.cases {
                    if let Some(r) = matched_ref(suite, &c.spec) {
                        let node = c.spec.node.slug();
                        let cv = fmt_md_f64(c.spec.vdd_v, 2);
                        let rv = fmt_md_f64(r.spec.vdd_v, 2);
                        if cv == rv {
                            notes.insert(format!("{node} matches {rv} V"));
                        } else {
                            notes.insert(format!(
                                "{node} compares {rv} V CMOS against {cv} V R4LAL-v2"
                            ));
                        }
                    }
                }
                let summary: Vec<String> = notes.into_iter().collect();
                let _ = writeln!(
                    out,
                    "Each R4LAL-v2 case pairs uniquely with a static CMOS control matching node, cell, corner, target frequency, wire load, and whole data orbit ({}).\n",
                    summary.join("; ")
                );
            }
            ComparisonMode::Partial => {
                out.push_str(
                    "Only cases with a unique control matching node, cell, corner, target frequency, wire load, and whole data orbit show an energy ratio below; unmatched cases show `—`.\n\n",
                );
            }
            ComparisonMode::Standalone => {
                out.push_str(
                    "No supplied control uniquely matches a case on node, cell, corner, target frequency, wire load, and whole data orbit; all energy ratios are omitted (`—`).\n\n",
                );
            }
        }
        out.push_str(
            "| Label | Node | Cell | Vdd (V) | Freq | Energy | Worst Err (mV) | MOS Inst. |\n",
        );
        out.push_str("|---|---|---|---:|---:|---:|---:|---:|\n");
        for r in &suite.cmos_refs {
            let freq_s = fmt_freq(r.spec.freq_hz);
            let unit = r.spec.cell.op_unit();
            if let Some(m) = &r.metrics {
                let _ = writeln!(
                    out,
                    "| `{}` | `{}` | `{}` | {} | {} | {}/{} | {} | {} |",
                    r.spec.label,
                    r.spec.node.slug(),
                    r.spec.cell.slug(),
                    fmt_md_f64(r.spec.vdd_v, 2),
                    freq_s,
                    fmt_energy(r.spec.node, m.energy_fj_per_op),
                    unit,
                    fmt_md_f64(m.worst_rail_err_mv, 3),
                    m.mos_instances
                );
            } else {
                let _ = writeln!(
                    out,
                    "| `{}` | `{}` | `{}` | {} | {} | — | — | — |",
                    r.spec.label,
                    r.spec.node.slug(),
                    r.spec.cell.slug(),
                    fmt_md_f64(r.spec.vdd_v, 2),
                    freq_s
                );
            }
        }
        out.push('\n');
    }

    out.push_str("## R4LAL-v2 Autonomous & Pure-Sine Results\n\n");
    out.push_str("| Label | Node | Cell | M | Window | Freq | Total Battery | vs CMOS (Ref Vdd) | Residual | Slips | Settled Gap (deg) | All Gap (deg) | Bad/Checks | Max Err (mV) |\n");
    out.push_str("|---|---|---|---:|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|\n");
    for c in &suite.cases {
        let unit = c.spec.cell.op_unit();
        let win = format!(
            "{}..{}",
            c.spec.measure_start_cycle, c.spec.measure_end_cycle
        );
        if let Some(m) = &c.metrics {
            let ratio_s = safe_ratio(matched_ref(suite, &c.spec), m.battery_fj_per_op).map_or_else(
                || "—".into(),
                |(_, ref_vdd, ratio)| {
                    format!("{}x (@{}V)", fmt_md_f64(ratio, 2), fmt_md_f64(ref_vdd, 2))
                },
            );
            let _ = writeln!(
                out,
                "| `{}` | `{}` | `{}` | {} | `{}` | {} | {}/{} | {} | {}% | {} | {}..{} | {}..{} | {}/{} | {} |",
                c.spec.label,
                c.spec.node.slug(),
                c.spec.cell.slug(),
                c.spec.copies,
                win,
                fmt_freq(m.measured_freq_hz),
                fmt_energy(c.spec.node, m.battery_fj_per_op),
                unit,
                ratio_s,
                fmt_md_f64(m.energy_residual_pct, 4),
                m.phase_slips,
                fmt_md_f64(m.settled_min_gap_deg, 2),
                fmt_md_f64(m.settled_max_gap_deg, 2),
                fmt_md_f64(m.all_min_gap_deg, 2),
                fmt_md_f64(m.all_max_gap_deg, 2),
                m.bad_checks,
                m.total_checks,
                fmt_md_f64(m.worst_rail_err_mv, 2)
            );
        } else {
            let _ = writeln!(
                out,
                "| `{}` | `{}` | `{}` | {} | `{}` | {} | — | — | — | — | — | — | — | — |",
                c.spec.label,
                c.spec.node.slug(),
                c.spec.cell.slug(),
                c.spec.copies,
                win,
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
    if !hz.is_finite() {
        return "—".into();
    }
    if hz >= 1.0e9 {
        format!("{} GHz", fmt_md_f64(hz * 1.0e-9, 3))
    } else {
        format!("{} MHz", fmt_md_f64(hz * 1.0e-6, 4))
    }
}

fn fmt_energy(node: ProcessNode, fj: f64) -> String {
    if !fj.is_finite() {
        return "—".into();
    }
    match node {
        ProcessNode::Gf180mcu => format!("{} fJ", fmt_md_f64(fj, 2)),
        ProcessNode::Asap7 => format!("{} aJ", fmt_md_f64(fj * 1.0e3, 1)),
    }
}
