//! Deterministic strict RFC 8259 JSON and escaped Markdown rendering for the
//! 4-link physical spatial channel fabric and Kahn stall-invariance reports.

use std::fmt::Write;

use crate::gals_render::cell;
use crate::hybrid_report::push_json_str;

use super::{
    LinkComparisonRow, PROVENANCE, SCHEMA_VERSION, SpatialFabricReport, SpatialLinkKind,
    SpatialRunStats, TortureCaseResult,
};

const CHECKS: &str = "Every configuration verifies bit-exact forward parity with uncut reference outputs, zero leftover FIFO words, zero internal burn, exact EOE and energy accounting, commit-horizon fail-closed reversal rejection, and exact pre-commit backward restoration.";

/// Normalize IEEE 754 negative zero to positive zero.
pub(crate) fn normalize_zero(x: f64) -> f64 {
    if x == 0.0 { 0.0 } else { x }
}

/// Format a finite floating-point value for strict RFC 8259 JSON with zero `-0.0`.
pub(crate) fn json_number(x: f64) -> String {
    if x.is_finite() {
        let v = normalize_zero(x);
        format!("{v:?}")
    } else {
        "null".into()
    }
}

/// Format a finite floating-point value for Markdown tables with zero `-0.0`.
pub(crate) fn md_number(x: f64, prec: usize) -> String {
    if x.is_finite() {
        let v = normalize_zero(x);
        let formatted = format!("{v:.prec$}");
        let neg_zero = format!("-{:.prec$}", 0.0);
        if formatted == neg_zero {
            format!("{:.prec$}", 0.0)
        } else {
            formatted
        }
    } else {
        "—".into()
    }
}

pub(crate) fn run_json(out: &mut String, run: &SpatialRunStats) {
    let _ = write!(
        out,
        concat!(
            r#"{{"direction":"{:?}","elapsed_ps":{},"internal_words":{},"internal_burn":{},"#,
            r#""eo_events":{},"oe_events":{},"eoe_events":{},"#,
            r#""total_send_stalls":{},"total_recv_stalls":{},"#,
            r#""compute_pj":{},"transport_pj":{},"conversion_pj":{},"total_pj":{},"#,
            r#""throughput_words_per_ns":{},"links":["#
        ),
        run.direction,
        run.elapsed_ps,
        run.internal_words,
        run.internal_burn,
        run.eo_events,
        run.oe_events,
        run.eoe_events(),
        run.total_send_stalls,
        run.total_recv_stalls,
        json_number(run.compute_pj),
        json_number(run.transport_pj),
        json_number(run.conversion_pj),
        json_number(run.total_pj),
        json_number(run.throughput_words_per_ns)
    );
    for (i, link) in run.links.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let (a, tx) = link.channel.from;
        let (b, rx) = link.channel.to;
        let t = &link.traffic;
        let _ = write!(
            out,
            concat!(
                r#"{{"from":[{},{}],"to":[{},{}],"kind":"{}","synchronizer_active":{},"#,
                r#""effective_flight_ps":{},"words":{},"max_occupancy":{},"peak_busy_lanes":{},"#,
                r#""peak_lane_utilization":{},"flight_ps":{},"flight_cycles":{},"#,
                r#""eo_events":{},"oe_events":{},"transport_pj":{},"conversion_pj":{},"energy_pj":{}}}"#
            ),
            a,
            tx,
            b,
            rx,
            link.kind.key(),
            link.synchronizer_active,
            link.effective_flight_ps,
            t.words,
            t.max_occupancy,
            t.peak_busy_lanes,
            json_number(t.peak_lane_utilization),
            t.flight_ps,
            t.flight_cycles,
            link.eo_events,
            link.oe_events,
            json_number(link.transport_pj),
            json_number(link.conversion_pj),
            json_number(t.energy_pj)
        );
    }
    out.push_str("]}");
}

fn comparison_row_json(out: &mut String, row: &LinkComparisonRow) {
    out.push_str(r#"{"workload":"#);
    push_json_str(out, &row.workload);
    out.push_str(r#","link_kind":"#);
    push_json_str(out, row.link_kind.key());
    let _ = write!(
        out,
        concat!(
            r#","link_label":"{}","fifo_depth_words":{},"island_count":{},"channel_count":{},"#,
            r#""words_per_crossing":{},"committed_words":{},"horizon_events":{},"#,
            r#""horizon_reject_verified":{},"backward_restored":{},"output":{:?},"forward":"#
        ),
        row.link_kind.label(),
        row.fifo_depth_words,
        row.island_count,
        row.channel_count,
        row.words_per_crossing,
        row.committed_words,
        row.horizon_events,
        row.horizon_reject_verified,
        row.backward_restored,
        row.output
    );
    run_json(out, &row.forward);
    out.push_str(r#","backward":"#);
    run_json(out, &row.backward);
    out.push('}');
}

fn torture_case_json(out: &mut String, case: &TortureCaseResult) {
    out.push_str(r#"{"workload":"#);
    push_json_str(out, &case.workload);
    out.push_str(r#","link_kind":"#);
    push_json_str(out, case.link_kind.key());
    out.push_str(r#","clock_profile":"#);
    push_json_str(out, &case.clock_profile);
    let _ = write!(
        out,
        concat!(
            r#","period_a_ps":{},"period_b_ps":{},"fifo_depth_words":{},"#,
            r#""synchronizer_active":{},"forward_elapsed_ps":{},"backward_elapsed_ps":{},"#,
            r#""internal_words":{},"internal_burn":{},"forward_eo_events":{},"#,
            r#""forward_oe_events":{},"forward_stalls":{},"backward_stalls":{},"#,
            r#""peak_fifo_occupancy":{},"forward_total_pj":{},"forward_link_pj":{},"#,
            r#""throughput_words_per_ns":{},"forward_exact":{},"backward_restored":{}}}"#
        ),
        case.period_a_ps,
        case.period_b_ps,
        case.fifo_depth_words,
        case.synchronizer_active,
        case.forward_elapsed_ps,
        case.backward_elapsed_ps,
        case.internal_words,
        case.internal_burn,
        case.forward_eo_events,
        case.forward_oe_events,
        case.forward_stalls,
        case.backward_stalls,
        case.peak_fifo_occupancy,
        json_number(case.forward_total_pj),
        json_number(case.forward_link_pj),
        json_number(case.throughput_words_per_ns),
        case.forward_exact,
        case.backward_restored
    );
}

impl SpatialFabricReport {
    /// Emit deterministic strict RFC 8259 JSON with zero `-0.0` artifacts and
    /// explicit `[I] UNCALIBRATED` provenance.
    pub fn to_json(&self) -> String {
        let mut out = String::from(r#"{"schema_version":"#);
        push_json_str(&mut out, SCHEMA_VERSION);
        out.push_str(r#","calibration_tag":"[I] UNCALIBRATED","provenance":"#);
        push_json_str(&mut out, PROVENANCE);
        out.push_str(r#","checks":"#);
        push_json_str(&mut out, CHECKS);
        let _ = write!(
            out,
            r#","max_ticks":{},"comparison_rows":["#,
            self.max_ticks
        );
        for (i, row) in self.comparison_rows.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            comparison_row_json(&mut out, row);
        }
        let s = &self.torture_summary;
        let _ = write!(
            out,
            concat!(
                r#"],"torture_summary":{{"total_configs":{},"passed_configs":{},"#,
                r#""clock_profiles":{},"fifo_depths":{:?},"workloads":["#
            ),
            s.total_configs, s.passed_configs, s.clock_profiles, s.fifo_depths
        );
        for (i, w) in s.workloads.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            push_json_str(&mut out, w);
        }
        let _ = write!(
            out,
            concat!(
                r#"],"max_forward_stalls":{},"total_forward_stalls":{},"#,
                r#""total_internal_words":{},"total_internal_burn":{}}},"torture_cases":["#
            ),
            s.max_forward_stalls,
            s.total_forward_stalls,
            s.total_internal_words,
            s.total_internal_burn
        );
        for (i, case) in self.torture_cases.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            torture_case_json(&mut out, case);
        }
        out.push_str("]}\n");
        out
    }

    /// Emit escaped Markdown comparison and torture-suite summary tables with
    /// explicit `[I] UNCALIBRATED` disclosures before every table.
    pub fn to_markdown(&self) -> String {
        let mut out =
            format!("# 4-Link Physical Spatial Channel Fabric\n\n{PROVENANCE}\n\n{CHECKS}\n\n");
        out.push_str("## 4-Link Workload Comparison ([I] UNCALIBRATED)\n\n");
        out.push_str("| Workload | Link | Key | Forward ps | Link pJ | Conv pJ | Total pJ | E→O / O→E | Stalls (S/R) | Throughput (w/ns) | Internal Words | Burn | Commit Words | Horizon Reject | Restored |\n");
        out.push_str("|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---|---|\n");
        for row in &self.comparison_rows {
            let f = &row.forward;
            let _ = writeln!(
                out,
                "| {} | {} | {} | {} | {} | {} | {} | {} / {} | {} / {} | {} | {} | {} | {} | {} | {} |",
                cell(&row.workload),
                cell(row.link_kind.label()),
                cell(row.link_kind.key()),
                f.elapsed_ps,
                md_number(f.transport_pj + f.conversion_pj, 4),
                md_number(f.conversion_pj, 4),
                md_number(f.total_pj, 4),
                f.eo_events,
                f.oe_events,
                f.total_send_stalls,
                f.total_recv_stalls,
                md_number(f.throughput_words_per_ns, 4),
                f.internal_words,
                f.internal_burn,
                row.committed_words,
                if row.horizon_reject_verified {
                    "yes"
                } else {
                    "no"
                },
                if row.backward_restored { "yes" } else { "no" }
            );
        }

        let s = &self.torture_summary;
        out.push_str("\n## Kahn Stall-Invariance Torture Suite ([I] UNCALIBRATED)\n\n");
        let _ = writeln!(
            out,
            "Verified **{} / {}** configurations across **{}** clock profiles, FIFO depths `{:?}`, and all 4 physical links (`{}`, `{}`, `{}`, `{}`). Total forward stalls: **{}** (max single config: **{}**). Total internal words: **{}** with **{}** internal burn.\n",
            s.passed_configs,
            s.total_configs,
            s.clock_profiles,
            s.fifo_depths,
            SpatialLinkKind::SyncWire.key(),
            SpatialLinkKind::HybridBond.key(),
            SpatialLinkKind::SerDes.key(),
            SpatialLinkKind::OpticalWdm.key(),
            s.total_forward_stalls,
            s.max_forward_stalls,
            s.total_internal_words,
            s.total_internal_burn
        );
        out.push_str("| Link | Key | Configs Passed | Prime Configs | Sync Active | Min / Max Forward ps | Min / Max Link pJ | Total Forward Stalls | Total Internal Words | Burn |\n");
        out.push_str("|---|---|---:|---:|---:|---:|---:|---:|---:|---:|\n");
        for kind in SpatialLinkKind::ALL {
            let group: Vec<_> = self
                .torture_cases
                .iter()
                .filter(|c| c.link_kind == kind)
                .collect();
            let passed = group
                .iter()
                .filter(|c| c.forward_exact && c.backward_restored && c.internal_burn == 0)
                .count();
            let prime = group
                .iter()
                .filter(|c| c.clock_profile.starts_with("prime_"))
                .count();
            let sync_active = group.iter().filter(|c| c.synchronizer_active).count();
            let min_ps = group
                .iter()
                .map(|c| c.forward_elapsed_ps)
                .min()
                .unwrap_or(0);
            let max_ps = group
                .iter()
                .map(|c| c.forward_elapsed_ps)
                .max()
                .unwrap_or(0);
            let min_pj = group
                .iter()
                .map(|c| c.forward_link_pj)
                .fold(f64::INFINITY, f64::min);
            let max_pj = group
                .iter()
                .map(|c| c.forward_link_pj)
                .fold(f64::NEG_INFINITY, f64::max);
            let stalls: u64 = group.iter().map(|c| c.forward_stalls).sum();
            let words: u64 = group.iter().map(|c| c.internal_words).sum();
            let burn: u64 = group.iter().map(|c| c.internal_burn).sum();
            let _ = writeln!(
                out,
                "| {} | {} | {} / {} | {} | {} | {} / {} | {} / {} | {} | {} | {} |",
                cell(kind.label()),
                cell(kind.key()),
                passed,
                group.len(),
                prime,
                sync_active,
                min_ps,
                max_ps,
                md_number(min_pj, 4),
                md_number(max_pj, 4),
                stalls,
                words,
                burn
            );
        }
        out
    }
}
