use super::benchmarks::canonical;
use super::trajectory::margin;
use super::{TransientConfig, TransientResult, TransientVerdict, solve};
use crate::spatial_cosim::links::Signal;
use crate::spatial_cosim::report::{Report, number};
use crate::spatial_cosim::solver::RunawayCause;
use crate::spatial_cosim::{self, LinkKind, SpatialSimTopology};
use std::fmt::Write;

const LABEL: &str = "[I] UNCALIBRATED";

fn optional(x: Option<f64>) -> String {
    x.map_or_else(|| "null".into(), number)
}

fn display(x: Option<f64>) -> String {
    x.map_or_else(|| "—".into(), |v| format!("{v:.6}"))
}

pub(crate) fn verdict(run: &TransientResult) -> &'static str {
    match run.verdict {
        TransientVerdict::Pass => "pass",
        TransientVerdict::ThermalCapViolation => "thermal_cap_violation",
        TransientVerdict::ClockQViolation => "clock_q_violation",
        TransientVerdict::LinkMarginViolation => "link_margin_violation",
        TransientVerdict::ThermalRunaway { .. } => match run.runaway_cause {
            Some(RunawayCause::Cutoff) => "thermal_runaway_cutoff",
            Some(RunawayCause::Divergence) => "thermal_runaway_divergence",
            _ => "thermal_runaway_iteration_limit",
        },
    }
}

/// Independent constant-load repeat on the same grid for every stable case.
fn steady_error(
    topology: &SpatialSimTopology,
    cfg: &TransientConfig,
) -> Result<Option<f64>, &'static str> {
    let Some(point) = spatial_cosim::solve(topology)?.point else {
        return Ok(None);
    };
    let unit = TransientConfig::new(topology, cfg.dt_s, cfg.steps);
    let run = solve(topology, &unit)?;
    if run.completed_steps != unit.steps {
        return Err("constant-load comparison did not finish");
    }
    Ok(Some(
        run.islands
            .iter()
            .zip(&point.islands)
            .map(|(a, p)| (a.t_final_c - p.junction_c).abs())
            .fold(0.0, f64::max),
    ))
}

fn islands(out: &mut Report, run: &TransientResult, cfg: &TransientConfig) {
    let (json, md) = (&mut out.json, &mut out.markdown);
    json.push_str(r#","islands":["#);
    writeln!(md, "\n### {LABEL} junction temperatures\n").unwrap();
    md.push_str("| Island | C (J/K) | Min °C | Peak °C | Final °C | Ripple K |\n|---:|---:|---:|---:|---:|---:|\n");
    for (i, a) in run.islands.iter().enumerate() {
        if i > 0 {
            json.push(',');
        }
        let c = cfg.c_th_j_per_k[i];
        write!(json, r#"{{"id":{},"c_th_j_per_k":{},"t_min_c":{},"t_max_c":{},"t_final_c":{},"delta_t_c":{}}}"#,
            a.id, number(c), number(a.t_min_c), number(a.t_max_c), number(a.t_final_c), optional(a.delta_t_c)).unwrap();
        writeln!(
            md,
            "| {} | {c} | {:.6} | {:.6} | {:.6} | {} |",
            a.id,
            a.t_min_c,
            a.t_max_c,
            a.t_final_c,
            display(a.delta_t_c)
        )
        .unwrap();
    }
    json.push(']');
}

fn links(out: &mut Report, topology: &SpatialSimTopology, run: &TransientResult) {
    let (json, md) = (&mut out.json, &mut out.markdown);
    json.push_str(r#","links":["#);
    writeln!(md, "\n### {LABEL} signal and ring excursions\n").unwrap();
    md.push_str("| Link | Medium | Worst margin | Min SNR dB | Max skew ° | Peak heater W | Heater swing W | Peak shift nm |\n|---:|---|---:|---:|---:|---:|---:|---:|\n");
    for (i, l) in run.links.iter().enumerate() {
        if i > 0 {
            json.push(',');
        }
        let medium = topology.links[i].kind;
        let kind = medium.key();
        let unit = match medium {
            LinkKind::SyncWire | LinkKind::HybridBond => "deg",
            LinkKind::SerDes | LinkKind::OpticalWdm => "dB",
        };
        let (snr, skew) = match l.worst {
            Some(Signal::Synchronous { skew_deg, .. }) => (None, Some(skew_deg)),
            Some(Signal::Serial { snr_db, .. }) => (Some(snr_db), None),
            _ => (None, None),
        };
        let worst = l.worst.map(margin);
        write!(json, r#"{{"id":{},"kind":"{kind}","worst_margin":{},"unit":"{unit}","min_snr_db":{},"max_skew_deg":{},"peak_heater_w":{},"heater_excursion_w":{},"peak_shift_nm":{}}}"#,
            l.id, optional(worst), optional(snr), optional(skew), number(l.peak_heater_w),
            number(l.heater_excursion_w), number(l.peak_shift_nm)).unwrap();
        writeln!(
            md,
            "| {} | {kind} | {} | {} | {} | {:.6} | {:.6} | {:.6} |",
            l.id,
            worst.map_or_else(|| "—".into(), |m| format!("{m:.6} {unit}")),
            display(snr),
            display(skew),
            l.peak_heater_w,
            l.heater_excursion_w,
            l.peak_shift_nm
        )
        .unwrap();
    }
    json.push(']');
}

/// Emit deterministic RFC 8259 JSON and Markdown from the same simulations.
pub fn canonical_report() -> Result<Report, &'static str> {
    let mut out = Report {
        json: format!(r#"{{"provenance":"{LABEL}","benchmarks":["#),
        markdown: format!(
            "# {LABEL} transient spatial simulation\n\nBackward Euler samples the load at the end of each step. Onset is the first cutoff sample or failed solve on that grid. Ripple spans the last complete period. The steady error compares a separate constant unit-load run with the steady solution. A dash means no applicable value.\n"
        ),
    };
    for (i, (name, topology, cfg)) in canonical().into_iter().enumerate() {
        let run = solve(&topology, &cfg)?;
        let steady = steady_error(&topology, &cfg)?;
        let status = verdict(&run);
        let e = run.energy;
        let onset = run.t_runaway_ms();
        if i > 0 {
            out.json.push(',');
        }
        write!(out.json, r#"{{"name":{},"verdict":"{status}","dt_s":{},"steps":{},"completed_steps":{},"t_runaway_c":{},"t_runaway_ms":{},"constant_steady_error_k":{}"#,
            crate::report::json_text(name), number(cfg.dt_s), cfg.steps, run.completed_steps, number(cfg.t_runaway_c), optional(onset), optional(steady)).unwrap();
        write!(out.json, r#","energy_in_j":{},"energy_dissipated_sink_j":{},"energy_stored_delta_j":{},"error_j":{},"max_step_error_j":{}"#,
            number(e.energy_in_j), number(e.energy_dissipated_sink_j), number(e.energy_stored_delta_j),
            number(e.error_j()), number(run.max_step_error_j)).unwrap();
        writeln!(out.markdown, "\n## {LABEL} {name}\n\n**{status}** after {} of {} steps of {} s. Cutoff {:.2} °C. Onset {} ms. Maximum steady error {} K.\n",
            run.completed_steps, cfg.steps, cfg.dt_s, cfg.t_runaway_c, display(onset),
            steady.map_or_else(|| "—".into(), |x| format!("{x:.3e}"))).unwrap();
        writeln!(out.markdown, "### {LABEL} discrete energy balance\n").unwrap();
        out.markdown.push_str("| Input J | Sink J | Stored change J | Absolute error J | Max step error J |\n|---:|---:|---:|---:|---:|\n");
        writeln!(
            out.markdown,
            "| {:.9e} | {:.9e} | {:.9e} | {:.3e} | {:.3e} |",
            e.energy_in_j,
            e.energy_dissipated_sink_j,
            e.energy_stored_delta_j,
            e.error_j(),
            run.max_step_error_j
        )
        .unwrap();
        islands(&mut out, &run, &cfg);
        links(&mut out, &topology, &run);
        out.json.push('}');
    }
    out.json.push_str("]}\n");
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spatial_cosim::benchmarks::stacked_3d_hybrid_4island;
    use crate::spatial_transient::DutySchedule;

    #[test]
    fn parked_margins_keep_medium_units_only_in_json() {
        let topology = stacked_3d_hybrid_4island();
        let mut cfg = TransientConfig::new(&topology, 0.001, 1);
        cfg.link_duty.fill(DutySchedule::Constant(0.0));
        let run = solve(&topology, &cfg).unwrap();
        let mut out = Report {
            json: String::new(),
            markdown: String::new(),
        };
        links(&mut out, &topology, &run);
        for (kind, unit) in [
            ("wire", "deg"),
            ("hybrid_bond", "deg"),
            ("serdes", "dB"),
            ("wdm", "dB"),
        ] {
            assert!(out.json.contains(&format!(
                r#""kind":"{kind}","worst_margin":null,"unit":"{unit}""#
            )));
            assert!(out.markdown.contains(&format!("| {kind} | — |")));
        }
    }
}
