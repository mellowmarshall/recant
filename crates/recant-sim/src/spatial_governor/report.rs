use super::pareto::{Point, frontier, sweep};
use super::{GovernorPolicy, GovernorResult, open_loop, solve};
use crate::report::{json_text, markdown_text};
use crate::spatial_cosim::SpatialSimTopology;
use crate::spatial_cosim::report::{Report, number};
use crate::spatial_transient::TransientConfig;
use crate::spatial_transient::benchmarks::canonical;
use crate::spatial_transient::report::verdict;
use std::fmt::Write;

const LABEL: &str = "[I] UNCALIBRATED";
const TARGETS: &[f64] = &[30., 35., 40., 45., 50., 55., 60., 65., 70., 80., 90.];

fn optional(x: Option<f64>) -> String {
    x.map_or_else(|| "null".into(), number)
}

fn display(x: Option<f64>) -> String {
    x.map_or_else(|| "—".into(), |v| format!("{v:.6}"))
}

fn summary(out: &mut Report, mode: &str, run: &GovernorResult) {
    let r = &run.transient;
    let status = verdict(r);
    let onset = r.t_runaway_ms();
    let e = r.energy;
    write!(
        out.json,
        r#","{mode}":{{"verdict":"{status}","completed_steps":{},"t_runaway_ms":{}"#,
        r.completed_steps,
        optional(onset)
    )
    .unwrap();
    write!(out.json,
        r#","peak_temp_c":{},"delivered_work_fraction":{},"throttle_duty_fraction":{},"park_duty_fraction":{}"#,
        number(run.peak_temp_c), number(run.delivered_work_fraction),
        number(run.throttle_duty_fraction), number(run.park_duty_fraction)).unwrap();
    write!(
        out.json,
        r#","min_clock_q":{},"min_phase_deg":{},"min_serial_db":{},"min_optical_db":{}"#,
        optional(run.min_clock_q),
        optional(run.min_phase_deg),
        optional(run.min_serial_db),
        optional(run.min_optical_db)
    )
    .unwrap();
    write!(out.json,
        r#","energy_in_j":{},"energy_dissipated_sink_j":{},"energy_stored_delta_j":{},"error_j":{},"max_step_error_j":{},"max_cumulative_error_j":{}}}"#,
        number(e.energy_in_j), number(e.energy_dissipated_sink_j), number(e.energy_stored_delta_j),
        number(e.error_j()), number(r.max_step_error_j), number(run.max_cumulative_error_j)).unwrap();
    writeln!(
        out.markdown,
        "| {mode} | {status} | {} | {} | {:.6} | {:.6} | {:.6} | {:.6} | {} | {} | {} | {} |",
        r.completed_steps,
        display(onset),
        run.peak_temp_c,
        run.delivered_work_fraction,
        run.throttle_duty_fraction,
        run.park_duty_fraction,
        display(run.min_clock_q),
        display(run.min_phase_deg),
        display(run.min_serial_db),
        display(run.min_optical_db)
    )
    .unwrap();
}

fn energy_row(out: &mut Report, mode: &str, run: &GovernorResult) {
    let r = &run.transient;
    let e = r.energy;
    writeln!(
        out.markdown,
        "| {mode} | {:.9e} | {:.9e} | {:.9e} | {:.3e} | {:.3e} | {:.3e} |",
        e.energy_in_j,
        e.energy_dissipated_sink_j,
        e.energy_stored_delta_j,
        e.error_j(),
        r.max_step_error_j,
        run.max_cumulative_error_j
    )
    .unwrap();
}

fn tradeoffs(out: &mut Report, points: &[Point]) {
    out.json.push_str(r#","frontier":["#);
    writeln!(out.markdown, "\n### {LABEL} Pareto frontier\n").unwrap();
    out.markdown
        .push_str("| Target °C | Peak °C | Work fraction |\n|---:|---:|---:|\n");
    for (i, p) in points.iter().enumerate() {
        if i > 0 {
            out.json.push(',');
        }
        write!(
            out.json,
            r#"{{"target_c":{},"peak_temp_c":{},"delivered_work_fraction":{}}}"#,
            number(p.target_c),
            number(p.peak_temp_c),
            number(p.delivered_work_fraction)
        )
        .unwrap();
        writeln!(
            out.markdown,
            "| {:.3} | {:.6} | {:.6} |",
            p.target_c, p.peak_temp_c, p.delivered_work_fraction
        )
        .unwrap();
    }
    out.json.push_str("]}");
}

/// Compare the same schedules and starting conditions in both modes.
/// Cases retain input order. The frontier contains only complete passes.
pub fn comparison_report(
    cases: &[(&str, SpatialSimTopology, TransientConfig)],
    p: &GovernorPolicy,
    targets: &[f64],
) -> Result<Report, &'static str> {
    p.validate()?;
    if cases.is_empty() {
        return Err("empty governor comparison");
    }
    let mut out = Report::default();
    write!(out.json,
        r#"{{"edition":"2028","provenance":"{LABEL}","policy":{{"warn_c":{},"target_c":{},"cutoff_c":{},"wdm_park_c":{},"min_freq_scale":{},"min_credit_scale":{},"gain":{},"ramp_down":{},"ramp_up":{},"hysteresis_k":{}}},"targets_c":[{}],"benchmarks":["#,
        number(p.warn_c), number(p.target_c), number(p.cutoff_c), number(p.wdm_park_c),
        number(p.min_freq_scale), number(p.min_credit_scale), number(p.gain), number(p.ramp_down),
        number(p.ramp_up), number(p.hysteresis_k),
        targets.iter().copied().map(number).collect::<Vec<_>>().join(",")).unwrap();
    writeln!(out.markdown, "# {LABEL} Edition 2028 spatial governor\n").unwrap();
    writeln!(out.markdown,
        "Warning {} °C. Target {} °C. Cutoff {} °C. WDM parking {} °C. Frequency and credit floors {} and {}. Gain {}. Down and up ramps {} and {} per step. Hysteresis {} K.\n",
        p.warn_c, p.target_c, p.cutoff_c, p.wdm_park_c, p.min_freq_scale, p.min_credit_scale,
        p.gain, p.ramp_down, p.ramp_up, p.hysteresis_k).unwrap();
    out.markdown.push_str("Each island uses its previous junction temperature. Voltage and reference leakage power scale with frequency. FIFO credits and WDM parking use the hotter endpoint. Parking disables traffic, heaters and the pump.\n\nWork is the served share of scheduled island and channel duty multiplied by the fraction of the run completed. Idle intervals add no work. Throttle and parking fractions count accepted steps. A dash means no sample. The sweep shifts warning and parking thresholds with the target and retains only passing runs.\n");
    for (i, (name, topology, cfg)) in cases.iter().enumerate() {
        let baseline = open_loop(topology, cfg)?;
        let governed = solve(topology, cfg, p)?;
        let points = sweep(topology, cfg, p, targets)?;
        if i > 0 {
            out.json.push(',');
        }
        write!(
            out.json,
            r#"{{"name":{},"dt_s":{},"steps":{},"t_runaway_c":{}"#,
            json_text(name),
            number(cfg.dt_s),
            cfg.steps,
            number(cfg.t_runaway_c)
        )
        .unwrap();
        writeln!(
            out.markdown,
            "\n## {LABEL} {}\n\n{} steps of {} s. Transient cutoff {:.2} °C.\n",
            markdown_text(name),
            cfg.steps,
            cfg.dt_s,
            cfg.t_runaway_c
        )
        .unwrap();
        out.markdown.push_str("| Mode | Verdict | Steps | Onset ms | Peak °C | Work | Throttle | Park | Min Q | Wire or bond ° | SerDes dB | WDM dB |\n|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|\n");
        summary(&mut out, "open_loop", &baseline);
        summary(&mut out, "governed", &governed);
        out.markdown.push_str("\n| Mode | Input J | Sink J | Stored change J | Final error J | Max step error J | Max cumulative error J |\n|---|---:|---:|---:|---:|---:|---:|\n");
        energy_row(&mut out, "open_loop", &baseline);
        energy_row(&mut out, "governed", &governed);
        tradeoffs(&mut out, &frontier(&points));
    }
    out.json.push_str("]}\n");
    Ok(out)
}

/// Emit all four canonical benchmarks in fixed order.
pub fn canonical_report() -> Result<Report, &'static str> {
    comparison_report(&canonical(), &GovernorPolicy::default(), TARGETS)
}
