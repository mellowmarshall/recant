use super::data::{margin, phase};
use super::style::begin_panel;
use super::{AtlasError, Scenario};
use crate::chart::{self, Frame, Mark};
use crate::markup::{Doc, Px};
use crate::panel::{Axis, frame, short, text, trim_label};
use recant_sim::spatial_transient::TransientStep;
use std::fmt::Write;

const REFERENCE_C: f64 = 125.0;
const SLOTS: [usize; 5] = [0, 1, 6, 5, 4];

struct Series<'a> {
    label: &'a str,
    slot: usize,
    values: Vec<Option<f64>>,
}

struct Plot {
    frame: Frame,
    time: Axis,
    value: Axis,
}

impl Plot {
    fn draw(
        doc: &mut Doc,
        run: &Scenario,
        f: Frame,
        metric: &str,
        unit: &str,
        series: &[Series<'_>],
        reference: Option<f64>,
    ) -> Result<Self, AtlasError> {
        let end = run
            .steps
            .last()
            .ok_or(AtlasError::EmptySeries("time"))?
            .time_s
            * 1000.0;
        let time = Axis::new(
            [0.0, run.result.t_runaway_ms().unwrap_or(end)],
            f.x0(),
            f.x1(),
        );
        let values = series
            .iter()
            .flat_map(|s| s.values.iter().flatten().copied());
        let value = Axis::new(values.chain(reference), f.y0(), f.y1());
        let plot = Self {
            frame: f,
            time,
            value,
        };
        chart::x_axis(doc, &f, &time.ticks(8, 1.0), "Time (ms)");
        chart::y_axis(doc, &f, &value.ticks(4, 1.0), unit);
        for (i, line) in series.iter().enumerate() {
            let name = trim_label(line.label, 18);
            chart::legend(
                doc,
                f.x0() + 174.0 * i as f64,
                f.y1() - 24.0,
                &[(line.slot, &name, Mark::Dot)],
            );
            plot.trace(doc, run, metric, line)?;
        }
        Ok(plot)
    }

    fn trace(
        &self,
        doc: &mut Doc,
        run: &Scenario,
        metric: &str,
        line: &Series<'_>,
    ) -> Result<(), AtlasError> {
        let mut start = 0;
        while start < line.values.len() {
            if line.values[start].is_none() {
                start += 1;
                continue;
            }
            let mut path = String::new();
            let mut source = String::new();
            let mut times = String::new();
            let mut end = start;
            for &sample in &line.values[start..] {
                let Some(v) = sample else { break };
                let t = run.steps[end].time_s;
                let x = self.time.at(t * 1000.0);
                let y = self.value.at(v);
                if !x.is_finite() || !y.is_finite() {
                    return Err(AtlasError::NonFiniteCoordinate("trajectory"));
                }
                let cmd = if end == start { 'M' } else { 'L' };
                write!(path, "{cmd}{} {}", Px(x), Px(y)).unwrap();
                write!(source, "{v} ").unwrap();
                write!(times, "{t} ").unwrap();
                end += 1;
            }
            if end == start + 1 {
                path.push_str("l0 0");
            }
            doc.leaf(
                "path",
                &[
                    ("class", &format!("l{}", line.slot)),
                    ("stroke-linecap", &"round"),
                    ("data-series", &metric),
                    ("data-label", &line.label),
                    ("data-index", &start),
                    ("data-time-s", &times.trim_end()),
                    ("data-source", &source.trim_end()),
                    ("d", &path),
                ],
            );
            start = end;
        }
        Ok(())
    }

    fn reference(&self, doc: &mut Doc, run: &Scenario) {
        let y = Px(self.value.at(REFERENCE_C));
        let f = self.frame;
        doc.leaf(
            "line",
            &[
                ("class", &"l7 dash"),
                ("x1", &Px(f.x0())),
                ("x2", &Px(f.x1())),
                ("y1", &y),
                ("y2", &y),
                ("data-reference-c", &REFERENCE_C),
            ],
        );
        if let Some(onset) = run.result.t_runaway_ms() {
            let x = Px(self.time.at(onset));
            doc.leaf(
                "line",
                &[
                    ("class", &"l7 dash"),
                    ("x1", &x),
                    ("x2", &x),
                    ("y1", &Px(f.y1())),
                    ("y2", &Px(f.y0())),
                ],
            );
            doc.leaf(
                "circle",
                &[
                    ("class", &"m7"),
                    ("r", &6),
                    ("cx", &x),
                    ("cy", &Px(self.value.at(run.peak()))),
                    ("data-onset-ms", &onset),
                ],
            );
        }
    }
}

fn islands<'a>(run: &'a Scenario, read: fn(&TransientStep, usize) -> f64) -> Vec<Series<'a>> {
    run.topology
        .islands
        .iter()
        .enumerate()
        .map(|(i, node)| Series {
            label: &node.name,
            slot: SLOTS[i],
            values: run.steps.iter().map(|s| Some(read(s, i))).collect(),
        })
        .collect()
}

/// Plot the junction reference, the accepted trajectory, and final-cycle or onset callouts.
pub fn temperature_svg(run: &Scenario) -> Result<String, AtlasError> {
    run.validate()?;
    let lines = islands(run, |s, i| s.islands[i].junction_c);
    let detail = run.peak() < REFERENCE_C;
    let mut doc = begin_panel(
        "junction",
        if detail { 618.0 } else { 418.0 },
        &format!(
            "Junction temperature Tᵢ(t)  /  {}",
            trim_label(&run.name, 50)
        ),
        &format!(
            "Dashed line at 125 °C  ·  Solver cutoff {} °C  ·  {} accepted steps  ·  Peak {} °C",
            short(run.config.t_runaway_c),
            run.steps.len(),
            short(run.peak())
        ),
    );
    let f = frame(100.0, if detail { 214.0 } else { 318.0 });
    let plot = Plot::draw(
        &mut doc,
        run,
        f,
        "junction_c",
        "Junction (°C)",
        &lines,
        Some(REFERENCE_C),
    )?;
    plot.reference(&mut doc, run);
    if let Some(onset) = run.result.t_runaway_ms() {
        text(
            &mut doc,
            100.0,
            390.0,
            "title",
            &format!("Runaway onset at {} ms  ·  {}", short(onset), run.verdict()),
        );
    }
    if detail {
        Plot::draw(
            &mut doc,
            run,
            frame(316.0, 526.0),
            "detail_c",
            "Detail (°C)",
            &lines,
            None,
        )?;
        if let Some(ripple) = run.ripple() {
            doc.open("g", &[("data-ripple-k", &ripple)]);
            text(
                &mut doc,
                100.0,
                596.0,
                "title",
                &format!(
                    "Burst ripple  ·  {} K peak to valley in the last complete cycle",
                    short(ripple)
                ),
            );
            doc.close();
        } else {
            text(
                &mut doc,
                100.0,
                596.0,
                "title",
                "Step load  ·  No periodic ripple",
            );
        }
    }
    Ok(doc.finish())
}

/// Render four quantities on separate scales. Parked intervals break the margin traces.
pub fn diagnostics_svg(run: &Scenario) -> Result<String, AtlasError> {
    run.validate()?;
    let channels = |degrees| {
        run.topology
            .links
            .iter()
            .enumerate()
            .filter(|(_, l)| phase(l.kind) == degrees)
            .map(|(i, l)| Series {
                label: &l.name,
                slot: SLOTS[i],
                values: run
                    .steps
                    .iter()
                    .map(|s| s.links[i].signal.map(margin))
                    .collect(),
            })
            .collect::<Vec<_>>()
    };
    let mut rows = vec![
        (
            "error_j",
            "Residual (J)",
            vec![Series {
                label: "Step imbalance",
                slot: 6,
                values: run.steps.iter().map(|s| Some(s.energy.error_j())).collect(),
            }],
        ),
        (
            "power_w",
            "Power (W)",
            islands(run, |s, i| s.islands[i].power_w()),
        ),
        ("clock_q", "Clock Q", islands(run, |s, i| s.islands[i].q)),
        ("margin_deg", "Margin (°)", channels(true)),
        ("margin_db", "Margin (dB)", channels(false)),
    ];
    rows.retain(|(_, _, lines)| !lines.is_empty());
    let mut doc = begin_panel(
        "diagnostics",
        65.0 + 224.0 * rows.len() as f64,
        &format!(
            "Energy balance and operating margins  /  {}",
            trim_label(&run.name, 45)
        ),
        &format!(
            "Maximum step error {} J  ·  Cumulative error {} J  ·  Gaps indicate parked channels",
            short(run.result.max_step_error_j),
            short(run.result.energy.error_j())
        ),
    );
    for (i, (metric, unit, lines)) in rows.iter().enumerate() {
        let top = 98.0 + 224.0 * i as f64;
        Plot::draw(
            &mut doc,
            run,
            frame(top, top + 136.0),
            metric,
            unit,
            lines,
            None,
        )?;
    }
    Ok(doc.finish())
}
