#![doc = "Multi-seed (>= 16 seeds) honest benchmark runner for v2 spatial_floorplan 2D FM + HPWL + static ETG/ATG gate."]

use std::fmt::Write;
use std::fs;
use std::path::PathBuf;

use recant_layout::etg_floorplan::{
    HypergraphSpec, adder4_macro_graph, bcast_mux4_macro_graph, butterfly4_macro_graph,
    from_spatial_floorplan_spec, hybrid_3d_8_hypergraph, systolic_4x4_r4lal, systolic_8x8_r4lal,
};
use recant_layout::spatial_floorplan::{
    FmHpwlConfig, canonical_suite, optimize_floorplan_verified, optimize_hypergraph,
};

fn quote(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

fn cell(s: &str) -> &str {
    s
}

const NUM_SEEDS: u64 = 16;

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
        "Comparison of (a) natural row-major baseline, (b) pure recursive 2D FM seed alone, and (c) 2D FM + deterministic `i128` HPWL local refinement, all verified through `etg_floorplan::analyze_placement`.\n"
    )?;
    writeln!(
        md,
        "## Hypergraph & Edition 2028 HPWL / ETG (`k >= 3`) Multi-Seed Table (`mean [min, max]`)\n"
    )?;
    writeln!(
        md,
        "| Benchmark | Macros | k>=3 | Base HPWL | FM HPWL (mean [min, max]) | FM+HPWL (mean [min, max]) | HPWL Delta | Base k>=3 ETG | FM k>=3 ETG (mean [min, max]) | FM+HPWL k>=3 ETG (mean [min, max]) | k>=3 ETG Delta | Base -> Opt Peak/Cap | Mean FM Moves | ATG |"
    )?;
    writeln!(
        md,
        "|---|---:|---:|---:|---|---|---:|---:|---|---|---:|---|---:|---|"
    )?;

    let mut json_rows = Vec::new();
    for spec in &specs {
        let mut fm_hpwl = Vec::new();
        let mut opt_hpwl = Vec::new();
        let mut fm_k3_etg = Vec::new();
        let mut opt_k3_etg = Vec::new();
        let mut fm_tot_etg = Vec::new();
        let mut opt_tot_etg = Vec::new();
        let mut fm_moves = Vec::new();
        let mut opt_peak = Vec::new();
        let mut base_hpwl = 0.0;
        let mut base_k3_etg = 0.0;
        let mut base_tot_etg = 0.0;
        let mut base_peak = 0u32;
        let mut k3_cnt = 0usize;
        let mut atg_pass_count = 0usize;

        for s in 1..=NUM_SEEDS {
            let cfg = FmHpwlConfig {
                seed: s,
                ..FmHpwlConfig::default()
            };
            let res = optimize_hypergraph(spec, &cfg)?;
            if s == 1 {
                base_hpwl = res.baseline.evaluation.metrics.total_hpwl_bit_um;
                base_k3_etg = res.baseline.evaluation.metrics.k3_etg_bit_um;
                base_tot_etg = res.baseline.evaluation.metrics.total_etg_bit_um;
                base_peak = res.baseline.evaluation.metrics.peak_tracks;
                k3_cnt = res.baseline.k3_hyperedge_count;
            }
            fm_hpwl.push(res.fm_seed.evaluation.metrics.total_hpwl_bit_um);
            opt_hpwl.push(res.optimized.evaluation.metrics.total_hpwl_bit_um);
            fm_k3_etg.push(res.fm_seed.evaluation.metrics.k3_etg_bit_um);
            opt_k3_etg.push(res.optimized.evaluation.metrics.k3_etg_bit_um);
            fm_tot_etg.push(res.fm_seed.evaluation.metrics.total_etg_bit_um);
            opt_tot_etg.push(res.optimized.evaluation.metrics.total_etg_bit_um);
            fm_moves.push(res.fm_moves_applied as f64);
            opt_peak.push(f64::from(res.optimized.evaluation.metrics.peak_tracks));
            if res.optimized.atg_summary.all_pass {
                atg_pass_count += 1;
            }
        }

        let st_fm_h = Stats::of(&fm_hpwl);
        let st_opt_h = Stats::of(&opt_hpwl);
        let st_fm_k3 = Stats::of(&fm_k3_etg);
        let st_opt_k3 = Stats::of(&opt_k3_etg);
        let st_fm_tot = Stats::of(&fm_tot_etg);
        let st_opt_tot = Stats::of(&opt_tot_etg);
        let st_moves = Stats::of(&fm_moves);
        let st_peak = Stats::of(&opt_peak);
        let h_delta = pct_delta(st_opt_h.mean, base_hpwl);
        let k3_delta = pct_delta(st_opt_k3.mean, base_k3_etg);
        let atg_label = format!("{atg_pass_count}/{NUM_SEEDS}");
        let peak_label = format!(
            "{base_peak} -> {:.0} / {}",
            st_peak.mean, spec.track_capacity
        );

        writeln!(
            md,
            "| {} | {} | {} | {:.1} | {} | {} | {:+.2}% | {:.1} | {} | {} | {:+.2}% | {} | {:.0} | {} |",
            cell(&spec.name),
            spec.macros.len(),
            k3_cnt,
            base_hpwl,
            st_fm_h.md(),
            st_opt_h.md(),
            h_delta,
            base_k3_etg,
            st_fm_k3.md(),
            st_opt_k3.md(),
            k3_delta,
            peak_label,
            st_moves.mean,
            atg_label,
        )?;

        json_rows.push(format!(
            concat!(
                r#"{{"name":{},"macros":{},"hyperedges":{},"k3_nets":{},"tiers":{},"seeds":{},"#,
                r#""baseline_hpwl_bit_um":{:.3},"fm_hpwl_bit_um":{},"fm_hpwl_refined_bit_um":{},"#,
                r#""hpwl_delta_pct":{:.4},"baseline_k3_etg_bit_um":{:.3},"fm_k3_etg_bit_um":{},"#,
                r#""fm_hpwl_k3_etg_bit_um":{},"k3_etg_delta_pct":{:.4},"baseline_total_etg_bit_um":{:.3},"#,
                r#""fm_total_etg_bit_um":{},"fm_hpwl_total_etg_bit_um":{},"#,
                r#""baseline_peak_tracks":{},"fm_hpwl_peak_tracks":{},"track_capacity":{},"#,
                r#""fm_moves_applied":{},"atg_pass_seeds":{}}}"#
            ),
            quote(&spec.name),
            spec.macros.len(),
            spec.hyperedges.len(),
            k3_cnt,
            spec.tiers,
            NUM_SEEDS,
            base_hpwl,
            st_fm_h.json(),
            st_opt_h.json(),
            h_delta,
            base_k3_etg,
            st_fm_k3.json(),
            st_opt_k3.json(),
            k3_delta,
            base_tot_etg,
            st_fm_tot.json(),
            st_opt_tot.json(),
            base_peak,
            st_peak.json(),
            spec.track_capacity,
            st_moves.json(),
            atg_pass_count,
        ));
    }

    writeln!(
        md,
        "\n## Edition 2028 Native `optimize_floorplan` Multi-Seed Summary ({NUM_SEEDS} Seeds)\n"
    )?;
    writeln!(
        md,
        "| Topology | Base Cost | V2 Cost (mean [min, max]) | Base Wire (um) | V2 Wire (mean [min, max]) | Base ETG (bit-um) | V2 ETG (mean [min, max]) | ATG Pass |"
    )?;
    writeln!(md, "|---|---:|---|---:|---|---:|---|---|")?;

    let mut ed_json = Vec::new();
    for (name, mut spec) in canonical_suite() {
        let mut costs = Vec::new();
        let mut wires = Vec::new();
        let mut etgs = Vec::new();
        let mut base_cost = 0.0;
        let mut base_wire = 0.0;
        let mut base_etg = 0.0;
        let mut atg_pass = 0usize;
        for s in 1..=NUM_SEEDS {
            spec.seed = s;
            let ver = optimize_floorplan_verified(&name, &spec)?;
            if s == 1 {
                base_cost = ver.solution.baseline.total_cost;
                base_wire = ver.solution.baseline.metrics.wirelength_um;
                base_etg = ver.baseline_etg.evaluation.metrics.total_etg_bit_um;
            }
            costs.push(ver.solution.optimized.total_cost);
            wires.push(ver.solution.optimized.metrics.wirelength_um);
            etgs.push(ver.optimized_etg.evaluation.metrics.total_etg_bit_um);
            if ver.optimized_etg.atg_summary.all_pass {
                atg_pass += 1;
            }
        }
        let sc = Stats::of(&costs);
        let sw = Stats::of(&wires);
        let se = Stats::of(&etgs);
        writeln!(
            md,
            "| {} | {:.2} | {} | {:.1} | {} | {:.1} | {} | {}/{} |",
            cell(&name),
            base_cost,
            sc.md(),
            base_wire,
            sw.md(),
            base_etg,
            se.md(),
            atg_pass,
            NUM_SEEDS,
        )?;
        ed_json.push(format!(
            r#"{{"name":{},"base_cost":{:.4},"v2_cost":{},"base_wirelength_um":{:.3},"v2_wirelength_um":{},"base_total_etg_bit_um":{:.3},"v2_total_etg_bit_um":{},"atg_pass_seeds":{}}}"#,
            quote(&name),
            base_cost,
            sc.json(),
            base_wire,
            sw.json(),
            base_etg,
            se.json(),
            atg_pass,
        ));
    }

    let json = format!(
        r#"{{"schema":"recant.layout.spatial_floorplan_v2_bench.v1","seeds":{},"hypergraphs":[{}],"edition_2028":[{}]}}"#,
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
