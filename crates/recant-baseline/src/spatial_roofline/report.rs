use super::model::{SRAM_MM2_PER_BIT, WORD_BITS};
use super::{Comparison, Config, PROJECTION, Point, Sweep};
use crate::codesign::LAL2_AREA_MM2;
use crate::spatial_crossover::Anchor;
use crate::system_envelope::{json_number as num, json_string as quote, markdown_cell};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

#[doc = "Stable RFC 8259 report schema."]
pub const SCHEMA: &str = "recant.baseline.spatial_roofline.v1";

const BASIS: &str = "[S] Calibrated gated ASAP7 TT input rows at 0.70 V and 298.15 K. [I] UNCALIBRATED projections use one retired instruction per reversible adder equivalent. Each CMOS core runs at its source clock. The spatial design pays for two rails per payload bit. FIFO SRAM holds a burst plus one ns of traffic per island. The sustained clock falls on bandwidth or TDP saturation. EDP is energy per operation divided by operations per second. Ratios divide CMOS by spatial. A dash or null indicates no attainable crossing.";

#[doc = "Validated, immutable suite. Only checked finite results can reach either renderer."]
#[derive(Clone, Debug, PartialEq)]
pub struct Report {
    pub(super) config: Config,
    pub(super) sweeps: BTreeMap<String, Sweep>,
}

fn array<T>(values: &[T], emit: impl Fn(&T) -> String) -> String {
    format!(
        "[{}]",
        values.iter().map(emit).collect::<Vec<_>>().join(",")
    )
}

fn anchor_json(a: &Anchor) -> String {
    let keys = a.keys.map_or_else(
        || "null".into(),
        |k| {
            format!(
                r#"{{"netlist":"{:016x}","power":"{:016x}"}}"#,
                k.netlist, k.power
            )
        },
    );
    format!(
        concat!(
            r#"{{"calibrated":true,"provenance_tag":"[S]","core":{},"kernel":{},"keys":{},"#,
            r#""clock_hz":{},"pj_per_instruction":{},"cpi":{}}}"#
        ),
        quote(a.core.name()),
        quote(a.kernel),
        keys,
        num(a.clock_mhz * 1e6),
        num(a.pj_per_instruction),
        num(a.cpi),
    )
}

fn comparison_json(c: &Comparison) -> String {
    let root = |v: Option<f64>| v.map_or_else(|| "null".into(), num);
    format!(
        concat!(
            r#"{{"energy_ratio":{},"edp_ratio":{},"energy_low_hz":{},"#,
            r#""energy_high_hz":{},"edp_knee_hz":{}}}"#
        ),
        num(c.energy_ratio),
        num(c.edp_ratio),
        root(c.energy_low_hz),
        root(c.energy_high_hz),
        root(c.edp_knee_hz),
    )
}

fn point_json(p: &Point) -> String {
    let c = p.ceilings;
    let (lanes, rate) = p.fabric.lanes();
    format!(
        concat!(
            r#"{{"fabric":{},"calibrated":false,"provenance_tag":"[I]","provenance":{},"#,
            r#""frequency_hz":{},"sustained_hz":{},"oi":{},"lanes":{},"lane_gbps":{},"#,
            r#""bandwidth_gbps":{},"fifo_words":{},"resident_islands":{},"area_mm2":{},"#,
            r#""compute_gops":{},"link_gops":{},"fifo_gops":{},"thermal_gops":{},"#,
            r#""ridge_oi":{},"thermal_hz":{},"thermal_compute_hz":{},"bottleneck":"{:?}","#,
            r#""throughput_gops":{},"leakage_w":{},"power_w":{},"compute_pj":{},"link_pj":{},"#,
            r#""energy_j":{},"edp_js":{},"baseline_a":{},"baseline_b":{},"#,
            r#""edp_oi_elasticity":{},"throughput_tdp_elasticity":{}}}"#
        ),
        quote(p.fabric.key()),
        quote(PROJECTION),
        num(p.frequency_hz),
        num(p.sustained_hz),
        num(p.oi),
        lanes,
        num(rate),
        num(p.bandwidth_gbps),
        p.fifo_words,
        p.resident_islands,
        num(p.area_mm2),
        num(c.compute_gops),
        num(c.link_gops),
        num(c.fifo_gops),
        num(c.thermal_gops),
        num(c.ridge_oi),
        num(c.thermal_hz),
        num(c.thermal_compute_hz),
        p.bottleneck,
        num(p.throughput_gops),
        num(p.leakage_w),
        num(p.power_w),
        num(p.compute_pj),
        num(p.link_pj),
        num(p.energy_j),
        num(p.edp_js),
        comparison_json(&p.cmos[0]),
        comparison_json(&p.cmos[1]),
        num(p.sensitivity.edp_oi),
        num(p.sensitivity.throughput_tdp),
    )
}

fn sweep_json(s: &Sweep) -> String {
    let w = &s.workload;
    format!(
        concat!(
            r#"{{"workload":{},"provenance":{},"reversible_ops":{},"transferred_words":{},"#,
            r#""islands":{},"ipc":{},"burst_words":{},"baseline_a":{},"baseline_b":{},"#,
            r#""points":{},"pareto_2d":{},"pareto_3d":{}}}"#
        ),
        quote(&w.name),
        quote(PROJECTION),
        num(w.reversible_ops),
        num(w.transferred_words),
        w.islands,
        num(w.ipc),
        w.burst_words,
        anchor_json(&s.anchors[0]),
        anchor_json(&s.anchors[1]),
        array(&s.points, point_json),
        array(&s.pareto_2d, usize::to_string),
        array(&s.pareto_3d, usize::to_string),
    )
}

fn cell(label: &str) -> String {
    markdown_cell(label)
        .replace('[', "&#91;")
        .replace(']', "&#93;")
        .replace('*', "&#42;")
        .replace('~', "&#126;")
}

impl Report {
    #[doc = "Read-only sweeps in workload name order. Frontier indices are zero-based."]
    pub fn sweeps(&self) -> &BTreeMap<String, Sweep> {
        &self.sweeps
    }

    #[doc = "Round-trip precision, stable field order, and one final newline."]
    pub fn to_json(&self) -> String {
        let cfg = self.config;
        let rows = self
            .sweeps
            .values()
            .map(sweep_json)
            .collect::<Vec<_>>()
            .join(",");
        format!(
            concat!(
                r#"{{"schema":{},"edition":"2028","provenance":{},"basis":{},"#,
                r#""tdp_watts":{},"area_budget_mm2":{},"distance_mm":{},"tank_q":{},"#,
                r#""word_bits":{},"island_area_mm2":{},"sram_mm2_per_bit":{},"workloads":[{}]}}"#,
                "\n"
            ),
            quote(SCHEMA),
            quote(PROJECTION),
            quote(BASIS),
            num(cfg.tdp_watts),
            num(cfg.area_budget_mm2),
            num(cfg.distance_mm),
            num(cfg.tank_q),
            WORD_BITS,
            num(LAL2_AREA_MM2),
            num(SRAM_MM2_PER_BIT),
            rows,
        )
    }

    #[doc = "GFM tables for the calibrated inputs, ceiling transitions and both frontiers."]
    pub fn to_markdown(&self) -> String {
        let cfg = self.config;
        let mut out = format!(
            "# Edition 2028 spatial roofline\n\n`{SCHEMA}`\n\n{BASIS}\n\nTDP {} W, area {} mm², route {} mm, Q {}. Each island occupies {} mm² plus {} mm² per FIFO bit. Words contain {WORD_BITS} bits.\n",
            cfg.tdp_watts,
            cfg.area_budget_mm2,
            cfg.distance_mm,
            cfg.tank_q,
            LAL2_AREA_MM2,
            SRAM_MM2_PER_BIT,
        );
        out.push_str("\n## CMOS inputs [S] calibrated\n\n| Workload | Baseline | Core | Kernel | Hz | pJ/instruction | CPI |\n|---|---|---|---|---:|---:|---:|\n");
        for (name, s) in &self.sweeps {
            for (label, a) in ["A", "B SIMD"].into_iter().zip(s.anchors) {
                writeln!(
                    out,
                    "| {} | {label} | {} | {} | {} | {:.9} | {:.9} |",
                    cell(name),
                    a.core.name(),
                    a.kernel,
                    a.clock_mhz * 1e6,
                    a.pj_per_instruction,
                    a.cpi
                )
                .unwrap();
            }
        }
        for (name, s) in &self.sweeps {
            let w = &s.workload;
            writeln!(out, "\n## {} {PROJECTION}\n\n{} ops, {} words, OI {:.8} ops/word, {} requested islands, {} IPC, {} words per burst.\n",
                cell(name), w.reversible_ops, w.transferred_words, s.points[0].oi, w.islands, w.ipc, w.burst_words).unwrap();
            roofline_table(&mut out, s);
            comparison_table(&mut out, s);
        }
        out
    }
}

fn roofline_table(out: &mut String, s: &Sweep) {
    out.push_str("All ceilings and throughput are in Gops/s. C, L, F and T denote compute, link, FIFO area and thermal limits. Frontier columns mark one representative per objective tuple.\n\n");
    out.push_str("| Fabric | Hz | Gb/s | C | L | F | T | Ridge OI | Thermal/compute Hz | Limit | Gops/s | W | mm² | pJ/op | EDP J·s | 2D | 3D |\n|---|---:|---:|---:|---:|---:|---:|---:|---:|---|---:|---:|---:|---:|---:|---|---|\n");
    let two: BTreeSet<_> = s.pareto_2d.iter().copied().collect();
    let three: BTreeSet<_> = s.pareto_3d.iter().copied().collect();
    for (i, p) in s.points.iter().enumerate() {
        let c = p.ceilings;
        let mark = |set: &BTreeSet<usize>| if set.contains(&i) { "yes" } else { "" };
        writeln!(out, "| {} | {} | {} | {:.6} | {:.6} | {:.6} | {:.6} | {:.8} | {:.6e} | {:?} | {:.6} | {:.6e} | {:.8} | {:.6} | {:.6e} | {} | {} |",
            p.fabric.key(), p.frequency_hz, p.bandwidth_gbps, c.compute_gops, c.link_gops,
            c.fifo_gops, c.thermal_gops, c.ridge_oi, c.thermal_compute_hz, p.bottleneck,
            p.throughput_gops, p.power_w, p.area_mm2, p.energy_j * 1e12, p.edp_js, mark(&two), mark(&three)).unwrap();
    }
}

fn comparison_table(out: &mut String, s: &Sweep) {
    writeln!(out, "\n### Attainable knees in Hz {PROJECTION}\n").unwrap();
    out.push_str("| Fabric | Resident islands | FIFO words | Thermal Hz | Baseline | Energy low | Energy high | EDP knee |\n|---|---:|---:|---:|---|---:|---:|---:|\n");
    let mut seen = BTreeSet::new();
    let root = |x: Option<f64>| x.map_or_else(|| "—".into(), |v| format!("{v:.8e}"));
    for p in &s.points {
        if seen.insert(p.fabric) {
            for (label, c) in ["A", "B"].into_iter().zip(p.cmos) {
                writeln!(
                    out,
                    "| {} | {} | {} | {:.8e} | {label} | {} | {} | {} |",
                    p.fabric.key(),
                    p.resident_islands,
                    p.fifo_words,
                    p.ceilings.thermal_hz,
                    root(c.energy_low_hz),
                    root(c.energy_high_hz),
                    root(c.edp_knee_hz)
                )
                .unwrap();
            }
        }
    }
    writeln!(out, "\n### Ratios and log elasticities {PROJECTION}\n").unwrap();
    out.push_str("| Fabric | Hz | Energy A | Energy B | EDP A | EDP B | EDP vs OI | Throughput vs TDP |\n|---|---:|---:|---:|---:|---:|---:|---:|\n");
    for p in &s.points {
        let [a, b] = p.cmos;
        writeln!(
            out,
            "| {} | {} | {:.6} | {:.6} | {:.6} | {:.6} | {:.6} | {:.6} |",
            p.fabric.key(),
            p.frequency_hz,
            a.energy_ratio,
            b.energy_ratio,
            a.edp_ratio,
            b.edp_ratio,
            p.sensitivity.edp_oi,
            p.sensitivity.throughput_tdp
        )
        .unwrap();
    }
}
