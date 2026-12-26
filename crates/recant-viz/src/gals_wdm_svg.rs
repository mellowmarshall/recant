//! Edge-accurate fft8_q15 timelines. The portability report contains totals,
//! so we step a fresh executor to recover the ordering of the blocked edges.

use recant_engine::gals_exec::{Dir, GalsError, IslandStats};
use recant_engine::gals_fft_demo::{Fft8Demo, FftComparison, FftMode, FftReport};
use recant_engine::gals_wdm::InterconnectSpec;

use crate::VizError;
use crate::chart::{self, Mark};
use crate::markup::{Doc, Px};
use crate::panel::{Axis, begin_panel, clean, frame, invalid, limit, short, text};

const ROW: f64 = 210.0;
const STATES: [&str; 3] = ["active", "send-stall", "recv-stall"];

#[derive(Debug)]
struct Span {
    state: usize,
    ticks: u64,
}

/// A parity-checked forward traversal per mode. Only adjacent edges of
/// the same kind on the same island share a span.
#[derive(Debug)]
pub struct GalsTimeline {
    report: FftReport,
    lanes: Vec<[Vec<Span>; 2]>,
}

fn counts(s: &IslandStats) -> [u64; 3] {
    [s.active_ticks, s.send_stalls, s.recv_stalls]
}

fn engine_error(e: GalsError) -> VizError {
    invalid("GALS execution", format!("{e:?}"))
}

impl GalsTimeline {
    /// Verify full output and reversal, then capture edges within the same
    /// per-run budget. At most 128 modes and 65,536 spans across all lanes.
    /// An empty selection makes an empty panel without a parity claim.
    pub fn capture(demo: &Fft8Demo, modes: &[FftMode], max_ticks: u64) -> Result<Self, VizError> {
        limit(modes.len(), 128)?;
        if modes.is_empty() {
            return Ok(Self {
                report: FftReport {
                    rows: vec![],
                    outputs: vec![],
                },
                lanes: vec![],
            });
        }
        let report = demo.compare(modes, max_ticks).map_err(engine_error)?;
        let mut lanes = Vec::new();
        let mut spans = 0;
        for row in &report.rows {
            let mut engine = demo.executor(&row.mode).map_err(engine_error)?;
            let mut pair: [Vec<Span>; 2] = Default::default();
            let mut prev = engine.stats();
            for _ in 0..max_ticks {
                let done = engine.advance(Dir::Forward, 1).map_err(engine_error)?;
                let next = engine.stats();
                for (id, lane) in pair.iter_mut().enumerate() {
                    let before = counts(&prev.islands[id]);
                    let after = counts(&next.islands[id]);
                    if let Some(state) = (0..3).find(|&i| before[i] != after[i]) {
                        if let Some(last) = lane.last_mut().filter(|s| s.state == state) {
                            last.ticks += 1;
                        } else {
                            spans += 1;
                            limit(spans, 65_536)?;
                            lane.push(Span { state, ticks: 1 });
                        }
                    }
                }
                prev = next;
                if done {
                    break;
                }
            }
            if prev != row.forward {
                return Err(invalid(
                    "GALS trace",
                    "edge totals differ from the verified run",
                ));
            }
            lanes.push(pair);
        }
        Ok(Self { report, lanes })
    }

    /// Engine costs and reference records in capture order.
    pub fn report(&self) -> &FftReport {
        &self.report
    }
}

fn swimlane(
    doc: &mut Doc,
    row: &FftComparison,
    run: usize,
    id: usize,
    lane: &[Span],
    axis: Axis,
    y: f64,
) {
    let clock = row.mode.clocks[id];
    let [active, send, recv] = counts(&row.forward.islands[id]);
    doc.open(
        "g",
        &[
            ("data-island", &id),
            ("data-period-ps", &clock.period_ps),
            ("data-phase-ps", &clock.phase_ps),
            ("data-active-ticks", &active),
            ("data-send-stalls", &send),
            ("data-recv-stalls", &recv),
        ],
    );
    text(doc, 28.0, y + 14.0, "ink", &format!("Island {id}"));
    text(
        doc,
        100.0,
        y - 6.0,
        "",
        &format!(
            "Period {} ps   ·   Phase {} ps   ·   {active} active   /   {send} send stalls   /   {recv} receive stalls",
            clock.period_ps, clock.phase_ps
        ),
    );
    doc.leaf(
        "rect",
        &[
            ("x", &100),
            ("y", &Px(y)),
            ("width", &872),
            ("height", &18),
            ("class", &"q0"),
        ],
    );
    let mut start = u128::from(clock.phase_ps);
    for (i, span) in lane.iter().enumerate() {
        let end = start + u128::from(span.ticks) * u128::from(clock.period_ps);
        let x = axis.at(start as f64);
        let w = axis.at(end as f64) - x;
        let state = STATES[span.state];
        doc.open(
            "rect",
            &[
                ("x", &Px(x)),
                ("y", &Px(y)),
                ("width", &Px(w)),
                ("height", &18),
                ("fill", &format!("var(--s{})", [0, 1, 6][span.state])),
                ("data-series", &format!("run-{run}-island-{id}-{state}")),
                ("data-state", &state),
                ("data-index", &i),
                ("data-source", &span.ticks),
                ("data-start-ps", &start),
                ("data-end-ps", &end),
            ],
        );
        doc.text_el(
            "title",
            &[],
            &format!("{state} · {} ticks · {start}–{end} ps", span.ticks),
        );
        doc.close();
        start = end;
    }
    doc.close();
}

fn links(doc: &mut Doc, row: &FftComparison, run: usize, y: f64) {
    let spec = row.mode.link;
    let kind = match spec {
        InterconnectSpec::SynchronousWire => "Wire",
        InterconnectSpec::RtwoGalsSerDes { .. } => "SerDes",
        InterconnectSpec::WdmMicrocombLink { .. } => "WDM",
    };
    for (i, link) in row.forward.links.iter().enumerate() {
        let y = y + 24.0 * i as f64;
        doc.open(
            "g",
            &[
                ("data-series", &format!("run-{run}-link-energy-pj")),
                ("data-index", &i),
                ("data-source", &link.energy_pj),
                ("data-words", &link.words),
                ("data-max-occupancy", &link.max_occupancy),
                ("data-depth", &spec.depth()),
                ("data-wavelengths", &spec.lanes()),
                ("data-peak-busy-lanes", &link.peak_busy_lanes),
                ("data-peak-lane-utilization", &link.peak_lane_utilization),
                ("data-flight-ps", &link.flight_ps),
                ("data-flight-cycles", &link.flight_cycles),
            ],
        );
        text(doc, 28.0, y, "ink", &format!("{kind}   {i} → {}", 1 - i));
        text(doc, 145.0, y, "", &format!("{} words", link.words));
        text(doc, 265.0, y, "", &format!("{} pJ", short(link.energy_pj)));
        text(
            doc,
            385.0,
            y,
            "",
            &format!("FIFO  {} / {}", link.max_occupancy, spec.depth()),
        );
        meter(
            doc,
            520.0,
            y,
            link.max_occupancy as f64 / spec.depth() as f64,
            0,
        );
        if spec.lanes() > 0 {
            text(
                doc,
                650.0,
                y,
                "",
                &format!(
                    "{} / {} wavelengths   ·   {}%",
                    link.peak_busy_lanes,
                    spec.lanes(),
                    short(100.0 * link.peak_lane_utilization)
                ),
            );
            meter(doc, 874.0, y, link.peak_lane_utilization, 6);
        }
        doc.close();
    }
}

fn meter(doc: &mut Doc, x: f64, y: f64, fraction: f64, slot: usize) {
    for (fill, width) in [
        ("var(--q0)".into(), 98.0),
        (format!("var(--s{slot})"), 98.0 * fraction),
    ] {
        doc.leaf(
            "rect",
            &[
                ("x", &Px(x)),
                ("y", &Px(y - 9.0)),
                ("width", &Px(width)),
                ("height", &9),
                ("rx", &2),
                ("fill", &fill),
            ],
        );
    }
}

/// Standalone, time-aligned island lanes with peak FIFO and optical utilization.
pub fn render_gals_wdm_svg(trace: &GalsTimeline) -> String {
    let rows = &trace.report.rows;
    let mut doc = begin_panel(
        "gals-wdm",
        146.0 + ROW * rows.len() as f64,
        "GALS   /   fft8_q15 island timeline",
        "Forward edges on a shared time axis. FIFO and wavelength bars show peak use. Energy covers transmitted bits.",
    );
    if rows.is_empty() {
        text(&mut doc, 28.0, 96.0, "ink", "No island traces selected");
        return doc.finish();
    }
    chart::legend(
        &mut doc,
        28.0,
        71.0,
        &[
            (0, "Active", Mark::Dot),
            (1, "Send stall", Mark::Dot),
            (6, "Receive stall", Mark::Dot),
        ],
    );
    doc.open("g", &[("data-exact-parity", &true)]);
    doc.leaf(
        "rect",
        &[
            ("x", &548),
            ("y", &57),
            ("width", &448),
            ("height", &26),
            ("rx", &6),
            ("fill", &"var(--s5)"),
            ("fill-opacity", &"0.12"),
        ],
    );
    text(
        &mut doc,
        564.0,
        75.0,
        "ink",
        "✓  Exact parity with lockstep and MIR   ·   All islands and FIFOs restored",
    );
    doc.close();
    let f = frame(0.0, 91.0);
    let end = rows
        .iter()
        .map(|row| row.forward.elapsed_ps)
        .max()
        .unwrap_or(0);
    let axis = Axis::new([0.0, end as f64], f.x0(), f.x1());
    chart::x_axis(&mut doc, &f, &axis.ticks(6, 1.0), "Elapsed time (ps)");
    for (i, row) in rows.iter().enumerate() {
        let y = 153.0 + ROW * i as f64;
        let name = clean(&row.mode.name);
        doc.open(
            "g",
            &[
                ("data-run", &i),
                ("data-name", &name),
                ("data-elapsed-ps", &row.forward.elapsed_ps),
            ],
        );
        text(
            &mut doc,
            28.0,
            y,
            "title",
            &name.chars().take(42).collect::<String>(),
        );
        text(
            &mut doc,
            678.0,
            y,
            "ink",
            &format!("{} ps elapsed", row.forward.elapsed_ps),
        );
        for (id, lane) in trace.lanes[i].iter().enumerate() {
            swimlane(
                &mut doc,
                row,
                i,
                id,
                lane,
                axis,
                y + 30.0 + 46.0 * id as f64,
            );
        }
        links(&mut doc, row, i, y + 125.0);
        doc.close();
    }
    doc.finish()
}
