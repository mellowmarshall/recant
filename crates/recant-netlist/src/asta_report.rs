#![doc = "Deterministic RFC 8259 JSON and Markdown signoff report formatters for A-STA."]

use std::fmt::Write as _;

use crate::adiabatic_emit::push_json_escaped;
use crate::asta_types::AstaReport;

#[doc = "Stable JSON schema identifier for A-STA signoff reports."]
pub const ASTA_SCHEMA_VERSION: &str = "recant.asta.v1";

fn json_f64(v: f64) -> String {
    if v.is_finite() {
        format!("{v:.8e}")
    } else {
        "null".to_string()
    }
}

#[doc = "Render an `AstaReport` as deterministic RFC 8259 JSON."]
pub fn asta_to_json(rep: &AstaReport) -> String {
    let mut out = String::with_capacity(2048);
    out.push_str("{\"schema\":\"");
    out.push_str(ASTA_SCHEMA_VERSION);
    out.push_str("\",\"name\":");
    push_json_escaped(&mut out, &rep.name);
    out.push_str(",\"node\":");
    push_json_escaped(&mut out, rep.node.as_str());
    out.push_str(",\"provenance\":");
    push_json_escaped(&mut out, &rep.provenance);
    let _ = write!(out, ",\"passed\":{}", rep.passed);
    if let Some(arith) = &rep.arithmetic {
        out.push_str(",\"arithmetic\":");
        push_json_escaped(&mut out, arith);
    }
    let b = &rep.balance;
    let _ = write!(
        out,
        ",\"balance\":{{\"raw_delta_c_over_c\":{},\"post_trim_delta_c_over_c\":{},\"q_coupled_lock_margin_frac\":{},\"data_modulation_frac\":{},\"trim_codes\":[{},{},{},{}],\"trimmed_cap_f\":[{},{},{},{}]}}",
        json_f64(b.raw_delta_c_over_c),
        json_f64(b.post_trim_delta_c_over_c),
        json_f64(b.q_coupled_lock_margin_frac),
        json_f64(b.data_modulation_frac),
        b.trim_codes[0],
        b.trim_codes[1],
        b.trim_codes[2],
        b.trim_codes[3],
        json_f64(b.trimmed_cap_f[0]),
        json_f64(b.trimmed_cap_f[1]),
        json_f64(b.trimmed_cap_f[2]),
        json_f64(b.trimmed_cap_f[3]),
    );
    let _ = write!(
        out,
        ",\"phase_skew_s\":{},\"worst_crosstalk_ratio\":{}",
        json_f64(rep.phase_skew_s),
        json_f64(rep.worst_crosstalk_ratio)
    );
    let q = &rep.resonant_q;
    let res_json = match q.loaded_resonance_hz {
        Some(f) => format!(
            "[{},{},{},{}]",
            json_f64(f[0]),
            json_f64(f[1]),
            json_f64(f[2]),
            json_f64(f[3])
        ),
        None => "null".to_string(),
    };
    let _ = write!(
        out,
        ",\"resonant_q\":{{\"total_tank_cap_f\":{},\"logic_energy_j_per_op\":{},\"worst_corner_leakage_j_per_op\":{},\"tank_loss_j_per_op\":{},\"sustainer_overhead_j_per_op\":{},\"total_energy_j_per_op\":{},\"q_breakeven\":{},\"cmos_advantage_x\":{},\"loaded_resonance_hz\":{res_json}}}",
        json_f64(q.total_tank_cap_f),
        json_f64(q.logic_energy_j_per_op),
        json_f64(q.worst_corner_leakage_j_per_op),
        json_f64(q.tank_loss_j_per_op),
        json_f64(q.sustainer_overhead_j_per_op),
        json_f64(q.total_energy_j_per_op),
        json_f64(q.q_breakeven),
        json_f64(q.cmos_advantage_x),
    );
    out.push_str(",\"corners\":[");
    for (i, c) in rep.corners.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let _ = write!(
            out,
            "{{\"corner\":\"{}\",\"temp_c\":{:.2},\"worst_tau_node_s\":{},\"worst_rc_to_tramp\":{},\"worst_voltage_err_frac\":{},\"worst_hold_slack_s\":{},\"worst_recovery_slack_s\":{},\"critical_wire_id\":{},\"dynamic_energy_j_per_cycle\":{},\"leakage_energy_j_per_cycle\":{}}}",
            c.corner.as_str(),
            c.temp_c,
            json_f64(c.worst_tau_node_s),
            json_f64(c.worst_rc_to_tramp),
            json_f64(c.worst_voltage_err_frac),
            json_f64(c.worst_hold_slack_s),
            json_f64(c.worst_recovery_slack_s),
            c.critical_wire_id,
            json_f64(c.dynamic_energy_j_per_cycle),
            json_f64(c.leakage_energy_j_per_cycle),
        );
    }
    out.push_str("],\"gals_cdc\":[");
    for (i, g) in rep.gals_cdc.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str("{\"name\":");
        push_json_escaped(&mut out, &g.name);
        let _ = write!(
            out,
            ",\"sync_slack_s\":{},\"required_fifo_depth\":{},\"configured_fifo_depth\":{},\"passed\":{}}}",
            json_f64(g.sync_slack_s),
            g.required_fifo_depth,
            g.configured_fifo_depth,
            g.passed
        );
    }
    out.push_str("],\"violations\":[");
    for (i, v) in rep.violations.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let _ = write!(out, "{{\"kind\":\"{:?}\",\"detail\":", v.kind);
        push_json_escaped(&mut out, &v.detail);
        out.push('}');
    }
    out.push_str("]}\n");
    out
}

#[doc = "Render an `AstaReport` as concise Markdown signoff summary."]
pub fn asta_to_markdown(rep: &AstaReport) -> String {
    let mut out = String::with_capacity(1024);
    let verdict = if rep.passed { "PASS" } else { "FAIL" };
    let _ = writeln!(
        out,
        "# A-STA Signoff: {} ({}) — {verdict}\n",
        rep.name,
        rep.node.as_str()
    );
    let _ = writeln!(out, "Provenance: `{}`\n", rep.provenance);
    let b = &rep.balance;
    let _ = writeln!(
        out,
        "- Capacitive balance: raw `{:.3}%`, post-MIM-trim `{:.3}%` (limit `{:.3}%`), data modulation `{:.3}%`, codes `{:?}`",
        b.raw_delta_c_over_c * 100.0,
        b.post_trim_delta_c_over_c * 100.0,
        b.q_coupled_lock_margin_frac * 100.0,
        b.data_modulation_frac * 100.0,
        b.trim_codes
    );
    let _ = writeln!(
        out,
        "- Clock skew: `{:.3e} s` | Worst crosstalk `C_anti/C_total`: `{:.4}`",
        rep.phase_skew_s, rep.worst_crosstalk_ratio
    );
    let q = &rep.resonant_q;
    let _ = writeln!(
        out,
        "- Resonant Q break-even: `Q_min={:.1}` | Total `{:.3e} J/op` (`{:.2}x` vs CMOS; FF leak `{:.3e} J/op`, sustainer `{:.3e} J/op`)\n",
        q.q_breakeven,
        q.total_energy_j_per_op,
        q.cmos_advantage_x,
        q.worst_corner_leakage_j_per_op,
        q.sustainer_overhead_j_per_op
    );
    out.push_str("| Corner | Temp (C) | Worst tau (s) | tau/T_ramp | Hold slack (s) | Recovery slack (s) |\n");
    out.push_str("|---|---:|---:|---:|---:|---:|\n");
    for c in &rep.corners {
        let _ = writeln!(
            out,
            "| {} | {:.1} | {:.3e} | {:.4} | {:.3e} | {:.3e} |",
            c.corner.as_str(),
            c.temp_c,
            c.worst_tau_node_s,
            c.worst_rc_to_tramp,
            c.worst_hold_slack_s,
            c.worst_recovery_slack_s
        );
    }
    if !rep.violations.is_empty() {
        out.push_str("\n## Violations\n");
        for v in &rep.violations {
            let _ = writeln!(out, "- `{:?}`: {}", v.kind, v.detail);
        }
    }
    out
}
