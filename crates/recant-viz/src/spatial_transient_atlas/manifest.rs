use super::{Atlas, Scenario};
use crate::markup::{exact, push_json_str};
use crate::panel::BADGE;
use recant_energy::spatial_thermal_yield::{YieldReport, space::FACTORS};
use std::fmt::Write;

fn optional(value: Option<f64>) -> String {
    value.map_or_else(|| "null".into(), exact)
}

fn scenario(out: &mut String, run: &Scenario) {
    out.push_str(r#"{"name":"#);
    push_json_str(out, &run.name);
    out.push_str(r#","verdict":"#);
    push_json_str(out, run.verdict());
    let r = &run.result;
    let e = r.energy;
    write!(out, concat!(
        r#","dt_s":{},"steps":{},"completed_steps":{},"t_runaway_c":{},"t_runaway_ms":{},"#,
        r#""peak_c":{},"ripple_k":{},"steady_peak_c":{},"energy_in_j":{},"#,
        r#""energy_dissipated_sink_j":{},"energy_stored_delta_j":{},"error_j":{},"max_step_error_j":{},"islands":["#
    ), run.config.dt_s, run.config.steps, r.completed_steps, run.config.t_runaway_c,
        optional(r.t_runaway_ms()), run.peak(), optional(run.ripple()), optional(run.steady_peak_c),
        e.energy_in_j, e.energy_dissipated_sink_j, e.energy_stored_delta_j, e.error_j(), r.max_step_error_j).unwrap();
    for (i, (a, node)) in r.islands.iter().zip(&run.topology.islands).enumerate() {
        if i != 0 {
            out.push(',');
        }
        out.push_str(r#"{"name":"#);
        push_json_str(out, &node.name);
        write!(
            out,
            r#","id":{},"t_min_c":{},"t_max_c":{},"t_final_c":{},"delta_t_c":{}}}"#,
            a.id,
            a.t_min_c,
            a.t_max_c,
            a.t_final_c,
            optional(a.delta_t_c)
        )
        .unwrap();
    }
    out.push_str("]}");
}

fn signoff(out: &mut String, r: &YieldReport) {
    out.push_str(r#"{"name":"#);
    push_json_str(out, &r.name);
    let rates = r.rates;
    write!(
        out,
        concat!(
            r#","samples":{},"yield_pct":{},"runaway_pct":{},"thermal_cap_pct":{},"#,
            r#""link_margin_pct":{},"p95_c":{},"cutoff_c":{},"sobol":["#
        ),
        r.config.samples,
        rates.yield_pct,
        rates.runaway_pct,
        rates.thermal_cap_pct,
        rates.link_margin_pct,
        optional(r.distribution.map(|d| d.p95_c)),
        r.cutoff_c
    )
    .unwrap();
    for (i, factor) in FACTORS.iter().enumerate() {
        if i != 0 {
            out.push(',');
        }
        out.push_str(r#"{"factor":"#);
        push_json_str(out, factor);
        for (key, v) in [
            ("peak", r.peak_indices[i]),
            ("headroom", r.headroom_indices[i]),
            ("pass", r.pass_indices[i]),
        ] {
            write!(out, r#","{key}":{{"s_i":{},"s_ti":{}}}"#, v.s_i, v.s_ti).unwrap();
        }
        out.push('}');
    }
    out.push_str("]}");
}

pub(super) fn summary(atlas: &Atlas, files: &[(&str, String)]) -> String {
    let mut out = format!(
        r#"{{"schema":"recant.viz.spatial_transient_atlas.v1","edition":"2028","provenance":"{BADGE}","calibrated":false,"scenarios":["#
    );
    for (i, run) in atlas.scenarios.iter().enumerate() {
        if i != 0 {
            out.push(',');
        }
        scenario(&mut out, run);
    }
    out.push_str(r#"],"signoff":["#);
    for (i, r) in atlas.signoff.iter().enumerate() {
        if i != 0 {
            out.push(',');
        }
        signoff(&mut out, r);
    }
    out.push_str(r#"],"svgs":["#);
    for (i, (name, _)) in files.iter().enumerate() {
        if i != 0 {
            out.push(',');
        }
        push_json_str(&mut out, name);
    }
    out.push_str("]}");
    out
}
