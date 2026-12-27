use std::collections::BTreeMap;
use std::fmt::Write;

use super::{
    FloorplanError, FloorplanSolution, FloorplanSpec, MAX_ITERATIONS, Placement, Result, evaluate,
};
use crate::island_floorplan_report::{cell, quote};
use crate::rules::Rules;
use crate::spatial_links::{PROVENANCE, SpatialLinkRules};

const SCHEMA: &str = "recant.layout.spatial_floorplan.v1";

#[doc = "Two views of the same validated floorplan comparisons."]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FloorplanReport {
    #[doc = "RFC 8259 input, placement and cost records."]
    pub json: String,
    #[doc = "Escaped Markdown comparison with physical units."]
    pub markdown: String,
}

fn input(spec: &FloorplanSpec) -> String {
    let islands = spec
        .islands
        .iter()
        .map(|i| {
            let tier = i
                .fixed_tier
                .map_or_else(|| "null".into(), |t| t.to_string());
            format!(
                r#"{{"id":{},"width_um":{},"height_um":{},"power_mw":{},"fixed_tier":{tier}}}"#,
                quote(&i.id),
                i.width_um,
                i.height_um,
                i.power_mw
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    let nets = spec
        .nets
        .iter()
        .map(|n| {
            format!(
                r#"{{"id":{},"src":{},"dst":{},"link":"{}","weight":{},"bus_width":{}}}"#,
                quote(&n.id),
                quote(&n.src),
                quote(&n.dst),
                n.link.as_str(),
                n.weight,
                n.bus_width
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    let w = spec.weights;
    format!(
        concat!(
            r#"{{"die_width_um":{},"die_height_um":{},"tiers":{},"tiles_per_axis":{},"track_capacity":{},"#,
            r#""weights":{{"wirelength":{},"congestion":{},"thermal":{},"delay":{}}},"#,
            r#""seed":{},"iterations":{},"islands":[{}],"nets":[{}]}}"#
        ),
        spec.die_width_um,
        spec.die_height_um,
        spec.tiers,
        spec.tiles_per_axis,
        spec.track_capacity,
        w.wirelength,
        w.congestion,
        w.thermal,
        w.delay,
        spec.seed,
        spec.iterations,
        islands,
        nets
    )
}

fn placement(p: &Placement, name: &str, kind: &str, md: &mut String) -> String {
    let m = p.metrics;
    writeln!(
        md,
        "| {} | {kind} | {} | {} | {} | {} | {} | {} | {} | {} |",
        cell(name),
        m.wirelength_um,
        m.weighted_wirelength_um,
        m.peak_tracks,
        m.overflow_tracks,
        m.thermal_coupling,
        m.capacitance_ff,
        m.elmore_ps,
        p.total_cost
    )
    .unwrap();
    let origins = p
        .origins
        .iter()
        .map(|(id, point)| {
            format!(
                r#"{{"id":{},"tier":{},"x_um":{},"y_um":{}}}"#,
                quote(id),
                point.tier,
                point.x_um,
                point.y_um
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    format!(
        concat!(
            r#"{{"wirelength_um":{},"weighted_wirelength_um":{},"peak_tracks":{},"overflow_tracks":{},"#,
            r#""thermal_coupling":{},"capacitance_ff":{},"elmore_ps":{},"total_cost":{},"origins":[{}]}}"#
        ),
        m.wirelength_um,
        m.weighted_wirelength_um,
        m.peak_tracks,
        m.overflow_tracks,
        m.thermal_coupling,
        m.capacitance_ff,
        m.elmore_ps,
        p.total_cost,
        origins
    )
}

#[doc = "Recheck legal geometry and recompute every score before serializing either view."]
pub fn render_report(suite: &BTreeMap<String, FloorplanSolution>) -> Result<FloorplanReport> {
    if suite.is_empty() {
        return Err(FloorplanError::Invalid("empty suite"));
    }
    let rules = SpatialLinkRules::default();
    let pitch = Rules::asap7().dbu.um();
    let resistance = rules.wire_sheet_r_ohm_per_sq / rules.wire_width_um;
    let capacitance = rules.wire_cap_ff_per_um;
    let thickness = rules.tier_thickness_um;
    let mut markdown = format!(
        "# Edition 2028 spatial floorplans\n\n{PROVENANCE} · ASAP7 grid {pitch} µm · SpatialLinkRules defaults · {resistance} Ω/µm · {capacitance} fF/µm · {thickness} µm per tier hop.\n\n"
    );
    markdown.push_str("Lengths include vertical spans. Lane weights are 1 for wire, 1.5 for hybrid bond, 0.5 for SerDes and 0.25 for WDM. Channels follow X then Y. Coupling uses 3D centre distance plus one tier thickness. Capacitance includes all lanes and loads. Delay sums one Elmore estimate per net.\n\n");
    markdown.push_str("| Topology | Placement | Length (µm) | Weighted (µm) | Peak tracks | Overflow tracks | Coupling (mW²/µm) | C (fF) | Delay (ps) | Cost |\n|---|---|---:|---:|---:|---:|---:|---:|---:|---:|\n");
    let mut entries = Vec::new();
    for (name, solution) in suite {
        let spec = &solution.spec;
        for p in [&solution.baseline, &solution.optimized] {
            if evaluate(spec, &p.origins)? != *p {
                return Err(FloorplanError::Inconsistent);
            }
        }
        if solution.optimized.total_cost > solution.baseline.total_cost
            || !(1..=MAX_ITERATIONS).contains(&solution.iterations)
            || (spec.islands.len() > 6 && solution.iterations != spec.iterations)
        {
            return Err(FloorplanError::Inconsistent);
        }
        let baseline = placement(&solution.baseline, name, "baseline", &mut markdown);
        let optimized = placement(&solution.optimized, name, "optimized", &mut markdown);
        entries.push(format!(
            r#"{{"name":{},"spec":{},"iterations":{},"baseline":{baseline},"optimized":{optimized}}}"#,
            quote(name), input(spec), solution.iterations
        ));
    }
    let json = format!(
        concat!(
            r#"{{"schema":"{}","edition":"2028","provenance":"{}","model":"SpatialLinkRules::default","#,
            r#""grid_um":{},"wire_r_ohm_per_um":{},"wire_cap_ff_per_um":{},"tier_thickness_um":{},"topologies":[{}]}}"#
        ),
        SCHEMA,
        PROVENANCE,
        pitch,
        resistance,
        capacitance,
        thickness,
        entries.join(",")
    );
    Ok(FloorplanReport { json, markdown })
}
