//! Fixed-order reports. Reuse the GALS numeric and cell encoders and
//! the hybrid partitioner's JSON string escaping.

use std::fmt::Write;

use crate::gals_render::{cell, number};
use crate::hetero_exec::HeteroRun;
use crate::hetero_report::{HeteroReport, PROVENANCE};
use crate::hybrid_report::push_json_str;

const CHECKS: &str = "All outputs match the uncut engine. Each traversal counts one conversion per word at each electrical/optical boundary, including both host interfaces. The inverse restores every island and queue.";
const MODEL: &str = "Photonic placement covers eligible stages only. DP minimizes forward energy. Both electrical host relays and base transport are common to all placements and included in dynamic totals.";

fn run_json(out: &mut String, run: &HeteroRun) {
    let _ = write!(
        out,
        concat!(
            r#"{{"elapsed_ps":{},"eo_events":{},"oe_events":{},"eoe_events":{},"#,
            r#""total_pj":{},"islands":["#
        ),
        run.elapsed_ps,
        run.eo_events,
        run.oe_events,
        run.eoe_events(),
        number(run.total_pj)
    );
    for (i, island) in run.islands.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let spec = &island.spec;
        let t = island.ticks;
        out.push_str(r#"{"name":"#);
        push_json_str(out, &spec.name);
        let _ = write!(
            out,
            concat!(
                r#","tech":"{:?}","period_ps":{},"phase_ps":{},"pj_per_op":{},"#,
                r#""active_ticks":{},"send_stalls":{},"recv_stalls":{},"#,
                r#""issued_ops":{},"elapsed_ps":{},"compute_pj":{}}}"#
            ),
            spec.tech,
            spec.clock.period_ps,
            spec.clock.phase_ps,
            number(spec.pj_per_op),
            t.active_ticks,
            t.send_stalls,
            t.recv_stalls,
            island.issued_ops,
            island.elapsed_ps,
            number(island.compute_pj)
        );
    }
    out.push_str(r#"],"bridges":["#);
    for (i, b) in run.bridges.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let (a, tx) = b.bridge.from;
        let (z, rx) = b.bridge.to;
        let t = &b.traffic;
        let _ = write!(
            out,
            concat!(
                r#"{{"from":[{},{}],"to":[{},{}],"kind":"{:?}","words":{},"#,
                r#""eo_events":{},"oe_events":{},"max_occupancy":{},"peak_busy_lanes":{},"#,
                r#""flight_ps":{},"transport_pj":{},"conversion_pj":{},"energy_pj":{}}}"#
            ),
            a,
            tx,
            z,
            rx,
            b.kind,
            t.words,
            b.eo_events,
            b.oe_events,
            t.max_occupancy,
            t.peak_busy_lanes,
            t.flight_ps,
            number(b.transport_pj),
            number(b.conversion_pj),
            number(t.energy_pj)
        );
    }
    out.push_str("]}");
}

impl HeteroReport {
    /// Strict RFC 8259 JSON. Non-finite values in edited records become null.
    pub fn to_json(&self) -> String {
        let mut out = String::from(r#"{"schema_version":"1.0.0","provenance":"#);
        push_json_str(&mut out, PROVENANCE);
        out.push_str(r#","checks":"#);
        push_json_str(&mut out, CHECKS);
        out.push_str(r#","model":"#);
        push_json_str(&mut out, MODEL);
        let c = self.conditions;
        let t = c.transceiver;
        let _ = write!(
            out,
            concat!(
                r#","depth":{},"wavelength_lanes":{},"eo_latency_ps":{},"eo_pj_per_word":{},"#,
                r#""oe_latency_ps":{},"oe_pj_per_word":{},"rows":["#
            ),
            c.depth,
            c.wavelength_lanes,
            t.eo.latency_ps,
            number(t.eo.pj_per_word),
            t.oe.latency_ps,
            number(t.oe.pj_per_word)
        );
        for (i, row) in self.rows.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str(r#"{"workload":"#);
            push_json_str(&mut out, &row.workload);
            let _ = write!(
                out,
                concat!(
                    r#","architecture":"{:?}","static_dp_eoe_crossings":{},"#,
                    r#""words_per_crossing":{},"assignment":["#
                ),
                row.architecture, row.placement.eoe_crossings, row.words_per_crossing
            );
            for (j, domain) in row.placement.assignment.iter().enumerate() {
                if j > 0 {
                    out.push(',');
                }
                let _ = write!(out, r#""{domain:?}""#);
            }
            let _ = write!(out, r#"],"output":{:?},"forward":"#, row.output);
            run_json(&mut out, &row.forward);
            out.push_str(r#","backward":"#);
            run_json(&mut out, &row.backward);
            out.push('}');
        }
        out.push_str("]}\n");
        out
    }

    /// Show both calendars, with one row per placement. The static count
    /// is in vectors and the dynamic counts are in individual words.
    pub fn to_markdown(&self) -> String {
        let mut out = format!(
            "# Heterogeneous reversible execution\n\n{PROVENANCE}\n\n{MODEL}\n\n{CHECKS}\n\n"
        );
        out.push_str("| Workload | Architecture | DP cuts × words | Forward E→O / O→E | Forward ps | Forward pJ | Reverse E→O / O→E | Reverse ps | Reverse pJ |\n");
        out.push_str("|---|---|---:|---:|---:|---:|---:|---:|---:|\n");
        for row in &self.rows {
            let f = &row.forward;
            let b = &row.backward;
            let _ = writeln!(
                out,
                "| {} | {:?} | {} × {} | {} / {} | {} | {} | {} / {} | {} | {} |",
                cell(&row.workload),
                row.architecture,
                row.placement.eoe_crossings,
                row.words_per_crossing,
                f.eo_events,
                f.oe_events,
                f.elapsed_ps,
                number(f.total_pj),
                b.eo_events,
                b.oe_events,
                b.elapsed_ps,
                number(b.total_pj)
            );
        }
        out.push_str("\n| Workload | Architecture | Islands in forward order |\n|---|---|---|\n");
        for row in &self.rows {
            let names: Vec<_> = row
                .forward
                .islands
                .iter()
                .map(|i| format!("{} ({:?})", cell(&i.spec.name), i.spec.tech))
                .collect();
            let _ = writeln!(
                out,
                "| {} | {:?} | {} |",
                cell(&row.workload),
                row.architecture,
                names.join(" → ")
            );
        }
        out
    }
}
