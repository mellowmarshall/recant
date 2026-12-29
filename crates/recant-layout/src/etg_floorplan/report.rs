#![doc = "Deterministic JSON and Markdown report formatting for Track 2 ETG/ATG floorplan and QP clock equalization runs."]

use std::fmt::Write;

use super::Track2BenchmarkResult;
use crate::island_floorplan_report::{cell, quote};

const SCHEMA: &str = "recant.layout.track2_etg_atg_qp.v1";

#[doc = "Dual JSON and Markdown summary of a Track 2 benchmark suite."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Track2Report {
    #[doc = "RFC 8259 JSON summary."]
    pub json: String,
    #[doc = "Markdown quantitative tables."]
    pub markdown: String,
}

#[doc = "Render complete deterministic JSON and Markdown tables for Track 2 results."]
pub fn render_track2_report(results: &[Track2BenchmarkResult]) -> Track2Report {
    let mut md = String::new();
    writeln!(
        md,
        "# Track 2 — ETG/ATG Floorplan Pass & Convex QP Clock Equalization\n"
    )
    .unwrap();
    writeln!(
        md,
        "## 1. ETG k-Way Convex-Hull Floorplan vs 2-Way Min-Cut & Naive Baselines\n"
    )
    .unwrap();
    writeln!(
        md,
        "| Benchmark | Macros | k>=3 Nets | Naive k>=3 ETG (bit-um) | 2-Way Min-Cut k>=3 ETG | ETG Pass k>=3 ETG | vs Naive | vs Min-Cut | Uncut Blind-Spot Nets | Blind-Spot ETG (bit-um) | ETG>1D Excess (bit-um) |"
    )
    .unwrap();
    writeln!(
        md,
        "|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|"
    )
    .unwrap();

    let mut json_entries = Vec::with_capacity(results.len());
    for res in results {
        let fp = &res.floorplan;
        let mc = &fp.mincut_2way.metrics;
        writeln!(
            md,
            "| {} | {} | {} | {:.1} | {:.1} | {:.1} | {:.2}% | {:.2}% | {} | {:.1} | {:.1} |",
            cell(&fp.name),
            fp.macro_count,
            fp.k3_hyperedge_count,
            fp.naive.metrics.k3_etg_bit_um,
            mc.k3_etg_bit_um,
            fp.etg_optimized.metrics.k3_etg_bit_um,
            fp.k3_etg_reduction_vs_naive_pct,
            fp.k3_etg_reduction_vs_mincut_pct,
            mc.uncut_k3_blindspot_nets,
            mc.uncut_k3_blindspot_bit_um,
            mc.k3_etg_excess_over_2way_bit_um,
        )
        .unwrap();

        let cq = &res.clock_qp;
        json_entries.push(format!(
            concat!(
                r#"{{"name":{},"macros":{},"k3_nets":{},"#,
                r#""naive_k3_etg_bit_um":{:.4},"mincut_k3_etg_bit_um":{:.4},"etg_opt_k3_etg_bit_um":{:.4},"#,
                r#""k3_reduction_vs_naive_pct":{:.4},"k3_reduction_vs_mincut_pct":{:.4},"#,
                r#""mincut_uncut_blindspots":{},"mincut_uncut_etg_bit_um":{:.4},"#,
                r#""qp_kkt_residual":{:.3e},"#,
                r#""naive_imbalance_pct":{:.4},"greedy_imbalance_pct":{:.4},"#,
                r#""qp_5b_imbalance_pct":{:.4},"qp_8b_win_s12_imbalance_pct":{:.4},"#,
                r#""naive_detune_ppm":{:.2},"greedy_detune_ppm":{:.2},"#,
                r#""qp_5b_detune_ppm":{:.2},"qp_8b_win_s12_detune_ppm":{:.2},"#,
                r#""qp_8b_inl_detune_ppm":{:.2},"#,
                r#""qp_5b_energy_delta_pct":{:.4},"qp_8b_energy_delta_pct":{:.4},"#,
                r#""dead008_coord_coupled":{},"atg_gate_pass":{}}}"#
            ),
            quote(&fp.name),
            fp.macro_count,
            fp.k3_hyperedge_count,
            fp.naive.metrics.k3_etg_bit_um,
            mc.k3_etg_bit_um,
            fp.etg_optimized.metrics.k3_etg_bit_um,
            fp.k3_etg_reduction_vs_naive_pct,
            fp.k3_etg_reduction_vs_mincut_pct,
            mc.uncut_k3_blindspot_nets,
            mc.uncut_k3_blindspot_bit_um,
            cq.qp_kkt_residual,
            cq.naive.worst_active_imbalance_pct,
            cq.greedy_rotation.worst_active_imbalance_pct,
            cq.qp_discrete_5bit.worst_active_imbalance_pct,
            cq.qp_discrete_win_s12_8bit.worst_active_imbalance_pct,
            cq.naive.worst_detuning_ppm,
            cq.greedy_rotation.worst_detuning_ppm,
            cq.qp_discrete_5bit.worst_detuning_ppm,
            cq.qp_discrete_win_s12_8bit.worst_detuning_ppm,
            cq.win_s12_inl_worst_detuning_ppm,
            cq.qp_discrete_5bit.energy_penalty_vs_naive_pct,
            cq.qp_discrete_win_s12_8bit.energy_penalty_vs_naive_pct,
            cq.dead008_audit.coordinate_coupled,
            res.atg_summary.all_pass,
        ));
    }

    writeln!(
        md,
        "\n## 2. Convex QP Resonant Power-Clock Equalization (DEAD-008 Coordinate-Verified)\n"
    )
    .unwrap();
    writeln!(
        md,
        "| Benchmark | Naive Imbal % | Greedy Imbal % | QP-5b Imbal % | QP-8b WIN-S12 % | Naive ppm | Greedy ppm | QP-5b ppm | QP-8b ppm | WIN-S12 INL ppm | QP-8b dE % | KKT Res |"
    )
    .unwrap();
    writeln!(
        md,
        "|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|"
    )
    .unwrap();
    for res in results {
        let cq = &res.clock_qp;
        writeln!(
            md,
            "| {} | {:.2}% | {:.2}% | {:.2}% | {:.2}% | {:.1} | {:.1} | {:.1} | {:.1} | {:.1} | {:+.3}% | {:.2e} |",
            cell(&cq.name),
            cq.naive.worst_active_imbalance_pct,
            cq.greedy_rotation.worst_active_imbalance_pct,
            cq.qp_discrete_5bit.worst_active_imbalance_pct,
            cq.qp_discrete_win_s12_8bit.worst_active_imbalance_pct,
            cq.naive.worst_detuning_ppm,
            cq.greedy_rotation.worst_detuning_ppm,
            cq.qp_discrete_5bit.worst_detuning_ppm,
            cq.qp_discrete_win_s12_8bit.worst_detuning_ppm,
            cq.win_s12_inl_worst_detuning_ppm,
            cq.qp_discrete_win_s12_8bit.energy_penalty_vs_naive_pct,
            cq.qp_kkt_residual,
        )
        .unwrap();
    }

    writeln!(
        md,
        "\n## 3. 3D TSV / Photonic WDM Escape vs WIN-S10/WIN-S02 Copy-Gate Trade-Off (Top k>=3 Net per Benchmark)\n"
    )
    .unwrap();
    writeln!(
        md,
        "| Benchmark | Net | k | Bits | ETG (bit-um) | 3D TSV Save % | WDM Save % | Planar fJ | WIN-S10 Copy fJ | WIN-S02 Copy fJ | 3D TSV fJ | WDM fJ | Best Mode |"
    )
    .unwrap();
    writeln!(
        md,
        "|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---|"
    )
    .unwrap();
    for res in results {
        if let Some(top) = res.floorplan.escape_tradeoffs.iter().max_by(|a, b| {
            a.etg_wire_capacity_bit_um
                .total_cmp(&b.etg_wire_capacity_bit_um)
        }) {
            writeln!(
                md,
                "| {} | {} | {} | {} | {:.1} | {:.1}% | {:.1}% | {:.2} | {:.2} | {:.2} | {:.2} | {:.2} | {} |",
                cell(&res.floorplan.name),
                cell(&top.net_id),
                top.terminal_count,
                top.bit_width,
                top.etg_wire_capacity_bit_um,
                top.hybrid_3d_tsv.planar_wire_savings_pct,
                top.photonic_wdm.planar_wire_savings_pct,
                top.planar.energy_fj_per_word,
                top.copy_gate_win_s10.energy_fj_per_word,
                top.copy_gate_win_s02.energy_fj_per_word,
                top.hybrid_3d_tsv.energy_fj_per_word,
                top.photonic_wdm.energy_fj_per_word,
                top.recommended.as_str(),
            )
            .unwrap();
        }
    }

    let json = format!(
        r#"{{"schema":"{SCHEMA}","benchmarks":[{}]}}"#,
        json_entries.join(",")
    );
    Track2Report { json, markdown: md }
}
