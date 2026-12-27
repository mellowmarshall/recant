use std::fmt::Write;

use super::{
    FabricYield, Objective, PROJECTION, STRATEGIES, Witness, YieldReport,
    pvt::{Corner, FACTORS},
    sobol::{self, Sensitivity},
};
use crate::system_envelope::{json_number, json_string, markdown_cell};

const BASIS: &str = "All costs are per batch. Active compute and transfer delays add without overlap. \
    Only Sobol matrix A supplies draws for percentages, means and quantiles. Ties use table order. \
    A uniform winner measures savings against the cheapest of the other three uniform fabrics. \
    A strictly winning mix uses the cheapest of all four on that draw. The heterogeneous oracle \
    selects links separately for energy and EDP at each draw, with no switching cost. \
    Link share uses the energy assignment. Vertex maxima cover all 64 box vertices.";
const LAW: &str = "Sobol indices use independent uniform innovations before correlation. \
    Process and supply each contribute 10% of normalized temperature. Heat contributes 20% \
    to loss and 20% inversely to recovery. Process contributes 20% to parasitics. \
    Fixed parents contribute their midpoint. Effects include downstream changes. \
    Constant outputs have zero indices. Finite-sample estimates are unclipped.";

fn validate(r: &YieldReport) -> Result<(), String> {
    sobol::validate(r.config.samples)?;
    r.config.space.validate()?;
    r.config.prices.validate()?;
    r.workload.validate()?;
    for f in &r.fabrics {
        for o in [f.energy_pj, f.edp_js] {
            o.worst_sample.corner.validate()?;
            o.worst_vertex.corner.validate()?;
            let values = [
                o.mean,
                o.p05,
                o.p50,
                o.p95,
                o.worst_sample.value,
                o.worst_vertex.value,
            ];
            if !values.iter().all(|x| x.is_finite()) {
                return Err("non-finite objective".into());
            }
            if o.p05 > o.p50 || o.p50 > o.p95 {
                return Err("out-of-order objective quantiles".into());
            }
            if [o.win_pct, o.margin_10_pct, o.margin_25_pct]
                .iter()
                .any(|x| !(0.0..=100.0).contains(x))
            {
                return Err("objective percentage outside [0, 100]".into());
            }
        }
        if !f.mean_link_share.is_finite()
            || f.energy_indices
                .iter()
                .chain(&f.link_share_indices)
                .any(|s| !s.s_i.is_finite() || !s.s_ti.is_finite())
        {
            return Err("non-finite link share or index".into());
        }
    }
    Ok(())
}

fn number(x: f64) -> String {
    if x == 0.0 {
        "0.0".into()
    } else {
        json_number(x)
    }
}

fn object<const N: usize>(fields: [(&str, f64); N]) -> String {
    let body = fields
        .map(|(key, x)| format!("\"{key}\":{}", number(x)))
        .join(",");
    format!("{{{body}}}")
}

fn corner(c: Corner) -> String {
    let v = c.values();
    object(std::array::from_fn::<_, 6, _>(|i| (FACTORS[i], v[i])))
}

fn witness(w: Witness) -> String {
    format!(
        "{{\"value\":{},\"corner\":{}}}",
        number(w.value),
        corner(w.corner)
    )
}

fn objective(o: Objective) -> String {
    format!(
        concat!(
            "{{\"win_pct\":{},\"margin_10_pct\":{},\"margin_25_pct\":{},",
            "\"mean\":{},\"p05\":{},\"p50\":{},\"p95\":{},",
            "\"worst_sample\":{},\"worst_vertex\":{}}}"
        ),
        number(o.win_pct),
        number(o.margin_10_pct),
        number(o.margin_25_pct),
        number(o.mean),
        number(o.p05),
        number(o.p50),
        number(o.p95),
        witness(o.worst_sample),
        witness(o.worst_vertex)
    )
}

fn indices(values: [Sensitivity; 6]) -> String {
    let body = FACTORS
        .into_iter()
        .zip(values)
        .map(|(k, s)| format!("\"{k}\":{}", object([("s_i", s.s_i), ("s_ti", s.s_ti)])))
        .collect::<Vec<_>>()
        .join(",");
    format!("{{{body}}}")
}

fn fabric(name: &str, f: &FabricYield) -> String {
    format!(
        concat!(
            "{{\"fabric\":\"{}\",\"energy_pj\":{},\"edp_js\":{},\"mean_link_share\":{},",
            "\"energy_indices\":{},\"link_share_indices\":{}}}"
        ),
        name,
        objective(f.energy_pj),
        objective(f.edp_js),
        number(f.mean_link_share),
        indices(f.energy_indices),
        indices(f.link_share_indices)
    )
}

fn workload(r: &YieldReport) -> String {
    let c = r.config;
    let p = c.prices;
    let prices = object([
        ("wire_pj_per_bit_mm", p.wire_pj_per_bit_mm),
        ("bump_pj_per_bit", p.bump_pj_per_bit),
        ("serdes_pj_per_bit", p.serdes_pj_per_bit),
        ("conversion_pj_per_bit", p.conversion_pj_per_bit),
        ("conversion_ps", p.conversion_ps),
        ("launch_pj_per_bit", p.launch_pj_per_bit),
        ("mesh_pj_per_step", p.mesh_pj_per_step),
        ("wall_plug", p.wall_plug),
    ]);
    let islands = r
        .workload
        .islands
        .iter()
        .map(|i| {
            format!(
                "{{\"stage\":{},\"domain\":\"{}\",\"steps\":{},\"cycles\":{}}}",
                json_string(&i.stage),
                i.domain.key(),
                number(i.steps),
                i.cycles
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    let channels=r.workload.channels.iter().map(|c| format!(
        "{{\"src\":{},\"dst\":{},\"length_mm\":{},\"words\":{},\"word_bits\":{},\"capacity\":{}}}",
        c.src,c.dst,number(c.length_mm),c.words,c.word_bits,c.capacity
    )).collect::<Vec<_>>().join(",");
    let rows = STRATEGIES
        .into_iter()
        .zip(&r.fabrics)
        .map(|(name, f)| fabric(name, f))
        .collect::<Vec<_>>()
        .join(",");
    format!(
        concat!(
            "{{\"name\":{},\"samples\":{},\"space\":{{\"lo\":{},\"hi\":{}}},",
            "\"prices\":{},\"islands\":[{}],\"channels\":[{}],\"fabrics\":[{}]}}"
        ),
        json_string(&r.workload.name),
        c.samples,
        corner(c.space.lo),
        corner(c.space.hi),
        prices,
        islands,
        channels,
        rows
    )
}

/// Strict JSON with fixed field order and positive zero. Reject non-finite
/// values even in caller-edited reports. User labels only occur as values.
pub fn render_json(reports: &[YieldReport]) -> Result<String, String> {
    let mut rows = Vec::new();
    for r in reports {
        validate(r)?;
        rows.push(workload(r));
    }
    Ok(format!(
        concat!(
            "{{\"schema\":\"recant.energy.spatial_yield.v1\",\"calibrated\":false,",
            "\"provenance_tag\":{},\"basis\":{},\"correlation\":{},\"workloads\":[{}]}}"
        ),
        json_string(PROJECTION),
        json_string(BASIS),
        json_string(LAW),
        rows.join(",")
    ))
}

fn short(x: f64) -> String {
    if x == 0.0 {
        number(x)
    } else if (0.001..1e6).contains(&x.abs()) {
        format!("{x:.6}")
    } else {
        format!("{x:.6e}")
    }
}

fn coordinates(p: Corner) -> String {
    p.values().map(number).join(", ")
}

/// Markdown with explicitly tagged estimates and replayable witness coordinates.
pub fn render_markdown(reports: &[YieldReport]) -> Result<String, String> {
    let mut out = format!(
        "# Spatial fabric yield — {PROJECTION}\n\nProvenance legend — {PROJECTION} marks inferred physical laws, placements, costs and yield projections. No hardware measurements.\n\n{BASIS}\n\n{LAW}\n\n"
    );
    writeln!(out, "Coordinate order is {}.\n", FACTORS.join(", ")).unwrap();
    for r in reports {
        validate(r)?;
        let c = r.config;
        writeln!(
            out,
            "## {}\n\n{} base draws. Physical bounds ({}) to ({}).\n",
            markdown_cell(&r.workload.name),
            c.samples,
            coordinates(c.space.lo),
            coordinates(c.space.hi)
        )
        .unwrap();
        let stages = r
            .workload
            .islands
            .iter()
            .map(|i| format!("{} ({})", markdown_cell(&i.stage), i.domain.key()))
            .collect::<Vec<_>>();
        writeln!(out, "{}\n", stages.join(" → ")).unwrap();
        let rows = || {
            STRATEGIES
                .into_iter()
                .zip(&r.fabrics)
                .flat_map(|(k, f)| [(k, "pJ", f.energy_pj), (k, "EDP (J·s)", f.edp_js)])
        };
        writeln!(out,"### Batch cost and yield — {PROJECTION}\n\n| Fabric | Cost | Win % | Draws saving ≥10% (%) | Draws saving ≥25% (%) | Mean | p05 | p50 | p95 |\n|---|---|---:|---:|---:|---:|---:|---:|---:|").unwrap();
        for (k, metric, o) in rows() {
            let cells = [
                o.win_pct,
                o.margin_10_pct,
                o.margin_25_pct,
                o.mean,
                o.p05,
                o.p50,
                o.p95,
            ]
            .map(short);
            writeln!(out, "| {k} | {metric} | {} |", cells.join(" | ")).unwrap();
        }
        writeln!(out,"\n### Sobol S_i / S_Ti — {PROJECTION}\n\n| Fabric | Observable | Mean | {} |\n|---|---|---:|---:|---:|---:|---:|---:|---:|",FACTORS.join(" | ")).unwrap();
        for (k, f) in STRATEGIES.into_iter().zip(&r.fabrics) {
            for (metric, mean, indices) in [
                ("pJ", f.energy_pj.mean, f.energy_indices),
                ("Link share", f.mean_link_share, f.link_share_indices),
            ] {
                let cells = indices.map(|s| format!("{} / {}", short(s.s_i), short(s.s_ti)));
                writeln!(
                    out,
                    "| {k} | {metric} | {} | {} |",
                    short(mean),
                    cells.join(" | ")
                )
                .unwrap();
            }
        }
        writeln!(out,"\n### Worst cases — {PROJECTION}\n\n| Fabric | Cost | Sample max | Sample coordinates | Vertex max | Vertex coordinates |\n|---|---|---:|---|---:|---|").unwrap();
        for (k, metric, o) in rows() {
            let (s, v) = (o.worst_sample, o.worst_vertex);
            writeln!(
                out,
                "| {k} | {metric} | {} | {} | {} | {} |",
                number(s.value),
                coordinates(s.corner),
                number(v.value),
                coordinates(v.corner)
            )
            .unwrap();
        }
        out.push('\n');
    }
    Ok(out)
}
