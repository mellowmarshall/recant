//! LC burst views from the report and callback of
//! [`recant_sim::tank_transient::simulate_with_samples`]. Times include bank lag.

use std::f64::consts::TAU;

use recant_sim::tank_transient::{TankSample, TankTransientReport};

use crate::VizError;
use crate::chart::{self, Mark};
use crate::markup::{Doc, Px};
use crate::panel::{Axis, begin_panel, frame, invalid, limit, short, text};

/// A sampled KCL check, independent of the simulator's RK4 energy ledger.
/// Compare Δ(CV) with trapezoidal ∫I dt between the first and last observed
/// steps, taking the worst absolute residual across complete phase streams.
fn charge_residual(r: &TankTransientReport, phases: &[Vec<&TankSample>]) -> Option<f64> {
    let cfg = r.config;
    let expected = r.steps_per_cycle.checked_mul(cfg.cycles)?;
    let mut worst = 0.0_f64;
    for (phase, samples) in phases.iter().enumerate() {
        if samples.len() != expected || expected < 2 {
            return None;
        }
        let charge = |s: &TankSample| {
            let t = s.time_s - r.phases[phase].lag_s - s.cycle as f64 / cfg.freq_hz;
            let modulation = cfg.load_modulation_frac * (2.0 * TAU * cfg.freq_hz * t).sin();
            cfg.c_base_f * (1.0 - modulation) * s.voltage_v
        };
        let integral: f64 = samples
            .windows(2)
            .map(|w| {
                let dt = w[1].time_s - w[0].time_s;
                (0.5 * w[0].current_a + 0.5 * w[1].current_a) * dt
            })
            .sum();
        let error = (charge(samples.last()?) - charge(samples.first()?) - integral).abs();
        if !error.is_finite() {
            return None;
        }
        worst = worst.max(error);
    }
    Some(worst)
}

fn picoseconds(v: f64) -> String {
    if (v * 1e12).is_finite() {
        format!("{} ps", short(v * 1e12))
    } else {
        format!("{} s", short(v))
    }
}

fn ledger(doc: &mut Doc, report: &TankTransientReport, residual: Option<f64>) {
    let m = report.overall;
    let cfg = report.config;
    let charge = residual.map_or_else(|| "unavailable".into(), |v| format!("{} C", short(v)));
    let bound = cfg.freq_hz.recip() / (2 * cfg.family.phases()) as f64;
    doc.open(
        "g",
        &[
            ("data-peak-voltage-droop-v", &m.peak_voltage_droop_v),
            ("data-loaded-q", &m.loaded_q),
            ("data-effective-eta", &m.effective_eta),
            ("data-jitter-rms-s", &cfg.jitter_rms_s),
            ("data-max-phase-skew-s", &m.max_phase_skew_s),
            ("data-jitter-margin-ok", &m.jitter_margin_ok),
            ("data-energy-balance-rel-err", &m.energy_balance_rel_err),
            (
                "data-charge-residual-c",
                &residual.map_or_else(|| "null".into(), |v| v.to_string()),
            ),
        ],
    );
    text(
        doc,
        28.0,
        72.0,
        "ink",
        &format!(
            "Peak envelope droop   {} V      /      Loaded Q   {}      /      Effective η   {}      /      RMS jitter setting   {}",
            short(m.peak_voltage_droop_v),
            short(m.loaded_q),
            short(m.effective_eta),
            picoseconds(cfg.jitter_rms_s)
        ),
    );
    text(
        doc,
        28.0,
        95.0,
        "",
        &format!(
            "KCL   ·   Max |Δ(CV) − ∫I dt|, trapezoidal estimate   {charge}      /      Relative energy residual   {}",
            short(m.energy_balance_rel_err)
        ),
    );
    text(
        doc,
        28.0,
        118.0,
        "",
        &format!(
            "Worst adjacent skew   {}      /      Half-slot limit   {}      /      Margin {}",
            picoseconds(m.max_phase_skew_s),
            picoseconds(bound),
            if m.jitter_margin_ok {
                "met"
            } else {
                "exceeded"
            }
        ),
    );
    doc.close();
}

struct Signal {
    series: &'static str,
    label: &'static str,
    read: fn(&TankSample) -> f64,
    factor: f64,
    top: f64,
}

fn waveform(doc: &mut Doc, phases: &[Vec<&TankSample>], time: Axis, signal: Signal) {
    let f = frame(signal.top, signal.top + 130.0);
    let values = phases.iter().flatten().map(|s| (signal.read)(s));
    let y = Axis::new(values, f.y0(), f.y1());
    chart::y_axis(doc, &f, &y.ticks(4, signal.factor), signal.label);
    for (k, samples) in phases.iter().enumerate() {
        let mut points = Vec::new();
        let mut prev = None;
        doc.open("g", &[("data-phase", &k)]);
        for (i, s) in samples.iter().enumerate() {
            let jitter = signal.series == "jitter-s";
            if jitter && prev == Some(s.cycle) {
                continue;
            }
            prev = Some(s.cycle);
            let v = (signal.read)(s);
            let (cx, cy) = (time.at(s.time_s), y.at(v));
            points.push((cx, cy));
            doc.leaf(
                "circle",
                &[
                    ("cx", &Px(cx)),
                    ("cy", &Px(cy)),
                    (
                        "r",
                        &if jitter || samples.len() == 1 {
                            "3.5"
                        } else {
                            "0.8"
                        },
                    ),
                    ("fill", &format!("var(--s{k})")),
                    ("data-series", &format!("{}-{k}", signal.series)),
                    ("data-index", &i),
                    ("data-source", &v),
                    ("data-time-s", &s.time_s),
                    ("data-cycle", &s.cycle),
                ],
            );
        }
        if points.len() > 1 && signal.series != "jitter-s" {
            chart::polyline(doc, k, &points);
        }
        doc.close();
    }
}

/// Render up to 65,536 SI samples in callback order with one jitter marker per
/// cycle and phase. A partial burst omits the charge estimate. The report's
/// energy ledger always spans the complete simulation.
pub fn render_tank_transient_svg(
    report: &TankTransientReport,
    samples: &[TankSample],
) -> Result<String, VizError> {
    Ok(render(report, samples)?.0)
}

pub(super) fn render(
    report: &TankTransientReport,
    samples: &[TankSample],
) -> Result<(String, Option<f64>), VizError> {
    limit(samples.len(), 65_536)?;
    let cfg = report.config;
    let n = cfg.family.phases();
    let m = report.overall;
    if report.phases.len() != n
        || !cfg.freq_hz.is_finite()
        || cfg.freq_hz <= 0.0
        || ![
            m.peak_voltage_droop_v,
            m.max_phase_skew_s,
            m.loaded_q,
            m.effective_eta,
            m.energy_balance_rel_err,
            cfg.jitter_rms_s,
            cfg.freq_hz.recip(),
        ]
        .iter()
        .all(|v| v.is_finite())
    {
        return Err(invalid(
            "tank report",
            "invalid phase count or burst metrics",
        ));
    }
    let mut phases: Vec<Vec<&TankSample>> = vec![vec![]; n];
    for s in samples {
        if s.phase >= n
            || s.cycle >= cfg.cycles
            || s.time_s < 0.0
            || ![s.time_s, s.jitter_s, s.voltage_v, s.current_a]
                .iter()
                .all(|v| v.is_finite())
            || phases[s.phase]
                .last()
                .is_some_and(|p| p.time_s > s.time_s || p.cycle > s.cycle)
        {
            return Err(invalid("tank sample", "invalid value or phase ordering"));
        }
        phases[s.phase].push(s);
    }
    let residual = charge_residual(report, &phases);
    let mut doc = begin_panel(
        "tank-transient",
        if samples.is_empty() { 188.0 } else { 704.0 },
        &format!("Resonant LC   /   {n} phases   ·   {} cycles", cfg.cycles),
        "Voltage and current follow the delayed banks. Each jitter marker shows one cycle’s drive and handoff offset.",
    );
    ledger(&mut doc, report, residual);
    if samples.is_empty() {
        text(&mut doc, 28.0, 158.0, "ink", "No transient samples");
        return Ok((doc.finish(), residual));
    }
    let names: Vec<_> = (0..n).map(|k| format!("φ{k}")).collect();
    let legend: Vec<_> = names
        .iter()
        .enumerate()
        .map(|(k, name)| (k, name.as_str(), Mark::Dot))
        .collect();
    chart::legend(&mut doc, 28.0, 148.0, &legend);
    let f = frame(180.0, 640.0);
    let time = Axis::new(samples.iter().map(|s| s.time_s), f.x0(), f.x1());
    let end = samples.iter().map(|s| s.time_s).fold(0.0, f64::max);
    let (factor, label) = if end < 1e-6 {
        (1e9, "Time (ns)")
    } else if (end * 1e6).is_finite() {
        (1e6, "Time (µs)")
    } else {
        (1.0, "Time (s)")
    };
    let ma = samples.iter().all(|s| s.current_a.abs() < 0.1);
    let ps = samples.iter().all(|s| (s.jitter_s * 1e12).is_finite());
    for signal in [
        Signal {
            series: "voltage-v",
            label: "Voltage (V)",
            read: |s| s.voltage_v,
            factor: 1.0,
            top: 180.0,
        },
        Signal {
            series: "current-a",
            label: if ma { "Current (mA)" } else { "Current (A)" },
            read: |s| s.current_a,
            factor: if ma { 1e3 } else { 1.0 },
            top: 345.0,
        },
        Signal {
            series: "jitter-s",
            label: if ps { "Jitter (ps)" } else { "Jitter (s)" },
            read: |s| s.jitter_s,
            factor: if ps { 1e12 } else { 1.0 },
            top: 510.0,
        },
    ] {
        waveform(&mut doc, &phases, time, signal);
    }
    chart::x_axis(&mut doc, &f, &time.ticks(6, factor), label);
    Ok((doc.finish(), residual))
}
