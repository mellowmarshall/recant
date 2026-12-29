#![doc = "Multi-seed (>= 16 seeds) honest benchmark runner for v2 spatial_floorplan 2D FM + HPWL + static ETG/ATG gate."]

mod v1_sa;

use std::fmt::Write;
use std::fs;
use std::path::PathBuf;

use recant_layout::etg_floorplan::{
    HypergraphSpec, adder4_macro_graph, bcast_mux4_macro_graph, butterfly4_macro_graph,
    from_spatial_floorplan_spec, hybrid_3d_8_hypergraph, systolic_4x4_r4lal, systolic_8x8_r4lal,
};
use recant_layout::spatial_floorplan::{
    FmHpwlConfig, canonical_suite, optimize_floorplan_analyzed, optimize_hypergraph,
};
use v1_sa::run_v1_sa_reference;

const NUM_SEEDS: u64 = 16;

fn quote(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

#[derive(Clone, Copy, Debug)]
struct Stats {
    mean: f64,
    min: f64,
    max: f64,
}

impl Stats {
    fn of(vals: &[f64]) -> Self {
        let sum: f64 = vals.iter().sum();
        let min = vals.iter().copied().fold(f64::INFINITY, f64::min);
        let max = vals.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        Self {
            mean: sum / vals.len() as f64,
            min,
            max,
        }
    }

    fn json(self) -> String {
        format!(
            r#"{{"mean":{:.3},"min":{:.3},"max":{:.3}}}"#,
            self.mean, self.min, self.max
        )
    }

    fn md(self) -> String {
        format!("{:.1} [{:.1}, {:.1}]", self.mean, self.min, self.max)
    }
}

fn pct_delta(new: f64, base: f64) -> f64 {
    if base.abs() <= 1e-12 {
        0.0
    } else {
        (new - base) / base * 100.0
    }
}

fn baseline_kind(name: &str) -> &'static str {
    match name {
        "systolic_4x4_r4lal" | "systolic_8x8_r4lal" => "row-major grid",
        "bcast_mux4_chain" | "adder4_chain" | "butterfly4_chain" => "decl-order pack",
        "mesh_3x3" => "scrambled-suite pack",
        _ => "input-order pack",
    }
}

fn benchmark_specs() -> Result<Vec<HypergraphSpec>, Box<dyn std::error::Error>> {
    let suite = canonical_suite();
    let mut specs = Vec::new();
    for key in [
        "linear_4",
        "diamond_6",
        "mesh_3x3",
        "hotspot_cluster_8",
        "hybrid_3d_8",
    ] {
        specs.push(from_spatial_floorplan_spec(key, &suite[key]));
    }
    specs.push(HypergraphSpec {
        name: "hybrid_3d_8_k3".into(),
        ..hybrid_3d_8_hypergraph()
    });
    specs.push(bcast_mux4_macro_graph()?);
    specs.push(adder4_macro_graph()?);
    specs.push(butterfly4_macro_graph()?);
    specs.push(systolic_4x4_r4lal());
    specs.push(systolic_8x8_r4lal());
    Ok(specs)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(1);
    let out_dir = PathBuf::from(args.next().ok_or("expected an output directory")?);
    if args.next().is_some() {
        return Err("expected one output directory".into());
    }

    let specs = benchmark_specs()?;
    let mut md = String::new();
    writeln!(
        md,
        "# V2 `spatial_floorplan` Multi-Seed Benchmark ({NUM_SEEDS} Deterministic Seeds)\n"
    )?;
    writeln!(
        md,
        "Honest comparison of (a) legal baseline (exact baseline kind noted per design), (b) pure recursive 2D FM seed alone, and (c) fail-safe 2D FM + deterministic `i128` HPWL refinement, all verified through `etg_floorplan::analyze_placement`.\n"
    )?;
    writeln!(
        md,
        "## Hypergraph & Edition 2028 HPWL / ETG (`k >= 3`) Multi-Seed Table (`mean [min, max]`)\n"
    )?;
    writeln!(
        md,
        "| Benchmark | Baseline Kind | Macros | k>=3 | Base HPWL | FM HPWL (mean [min, max]) | FM+HPWL (mean [min, max]) | HPWL Delta | Base k>=3 ETG | FM k>=3 ETG | FM+HPWL k>=3 ETG | k>=3 Delta | Base->Opt Peak (mean/max / Cap) | Base->Opt Max Ovf | Base ATG | Opt ATG |"
    )?;
    writeln!(
        md,
        "|---|---|---:|---:|---:|---|---|---:|---:|---|---|---:|---|---|---|---:|"
    )?;

    let mut json_rows = Vec::new();
    for spec in &specs {
        let mut fm_hpwl = Vec::new();
        let mut opt_hpwl = Vec::new();
        let mut fm_k3 = Vec::new();
        let mut opt_k3 = Vec::new();
        let mut fm_moves = Vec::new();
        let mut opt_peak = Vec::new();
        let mut opt_ovf = Vec::new();
        let mut base_hpwl = 0.0;
        let mut base_k3 = 0.0;
        let mut base_peak = 0u32;
        let mut base_ovf = 0u64;
        let mut base_atg = false;
        let mut k3_cnt = 0usize;
        let mut atg_pass = 0usize;

        for s in 1..=NUM_SEEDS {
            let res = optimize_hypergraph(
                spec,
                &FmHpwlConfig {
                    seed: s,
                    ..FmHpwlConfig::default()
                },
            )?;
            if s == 1 {
                let bm = res.baseline.evaluation.metrics;
                base_hpwl = bm.total_hpwl_bit_um;
                base_k3 = bm.k3_etg_bit_um;
                base_peak = bm.peak_tracks;
                base_ovf = bm.overflow_tracks;
                base_atg = res.baseline.atg_summary.all_pass;
                k3_cnt = res.baseline.k3_hyperedge_count;
            }
            let om = res.optimized.evaluation.metrics;
            fm_hpwl.push(res.fm_seed.evaluation.metrics.total_hpwl_bit_um);
            opt_hpwl.push(om.total_hpwl_bit_um);
            fm_k3.push(res.fm_seed.evaluation.metrics.k3_etg_bit_um);
            opt_k3.push(om.k3_etg_bit_um);
            fm_moves.push(res.fm_moves_applied as f64);
            opt_peak.push(f64::from(om.peak_tracks));
            opt_ovf.push(om.overflow_tracks as f64);
            if res.optimized.atg_summary.all_pass {
                atg_pass += 1;
            }
        }

        let st_fm_h = Stats::of(&fm_hpwl);
        let st_opt_h = Stats::of(&opt_hpwl);
        let st_fm_k3 = Stats::of(&fm_k3);
        let st_opt_k3 = Stats::of(&opt_k3);
        let st_moves = Stats::of(&fm_moves);
        let st_peak = Stats::of(&opt_peak);
        let st_ovf = Stats::of(&opt_ovf);
        let h_delta = pct_delta(st_opt_h.mean, base_hpwl);
        let k3_delta = pct_delta(st_opt_k3.mean, base_k3);
        let bkind = baseline_kind(&spec.name);
        let peak_col = format!(
            "{base_peak} -> {:.0}/{:.0} / {}",
            st_peak.mean, st_peak.max, spec.track_capacity
        );
        let ovf_col = format!("{base_ovf} -> {:.0}", st_ovf.max);
        let batg = if base_atg { "PASS" } else { "FAIL" };

        writeln!(
            md,
            "| {} | {} | {} | {} | {:.1} | {} | {} | {:+.2}% | {:.1} | {} | {} | {:+.2}% | {} | {} | {} | {}/{} |",
            spec.name,
            bkind,
            spec.macros.len(),
            k3_cnt,
            base_hpwl,
            st_fm_h.md(),
            st_opt_h.md(),
            h_delta,
            base_k3,
            st_fm_k3.md(),
            st_opt_k3.md(),
            k3_delta,
            peak_col,
            ovf_col,
            batg,
            atg_pass,
            NUM_SEEDS,
        )?;

        json_rows.push(format!(
            concat!(
                r#"{{"name":{},"baseline_kind":{},"macros":{},"hyperedges":{},"k3_nets":{},"tiers":{},"seeds":{},"#,
                r#""baseline_hpwl_bit_um":{:.3},"fm_hpwl_bit_um":{},"fm_hpwl_refined_bit_um":{},"#,
                r#""hpwl_delta_pct":{:.4},"baseline_k3_etg_bit_um":{:.3},"fm_k3_etg_bit_um":{},"#,
                r#""fm_hpwl_k3_etg_bit_um":{},"k3_etg_delta_pct":{:.4},"#,
                r#""baseline_peak_tracks":{},"fm_hpwl_peak_tracks":{},"track_capacity":{},"#,
                r#""baseline_overflow_tracks":{},"fm_hpwl_overflow_tracks":{},"#,
                r#""baseline_atg_pass":{},"fm_moves_applied":{},"atg_pass_seeds":{}}}"#
            ),
            quote(&spec.name),
            quote(bkind),
            spec.macros.len(),
            spec.hyperedges.len(),
            k3_cnt,
            spec.tiers,
            NUM_SEEDS,
            base_hpwl,
            st_fm_h.json(),
            st_opt_h.json(),
            h_delta,
            base_k3,
            st_fm_k3.json(),
            st_opt_k3.json(),
            k3_delta,
            base_peak,
            st_peak.json(),
            spec.track_capacity,
            base_ovf,
            st_ovf.json(),
            base_atg,
            st_moves.json(),
            atg_pass,
        ));
    }

    writeln!(
        md,
        "\n## Edition 2028 Native `optimize_floorplan`: V2 vs V1 at Equal Iteration Budget ({NUM_SEEDS} Seeds)\n"
    )?;
    writeln!(
        md,
        "| Topology | Method | Pack Base Cost | V1 Cost (same iters, mean [min, max]) | V2 Cost (same iters, mean [min, max]) | V2 vs V1 | Base->V2 Max Ovf | Base ATG | V2 ATG |"
    )?;
    writeln!(md, "|---|---|---:|---|---|---:|---|---|---|")?;

    let mut ed_json = Vec::new();
    for (name, mut spec) in canonical_suite() {
        let exact_bypass = spec.islands.len() <= 6;
        let method = if exact_bypass {
            "exact (n<=6, bypasses v2)"
        } else {
            "v2 FM+HPWL+SA vs v1 SA (4096 iters)"
        };
        let mut v1_costs = Vec::new();
        let mut v2_costs = Vec::new();
        let mut v2_ovfs = Vec::new();
        let mut base_cost = 0.0;
        let mut base_ovf = 0u64;
        let mut base_atg = false;
        let mut atg_pass = 0usize;
        for s in 1..=NUM_SEEDS {
            spec.seed = s;
            let ver = optimize_floorplan_analyzed(&name, &spec)?;
            if s == 1 {
                base_cost = ver.solution.baseline.total_cost;
                base_ovf = ver.solution.baseline.metrics.overflow_tracks;
                base_atg = ver.baseline_etg.atg_summary.all_pass;
            }
            let v1_cost = if exact_bypass {
                ver.solution.optimized.total_cost
            } else {
                run_v1_sa_reference(&spec).total_cost
            };
            v1_costs.push(v1_cost);
            v2_costs.push(ver.solution.optimized.total_cost);
            v2_ovfs.push(ver.solution.optimized.metrics.overflow_tracks as f64);
            if ver.atg_passed() {
                atg_pass += 1;
            }
        }
        let s1 = Stats::of(&v1_costs);
        let s2 = Stats::of(&v2_costs);
        let so = Stats::of(&v2_ovfs);
        let delta = pct_delta(s2.mean, s1.mean);
        writeln!(
            md,
            "| {} | {} | {:.2} | {} | {} | {:+.2}% | {} -> {:.0} | {} | {}/{} |",
            name,
            method,
            base_cost,
            s1.md(),
            s2.md(),
            delta,
            base_ovf,
            so.max,
            if base_atg { "PASS" } else { "FAIL" },
            atg_pass,
            NUM_SEEDS,
        )?;
        ed_json.push(format!(
            r#"{{"name":{},"method":{},"pack_base_cost":{:.4},"v1_cost":{},"v2_cost":{},"v2_vs_v1_pct":{:.4},"base_overflow_tracks":{},"v2_overflow_tracks":{},"base_atg_pass":{},"v2_atg_pass_seeds":{}}}"#,
            quote(&name),
            quote(method),
            base_cost,
            s1.json(),
            s2.json(),
            delta,
            base_ovf,
            so.json(),
            base_atg,
            atg_pass,
        ));
    }

    let json = format!(
        r#"{{"schema":"recant.layout.spatial_floorplan_v2_bench.v2","seeds":{},"hypergraphs":[{}],"edition_2028":[{}]}}"#,
        NUM_SEEDS,
        json_rows.join(","),
        ed_json.join(","),
    );
    fs::create_dir_all(&out_dir)?;
    fs::write(out_dir.join("report.md"), &md)?;
    fs::write(out_dir.join("report.json"), &json)?;
    print!("{md}");
    Ok(())
}
