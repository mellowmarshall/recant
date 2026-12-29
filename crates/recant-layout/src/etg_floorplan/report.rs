#![doc = "Deterministic JSON and Markdown report formatting for Track 2 ETG/ATG floorplan and convex QP clock equalization runs."]

use std::fmt::Write;

use super::Track2BenchmarkResult;
use crate::island_floorplan_report::{cell, quote};

const SCHEMA: &str = "recant.layout.track2_etg_atg_qp.v2";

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
        "# Track 2 — ETG/ATG Floorplan Pass & Convex QP Clock Equalization (v2)\n"
    )
    .unwrap();
    writeln!(
        md,
        "## 1. ETG k-Way Convex-Hull Floorplan vs Genuine 2D FM Min-Cut & Naive Row-Major (ETG & HPWL)\n"
    )
    .unwrap();
    writeln!(
        md,
        "| Benchmark | Macros | Tiers [T0,T1] | k>=3 Nets | Naive ETG | 2D FM ETG | ETG Pass ETG | vs 2D FM | Naive HPWL | 2D FM HPWL | ETG HPWL | FM Uncut Blind-Spots (bit-um) |"
    )
    .unwrap();
    writeln!(
        md,
        "|---|---:|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|"
    )
    .unwrap();

    let mut json_entries = Vec::with_capacity(results.len());
    for res in results {
        let fp = &res.floorplan;
        let nm = &fp.naive.metrics;
        let mc = &fp.mincut_2way.metrics;
        let op = &fp.etg_optimized.metrics;
        writeln!(
            md,
            "| {} | {} | [{},{}] | {} | {:.1} | {:.1} | {:.1} | {:+.2}% | {:.1} | {:.1} | {:.1} | {} ({:.1}) |",
            cell(&fp.name),
            fp.macro_count,
            op.tier_counts[0],
            op.tier_counts[1],
            fp.k3_hyperedge_count,
            nm.k3_etg_bit_um,
            mc.k3_etg_bit_um,
            op.k3_etg_bit_um,
            fp.k3_etg_reduction_vs_mincut_pct,
            nm.k3_hpwl_bit_um,
            mc.k3_hpwl_bit_um,
            op.k3_hpwl_bit_um,
            mc.uncut_k3_blindspot_nets,
            mc.uncut_k3_blindspot_bit_um,
        )
        .unwrap();

        let cq = &res.clock_qp;
        json_entries.push(format!(
            concat!(
                r#"{{"name":{},"macros":{},"tier_counts":[{},{}],"k3_nets":{},"#,
                r#""naive_k3_etg_bit_um":{:.4},"fm_2d_k3_etg_bit_um":{:.4},"etg_opt_k3_etg_bit_um":{:.4},"#,
                r#""naive_k3_hpwl_bit_um":{:.4},"fm_2d_k3_hpwl_bit_um":{:.4},"etg_opt_k3_hpwl_bit_um":{:.4},"#,
                r#""k3_etg_reduction_vs_naive_pct":{:.4},"k3_etg_reduction_vs_fm_pct":{:.4},"#,
                r#""fm_uncut_blindspots":{},"fm_uncut_etg_bit_um":{:.4},"#,
                r#""qp_kkt_converged":{},"qp_kkt_max_residual":{:.3e},"#,
                r#""naive_imbalance_pct":{:.4},"greedy_imbalance_pct":{:.4},"#,
                r#""qp_5b_imbalance_pct":{:.4},"qp_8b_win_s12_imbalance_pct":{:.4},"#,
                r#""naive_interphase_ppm":{:.2},"greedy_interphase_ppm":{:.2},"#,
                r#""qp_5b_interphase_ppm":{:.2},"qp_8b_interphase_ppm":{:.2},"#,
                r#""qp_5b_fixed_l_abs_ppm":{:.2},"qp_8b_fixed_l_abs_ppm":{:.2},"#,
                r#""inl_5b_16corner_interphase_ppm":{:.2},"inl_8b_16corner_interphase_ppm":{:.2},"#,
                r#""greedy_energy_delta_pct":{:.4},"qp_5b_energy_delta_pct":{:.4},"qp_8b_energy_delta_pct":{:.4},"#,
                r#""dead008_5b_ok":{},"dead008_8b_ok":{},"atg_gate_pass":{}}}"#
            ),
            quote(&fp.name),
            fp.macro_count,
            op.tier_counts[0],
            op.tier_counts[1],
            fp.k3_hyperedge_count,
            nm.k3_etg_bit_um,
            mc.k3_etg_bit_um,
            op.k3_etg_bit_um,
            nm.k3_hpwl_bit_um,
            mc.k3_hpwl_bit_um,
            op.k3_hpwl_bit_um,
            fp.k3_etg_reduction_vs_naive_pct,
            fp.k3_etg_reduction_vs_mincut_pct,
            mc.uncut_k3_blindspot_nets,
            mc.uncut_k3_blindspot_bit_um,
            cq.qp_kkt.converged,
            cq.qp_kkt.max_residual,
            cq.naive.worst_active_imbalance_pct,
            cq.greedy_rotation.worst_active_imbalance_pct,
            cq.qp_discrete_5bit.worst_active_imbalance_pct,
            cq.qp_discrete_win_s12_8bit.worst_active_imbalance_pct,
            cq.naive.worst_interphase_detuning_ppm,
            cq.greedy_rotation.worst_interphase_detuning_ppm,
            cq.qp_discrete_5bit.worst_interphase_detuning_ppm,
            cq.qp_discrete_win_s12_8bit.worst_interphase_detuning_ppm,
            cq.qp_discrete_5bit.worst_fixed_l_abs_detuning_ppm,
            cq.qp_discrete_win_s12_8bit.worst_fixed_l_abs_detuning_ppm,
            cq.five_bit_inl_interphase_ppm,
            cq.win_s12_inl_interphase_ppm,
            cq.greedy_rotation.energy_penalty_vs_naive_pct,
            cq.qp_discrete_5bit.energy_penalty_vs_naive_pct,
            cq.qp_discrete_win_s12_8bit.energy_penalty_vs_naive_pct,
            cq.dead008_audit_5bit.coordinate_coupled && cq.dead008_audit_5bit.budgets_satisfied,
            cq.dead008_audit_8bit.coordinate_coupled && cq.dead008_audit_8bit.budgets_satisfied,
            res.atg_summary.all_pass,
        ));
    }

    writeln!(
        md,
        "\n## 2. Projected-Gradient / Active-Set Convex QP Power-Clock Equalization (Fixed-L & DEAD-008 Verified)\n"
    )
    .unwrap();
    writeln!(
        md,
        "| Benchmark | Naive Imbal % | Greedy Imbal % | QP-5b % | QP-8b % | Naive Spread ppm | Greedy Spread ppm | QP-5b Spread / Abs ppm | QP-8b Spread / Abs ppm | 16-Corner INL 5b/8b ppm | Greedy dE % | QP-5b dE % | QP-8b dE % | KKT |"
    )
    .unwrap();
    writeln!(
        md,
        "|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|"
    )
    .unwrap();
    for res in results {
        let cq = &res.clock_qp;
        writeln!(
            md,
            "| {} | {:.2}% | {:.2}% | {:.2}% | {:.2}% | {:.1} | {:.1} | {:.1} / {:.1} | {:.1} / {:.1} | {:.1} / {:.1} | {:+.3}% | {:+.3}% | {:+.3}% | {:.1e} |",
            cell(&cq.name),
            cq.naive.worst_active_imbalance_pct,
            cq.greedy_rotation.worst_active_imbalance_pct,
            cq.qp_discrete_5bit.worst_active_imbalance_pct,
            cq.qp_discrete_win_s12_8bit.worst_active_imbalance_pct,
            cq.naive.worst_interphase_detuning_ppm,
            cq.greedy_rotation.worst_interphase_detuning_ppm,
            cq.qp_discrete_5bit.worst_interphase_detuning_ppm,
            cq.qp_discrete_5bit.worst_fixed_l_abs_detuning_ppm,
            cq.qp_discrete_win_s12_8bit.worst_interphase_detuning_ppm,
            cq.qp_discrete_win_s12_8bit.worst_fixed_l_abs_detuning_ppm,
            cq.five_bit_inl_interphase_ppm,
            cq.win_s12_inl_interphase_ppm,
            cq.greedy_rotation.energy_penalty_vs_naive_pct,
            cq.qp_discrete_5bit.energy_penalty_vs_naive_pct,
            cq.qp_discrete_win_s12_8bit.energy_penalty_vs_naive_pct,
            cq.qp_kkt.max_residual,
        )
        .unwrap();
    }

    writeln!(
        md,
        "\n## 3. Analytical / Geometric Escape Bounds Across ALL k>=3 Nets (Equal Sink Loads — Not Routed GDSII)\n"
    )
    .unwrap();
    writeln!(
        md,
        "| Benchmark | k>=3 Count | 3D TSV Geom Save % (min/med/max) | Planar fJ (min/med/max) | WIN-S10 Copy fJ (min/med/max) | 3D TSV fJ (min/med/max) | WDM fJ (min/med/max) |"
    )
    .unwrap();
    writeln!(md, "|---|---:|---:|---:|---:|---:|---:|").unwrap();
    for res in results {
        let s = res.floorplan.escape_summary;
        writeln!(
            md,
            "| {} | {} | {:.1}/{:.1}/{:.1}% | {:.2}/{:.2}/{:.2} | {:.2}/{:.2}/{:.2} | {:.2}/{:.2}/{:.2} | {:.1}/{:.1}/{:.1} |",
            cell(&res.floorplan.name),
            s.count,
            s.tsv_savings_pct_min_med_max.0,
            s.tsv_savings_pct_min_med_max.1,
            s.tsv_savings_pct_min_med_max.2,
            s.planar_fj_min_med_max.0,
            s.planar_fj_min_med_max.1,
            s.planar_fj_min_med_max.2,
            s.copy_s10_fj_min_med_max.0,
            s.copy_s10_fj_min_med_max.1,
            s.copy_s10_fj_min_med_max.2,
            s.tsv_fj_min_med_max.0,
            s.tsv_fj_min_med_max.1,
            s.tsv_fj_min_med_max.2,
            s.wdm_fj_min_med_max.0,
            s.wdm_fj_min_med_max.1,
            s.wdm_fj_min_med_max.2,
        )
        .unwrap();
    }

    let json = format!(
        r#"{{"schema":"{SCHEMA}","benchmarks":[{}]}}"#,
        json_entries.join(",")
    );
    Track2Report { json, markdown: md }
}
