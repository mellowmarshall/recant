#![doc = "Stable, strict JSON and Markdown reports of checked spatial bridge cases."]

use super::cases::BridgeCase;
use crate::gals_render::cell;
use crate::hybrid_report::push_json_str;
use crate::spatial_fabric::report::{json_number, md_number, run_json};
use std::fmt::Write;

/// Analytical boundary for all timing and energy tables.
pub const PROVENANCE: &str = "[I] UNCALIBRATED. One local slot per edge. Fabric delays include serialization, synchronizers and endpoint adapters. Transport scales with payload width. Converters are priced per word. PISA-T uses S2LAL and native host uses a 2LAL proxy.";

/// Timing and arithmetic are separate in a SpatialAiPlan.
const MODEL: &str = "The timed trace moves one inference's reference tensors and tagged bank requests. Trace rate uses the GALS makespan. The serial estimate adds the mapper's parked-model compute time and adds arithmetic and retention energy to the fabric total.";

fn fabric(case: &BridgeCase) -> &'static str {
    let links = &case.run.forward.links;
    match links.first() {
        Some(l) if links.iter().all(|other| other.kind == l.kind) => l.kind.key(),
        Some(_) => "mixed",
        None => "local",
    }
}

fn case_json(out: &mut String, case: &BridgeCase) {
    let r = &case.run;
    out.push_str(r#"{"name":"#);
    push_json_str(out, &case.name);
    let _ = write!(
        out,
        concat!(
            r#","fabric":"{}","parity":true,"restored":true,"committed_words":{},"post_commit_refused":{},"#,
            r#""pre_commit_elapsed_ps":{},"max_flight_ps":{},"mir_link_pj":{},"link_pj":{},"receipts":["#
        ),
        fabric(case),
        r.horizon.committed_words,
        r.post_commit_refusal.is_some(),
        r.pre_commit
            .as_ref()
            .map_or_else(|| "null".into(), |s| s.elapsed_ps.to_string()),
        r.max_flight_ps(),
        json_number(r.mir_cost.total_pj),
        json_number(r.link_pj())
    );
    for (i, (channel, words)) in r.committed.iter().enumerate() {
        if i != 0 {
            out.push(',');
        }
        let _ = write!(out, r#"{{"channel":{},"words":{:?}}}"#, channel.0, words);
    }
    out.push_str(r#"],"islands":["#);
    for (i, (region, island)) in case
        .program
        .topology
        .regions
        .iter()
        .zip(&r.forward.islands)
        .enumerate()
    {
        if i != 0 {
            out.push(',');
        }
        let _ = write!(
            out,
            r#"{{"region":{},"arch":"{}","period_ps":{},"active":{},"send_stalls":{},"recv_stalls":{}}}"#,
            region.id.0,
            region.arch.name(),
            island.spec.clock.period_ps,
            island.ticks.active_ticks,
            island.ticks.send_stalls,
            island.ticks.recv_stalls
        );
    }
    out.push_str(r#"],"channels":["#);
    for (i, ch) in case.program.topology.channels.iter().enumerate() {
        if i != 0 {
            out.push(',');
        }
        let _ = write!(
            out,
            r#"{{"channel":{},"src":{},"dst":{},"capacity":{},"word_bits":{}}}"#,
            ch.id.0, ch.src.0, ch.dst.0, ch.capacity, ch.word_bits
        );
    }
    out.push_str(r#"],"forward":"#);
    run_json(out, &r.forward);
    out.push_str(r#","backward":"#);
    run_json(out, &r.backward);
    if let Some(ai) = &case.inference {
        let _ = write!(
            out,
            concat!(
                r#","inference":{{"compute_ps":{},"compute_pj":{},"retention_pj":{},"#,
                r#""traces_per_s":{},"inferences_per_s":{},"total_pj":{}}}"#
            ),
            ai.compute_ps,
            json_number(ai.compute_pj),
            json_number(ai.retention_pj),
            json_number(ai.traces_per_s),
            json_number(ai.inferences_per_s),
            json_number(ai.total_pj)
        );
    }
    out.push('}');
}

/// RFC 8259 JSON in input case order, with links in declaration order.
pub fn to_json(cases: &[BridgeCase]) -> String {
    let mut out = String::from(
        r#"{"schema":"recant.engine.spatial_mir_bridge.v1","edition":"2028","provenance":"#,
    );
    push_json_str(&mut out, PROVENANCE);
    out.push_str(r#","model":"#);
    push_json_str(&mut out, MODEL);
    out.push_str(r#","cases":["#);
    for (i, case) in cases.iter().enumerate() {
        if i != 0 {
            out.push(',');
        }
        case_json(&mut out, case);
    }
    out.push_str("]}\n");
    out
}

/// Compact comparison and separate inference cost table.
pub fn to_markdown(cases: &[BridgeCase]) -> String {
    let mut out = format!("# Edition 2028 spatial MIR bridge\n\n{PROVENANCE}\n\n");
    out.push_str("Each trace matched round-robin MIR registers, FIFO order, transfers and receipts bit for bit. The timed inverse restored the full initial image. Committed traces rejected reversal and restored the first pre-commit checkpoint before inversion.\n\n");
    out.push_str("## Timed fabric [I] UNCALIBRATED\n\n| Case | Fabric | Words | Committed | Elapsed ps | Max flight ps | Send stalls | Receive stalls | E/O | O/E | MIR link pJ | Timed link pJ | Fabric pJ | Inverse ps |\n|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|\n");
    for case in cases {
        let r = &case.run;
        let f = &r.forward;
        let _ = writeln!(
            out,
            "| {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} |",
            cell(&case.name),
            fabric(case),
            f.internal_words,
            r.horizon.committed_words,
            f.elapsed_ps,
            r.max_flight_ps(),
            f.total_send_stalls,
            f.total_recv_stalls,
            f.eo_events,
            f.oe_events,
            md_number(r.mir_cost.total_pj, 3),
            md_number(r.link_pj(), 3),
            md_number(f.total_pj, 3),
            r.backward.elapsed_ps
        );
    }
    if cases.iter().any(|c| c.inference.is_some()) {
        let _ = writeln!(out, "\n## Inference [I] UNCALIBRATED\n\n{MODEL}\n");
        out.push_str("| Model | Fabric | Trace/s | Compute ps | Serial inferences/s | Compute pJ | Retention pJ | Total pJ |\n|---|---|---:|---:|---:|---:|---:|---:|\n");
        for case in cases {
            if let Some(ai) = &case.inference {
                let _ = writeln!(
                    out,
                    "| {} | {} | {} | {} | {} | {} | {} | {} |",
                    cell(&case.name),
                    fabric(case),
                    md_number(ai.traces_per_s, 2),
                    ai.compute_ps,
                    md_number(ai.inferences_per_s, 2),
                    md_number(ai.compute_pj, 3),
                    md_number(ai.retention_pj, 3),
                    md_number(ai.total_pj, 3)
                );
            }
        }
    }
    out
}
