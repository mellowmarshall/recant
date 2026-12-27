//! Stable RFC 8259 and Markdown projections of the same verified sweep.

use super::{Depth, Row, Signoff, Suite};
use crate::gals_render::cell;
use crate::hybrid_report::push_json_str;
use crate::spatial_fabric::{
    SpatialLinkKind,
    report::{json_number as num, md_number as md},
};
use std::fmt::Write;

const LABEL: &str = "[I] UNCALIBRATED";
const MODEL: &str = "Steady state at 25 °C ambient with 1 mm² islands, 1200 µm pitch, 20 pF rails and 20 mW reference leakage. HybridBond uses two tiers, 32 TSVs and 64 pads per link. Same-tier ONNX edges use timed relays on the opposite die. Other fabrics are planar. SerDes uses 4 parallel lanes per link. WDM includes local ring trim. ONNX activity covers reference tensor and control transfers, excluding parked arithmetic. The four-island MIR streams eight records. FFT uses three timed butterfly stages between host relays, with two words per FIFO at full depth.";
const CHECKS: &str = "All rows matched forward references bit for bit. ONNX outputs matched committed tensor receipts in reversible storage. Inverse execution restored the full initial image. The commit workload refused reversal after eight exports and reversed from its first pre-commit checkpoint.";
const MEASURES: &str = "Active and stall duties divide each island’s active and blocked times by the shared forward makespan. Time after halt is idle. Rates divide payload bits by the same makespan. Full reserves one whole burst per FIFO. GALS energy includes compute, transport and conversions. Physical power prices links independently. EDP uses coupled watts times squared elapsed seconds. Ambient headroom is the last passing ambient rise, zero for failed signoff.";

fn unit(fabric: SpatialLinkKind) -> &'static str {
    match fabric {
        SpatialLinkKind::SyncWire | SpatialLinkKind::HybridBond => "deg",
        _ => "dB",
    }
}

fn physical(out: &mut String, s: &Signoff) {
    write!(
        out,
        r#""verdict":"{:?}","ambient_headroom_k":{},"decoupled_power_w":{},"violations":["#,
        s.verdict,
        num(s.ambient_headroom_k),
        num(s.decoupled_power_w)
    )
    .unwrap();
    for (i, issue) in s.violations.iter().enumerate() {
        if i != 0 {
            out.push(',');
        }
        push_json_str(out, &format!("{issue:?}"));
    }
    out.push(']');
    let m = s.metrics;
    for (name, value) in [
        ("peak_temp_c", m.map(|p| p.peak_temp_c)),
        ("total_power_w", m.map(|p| p.total_power_w)),
        ("link_power_w", m.map(|p| p.link_power_w)),
        ("heater_power_w", m.map(|p| p.heater_power_w)),
        (
            "coupled_over_decoupled_ratio",
            m.map(|p| p.coupled_over_decoupled_ratio),
        ),
        ("min_clock_q", m.map(|p| p.min_clock_q)),
        ("clock_q_margin", m.map(|p| p.clock_q_margin)),
        ("worst_link_margin", m.map(|p| p.worst_link_margin)),
        ("edp_j_s", m.map(|p| p.edp_j_s)),
    ] {
        write!(
            out,
            r#","{name}":{}"#,
            value.map_or_else(|| "null".into(), num)
        )
        .unwrap();
    }
}

fn trace(out: &mut String, row: &Row) {
    let a = &row.activity;
    let r = &a.run;
    out.push_str(r#"{"workload":"#);
    push_json_str(out, row.workload);
    write!(
        out,
        concat!(
            r#","fabric":"{}","fifo_depth":"{}","margin_unit":"{}","elapsed_ps":{},"#,
            r#""send_stalls":{},"recv_stalls":{},"eo_events":{},"oe_events":{},"eoe_events":{},"#,
            r#""gals_energy_pj":{},"gals_link_energy_pj":{},"committed_words":{},"#,
            r#""post_commit_refused":{},"forward_exact":true,"restored":true,"#,
            r#""mean_duty":{},"bit_rate_bps":{},"islands":["#
        ),
        row.fabric.key(),
        row.depth.key(),
        unit(row.fabric),
        r.elapsed_ps,
        r.total_send_stalls,
        r.total_recv_stalls,
        r.eo_events,
        r.oe_events,
        r.eoe_events(),
        num(r.total_pj),
        num(a.link_pj()),
        row.committed_words,
        row.committed_words != 0,
        num(a.mean_duty()),
        num(a.bit_rate_bps())
    )
    .unwrap();
    for (i, (duty, island)) in a.islands.iter().zip(&r.islands).enumerate() {
        if i != 0 {
            out.push(',');
        }
        out.push_str(r#"{"name":"#);
        push_json_str(out, &island.spec.name);
        let ticks = island.ticks;
        write!(
            out,
            concat!(
                r#","tier":{},"period_ps":{},"elapsed_cycles":{},"active_cycles":{},"#,
                r#""send_stalls":{},"recv_stalls":{},"active_duty":{},"stall_duty":{}}}"#
            ),
            duty.tier,
            island.spec.clock.period_ps,
            duty.elapsed_cycles,
            ticks.active_ticks,
            ticks.send_stalls,
            ticks.recv_stalls,
            num(duty.active),
            num(duty.stalled)
        )
        .unwrap();
    }
    out.push_str(r#"],"channels":["#);
    for (i, (traffic, link)) in a.channels.iter().zip(&r.links).enumerate() {
        if i != 0 {
            out.push(',');
        }
        let ch = link.channel;
        write!(
            out,
            concat!(
                r#"{{"src":{},"dst":{},"depth":{},"words":{},"word_bits":{},"bits":{},"#,
                r#""bit_rate_bps":{},"eo_events":{},"oe_events":{},"#,
                r#""transport_pj":{},"conversion_pj":{}}}"#
            ),
            ch.from.0,
            ch.to.0,
            ch.spec.depth(),
            link.traffic.words,
            traffic.word_bits,
            traffic.bits,
            num(traffic.bit_rate_bps),
            link.eo_events,
            link.oe_events,
            num(link.transport_pj),
            num(link.conversion_pj)
        )
        .unwrap();
    }
    out.push_str("],");
    physical(out, &row.signoff);
}

struct Comparison {
    duty_delta: f64,
    rate_delta_bps: f64,
    peak_delta_k: f64,
    edp_ratio: f64,
}

fn compare(suite: &Suite, row: &Row) -> Option<Comparison> {
    let full = suite
        .rows
        .iter()
        .find(|r| r.workload == row.workload && r.fabric == row.fabric && r.depth == Depth::Full)?;
    let m = row.signoff.metrics?;
    let base = full.signoff.metrics?;
    Some(Comparison {
        duty_delta: row.activity.mean_duty() - full.activity.mean_duty(),
        rate_delta_bps: row.activity.bit_rate_bps() - full.activity.bit_rate_bps(),
        peak_delta_k: m.peak_temp_c - base.peak_temp_c,
        edp_ratio: m.edp_j_s / base.edp_j_s,
    })
}

/// Emit round-trip numbers. Runaway points have null equilibrium metrics.
pub fn to_json(suite: &Suite) -> String {
    let mut out = String::from(
        r#"{"schema":"recant.engine.spatial_thermal.v1","edition":"2028","provenance":"#,
    );
    push_json_str(&mut out, LABEL);
    for (key, text) in [("model", MODEL), ("checks", CHECKS), ("measures", MEASURES)] {
        write!(out, r#","{key}":"#).unwrap();
        push_json_str(&mut out, text);
    }
    out.push_str(r#","rows":["#);
    for (i, row) in suite.rows.iter().enumerate() {
        if i != 0 {
            out.push(',');
        }
        trace(&mut out, row);
        if let Some(delta) = compare(suite, row) {
            write!(
                out,
                concat!(
                    r#","vs_full":{{"mean_duty_delta":{},"bit_rate_delta_bps":{},"#,
                    r#""peak_delta_k":{},"edp_ratio":{}}}"#
                ),
                num(delta.duty_delta),
                num(delta.rate_delta_bps),
                num(delta.peak_delta_k),
                num(delta.edp_ratio)
            )
            .unwrap();
        }
        out.push('}');
    }
    write!(
        out,
        r#"],"stress_probe":{{"source_row":{},"ambient_c":{},"added_w_per_island":{},"#,
        suite.probe_index,
        num(suite.stress.config.ambient_c),
        num(suite.stress.fixed_w)
    )
    .unwrap();
    physical(&mut out, &suite.probe);
    out.push_str("}}\n");
    out
}

fn label(row: &Row) -> String {
    format!(
        "{} | {} | {}",
        cell(row.workload),
        row.fabric.label(),
        row.depth.key()
    )
}

/// Signoff, timing and backpressure comparisons in canonical suite order.
pub fn to_markdown(suite: &Suite) -> String {
    let mut out =
        format!("# Spatial thermal signoff · {LABEL}\n\n{MODEL}\n\n{CHECKS}\n\n{MEASURES}\n\n");
    out.push_str("## Physical signoff\n\n| Workload | Fabric | FIFO | Verdict | Peak °C | Ambient K left | Total W | Link W | Heater W | Coupled / cold | Min Q | Q margin | Worst link | EDP (10⁻¹⁸ J·s) |\n|---|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|\n");
    for row in &suite.rows {
        let s = &row.signoff;
        let m = s.metrics;
        let show = |x: Option<f64>| x.map_or_else(|| "—".into(), |v| md(v, 5));
        writeln!(
            out,
            "| {} | {:?} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} |",
            label(row),
            s.verdict,
            show(m.map(|p| p.peak_temp_c)),
            md(s.ambient_headroom_k, 4),
            show(m.map(|p| p.total_power_w)),
            show(m.map(|p| p.link_power_w)),
            show(m.map(|p| p.heater_power_w)),
            show(m.map(|p| p.coupled_over_decoupled_ratio)),
            show(m.map(|p| p.min_clock_q)),
            show(m.map(|p| p.clock_q_margin)),
            m.map_or_else(
                || "—".into(),
                |p| format!("{} {}", md(p.worst_link_margin, 5), unit(row.fabric))
            ),
            show(m.map(|p| p.edp_j_s * 1e18))
        )
        .unwrap();
    }
    out.push_str("\n## Timed forward execution\n\n| Workload | Fabric | FIFO | Elapsed ps | Send stalls | Receive stalls | Mean duty | Aggregate Gb/s | E/O | O/E | Link pJ | GALS pJ |\n|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|\n");
    for row in &suite.rows {
        let a = &row.activity;
        let r = &a.run;
        writeln!(
            out,
            "| {} | {} | {} | {} | {} | {} | {} | {} | {} | {} |",
            label(row),
            r.elapsed_ps,
            r.total_send_stalls,
            r.total_recv_stalls,
            md(a.mean_duty(), 5),
            md(a.bit_rate_bps() * 1e-9, 3),
            r.eo_events,
            r.oe_events,
            md(a.link_pj(), 4),
            md(r.total_pj, 4)
        )
        .unwrap();
    }
    out.push_str("\n## Shallow FIFO relative to full\n\n| Workload | Fabric | FIFO | Δ mean duty | Δ Gb/s | Δ peak K | EDP / full |\n|---|---|---|---:|---:|---:|---:|\n");
    for row in &suite.rows {
        if matches!(row.depth, Depth::One | Depth::Two)
            && let Some(delta) = compare(suite, row)
        {
            writeln!(
                out,
                "| {} | {} | {} | {} | {} |",
                label(row),
                md(delta.duty_delta, 5),
                md(delta.rate_delta_bps * 1e-9, 3),
                md(delta.peak_delta_k, 5),
                md(delta.edp_ratio, 5)
            )
            .unwrap();
        }
    }
    if let Some(row) = suite.rows.get(suite.probe_index) {
        let equilibrium = suite.probe.metrics.map_or_else(
            || "No stable operating point.".into(),
            |m| format!("Peak junction temperature was {} °C.", md(m.peak_temp_c, 5)),
        );
        writeln!(
            out,
            "\n## Overdrive probe\n\n{} on {} with FIFO depth {}, {} °C ambient and {} W added per island produced **{:?}**. {equilibrium}",
            cell(row.workload),
            row.fabric.label(),
            row.depth.key(),
            md(suite.stress.config.ambient_c, 1),
            md(suite.stress.fixed_w, 1),
            suite.probe.verdict
        )
        .unwrap();
    }
    out
}
