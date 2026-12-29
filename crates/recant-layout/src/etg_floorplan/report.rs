#![doc = "Deterministic JSON and Markdown report formatting for static ETG convex-hull and ATG routing-bound audits."]

use std::fmt::Write;

use super::StaticEtgAtgResult;
use crate::island_floorplan_report::{cell, quote};

const SCHEMA: &str = "recant.layout.etg_atg_static.v1";

#[doc = "Dual JSON and Markdown summary of static ETG/ATG analysis results."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StaticEtgReport {
    #[doc = "RFC 8259 JSON summary."]
    pub json: String,
    #[doc = "Markdown quantitative table."]
    pub markdown: String,
}

#[doc = "Render deterministic JSON and Markdown tables for static ETG/ATG results."]
pub fn render_static_etg_report(results: &[StaticEtgAtgResult]) -> StaticEtgReport {
    let mut md = String::new();
    writeln!(
        md,
        "# Static ETG Convex-Hull & Fail-Closed ATG Routing-Bound Analysis\n"
    )
    .unwrap();
    writeln!(
        md,
        "| Benchmark | Macros | Tiers [T0,T1] | k>=3 Nets | Total ETG (bit-um) | k>=3 ETG (bit-um) | k>=3 HPWL (bit-um) | k>=3 1D Excess (bit-um) | Peak / Cap Tracks | ATG (pass/viol/coll) |"
    )
    .unwrap();
    writeln!(md, "|---|---:|---|---:|---:|---:|---:|---:|---:|---|").unwrap();

    let mut json_entries = Vec::with_capacity(results.len());
    for res in results {
        let m = &res.evaluation.metrics;
        let a = &res.atg_summary;
        writeln!(
            md,
            "| {} | {} | [{},{}] | {} | {:.1} | {:.1} | {:.1} | {:.1} | {} / {} | {} ({}/{}/{}) |",
            cell(&res.name),
            res.macro_count,
            m.tier_counts[0],
            m.tier_counts[1],
            res.k3_hyperedge_count,
            m.total_etg_bit_um,
            m.k3_etg_bit_um,
            m.k3_hpwl_bit_um,
            m.k3_etg_excess_over_2way_bit_um,
            m.peak_tracks,
            res.track_capacity,
            if a.all_pass { "PASS" } else { "FAIL" },
            a.passed,
            a.wire_violations,
            a.info_collapses,
        )
        .unwrap();

        json_entries.push(format!(
            concat!(
                r#"{{"name":{},"macros":{},"tier_counts":[{},{}],"hyperedges":{},"k3_nets":{},"#,
                r#""total_etg_bit_um":{:.4},"k3_etg_bit_um":{:.4},"#,
                r#""total_hpwl_bit_um":{:.4},"k3_hpwl_bit_um":{:.4},"#,
                r#""k3_single_axis_span_bit_um":{:.4},"k3_etg_excess_over_2way_bit_um":{:.4},"#,
                r#""peak_tracks":{},"track_capacity":{},"overflow_tracks":{},"#,
                r#""atg_alpha":{:.6},"atg_beta":{:.6},"atg_all_pass":{},"#,
                r#""atg_passed":{},"atg_wire_violations":{},"atg_info_collapses":{}}}"#
            ),
            quote(&res.name),
            res.macro_count,
            m.tier_counts[0],
            m.tier_counts[1],
            res.hyperedge_count,
            res.k3_hyperedge_count,
            m.total_etg_bit_um,
            m.k3_etg_bit_um,
            m.total_hpwl_bit_um,
            m.k3_hpwl_bit_um,
            m.k3_single_axis_span_bit_um,
            m.k3_etg_excess_over_2way_bit_um,
            m.peak_tracks,
            res.track_capacity,
            m.overflow_tracks,
            a.alpha,
            a.beta,
            a.all_pass,
            a.passed,
            a.wire_violations,
            a.info_collapses,
        ));
    }

    let json = format!(
        r#"{{"schema":"{SCHEMA}","benchmarks":[{}]}}"#,
        json_entries.join(",")
    );
    StaticEtgReport { json, markdown: md }
}
