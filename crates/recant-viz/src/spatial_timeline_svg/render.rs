#![doc = "SVG layout and drawing routines for Kahn-reversible spatial timelines."]

use super::{ConservationCheck, FlowDirection, RegionOp, SpatialTimeline};
use crate::chart;
use crate::markup::{Doc, Px, exact};
use crate::panel::{WIDTH, begin_tagged_panel, column_text, short, text, trim_label};

const PLOT_X0: f64 = 196.0;
const PLOT_X1: f64 = 876.0;
const LANE_H: f64 = 32.0;
const FIFO_H: f64 = 64.0;

fn draw_badges(doc: &mut Doc, c: &ConservationCheck) {
    let items = [
        (RegionOp::Send, "send"),
        (RegionOp::Recv, "recv"),
        (RegionOp::Commit, "commit"),
        (RegionOp::Unrecv, "unrecv"),
        (RegionOp::Unsend, "unsend"),
        (RegionOp::SendStall, "stall"),
    ];
    for (i, (op, name)) in items.iter().enumerate() {
        let x = 28.0 + i as f64 * 82.0;
        doc.leaf(
            "rect",
            &[
                ("x", &Px(x)),
                ("y", &60),
                ("width", &12),
                ("height", &12),
                ("rx", &2),
                ("fill", &op.fill()),
            ],
        );
        text(doc, x + 17.0, 70.0, "ink", name);
    }

    let ok = c.is_zero_residual();
    let accent = if ok { "var(--s5)" } else { "var(--flag)" };
    let msg = if ok {
        format!(
            "✓ ZERO-RESIDUAL ({} words) · BIT-CONSERVED · fwd {} / rev {} / commit {}",
            c.residual_words, c.forward_tokens, c.reverse_tokens, c.committed_tokens
        )
    } else if c.residual_words == 0 && c.residual_pj == 0.0 && c.bit_conserved {
        format!(
            "⚠ TOKEN IMBALANCE · fwd {} / rev {} / commit {}",
            c.forward_tokens, c.reverse_tokens, c.committed_tokens
        )
    } else {
        format!(
            "⚠ RESIDUAL {} words ({} pJ) · bit_conserved={}",
            c.residual_words,
            short(c.residual_pj),
            c.bit_conserved
        )
    };
    let pj_src = exact(c.residual_pj);
    doc.open(
        "g",
        &[
            ("class", &"conservation-badge"),
            ("data-zero-residual", &ok),
            ("data-bit-conserved", &c.bit_conserved),
            ("data-residual-words", &c.residual_words),
            ("data-series", &"conservation-residual-pj"),
            ("data-index", &0),
            ("data-source", &pj_src),
        ],
    );
    doc.text_el("title", &[], &msg);
    doc.leaf(
        "rect",
        &[
            ("x", &524),
            ("y", &54),
            ("width", &472),
            ("height", &26),
            ("rx", &6),
            ("fill", &accent),
            ("fill-opacity", &"0.13"),
            ("stroke", &accent),
            ("stroke-width", &"1.4"),
        ],
    );
    doc.text_el(
        "text",
        &[
            ("x", &536),
            ("y", &71),
            ("class", &"ink"),
            ("style", &"font:10px monospace"),
            ("data-series", &"conservation-residual-words"),
            ("data-index", &0),
            ("data-source", &c.residual_words),
        ],
        &trim_label(&msg, 72),
    );
    doc.close();
}

fn draw_phase_overlay(
    doc: &mut Doc,
    tl: &SpatialTimeline,
    step_w: f64,
    lane_top: f64,
    axis_y: f64,
) {
    let mut start = 0;
    for run in tl.steps.chunk_by(|a, b| a.direction == b.direction) {
        let direction = run[0].direction;
        let (fill, label) = match direction {
            FlowDirection::Forward => ("var(--s0)", "FORWARD"),
            FlowDirection::Reverse => ("var(--s6)", "REVERSE"),
        };
        let x = PLOT_X0 + start as f64 * step_w;
        let width = run.len() as f64 * step_w;
        doc.leaf(
            "rect",
            &[
                ("x", &Px(x)),
                ("y", &Px(lane_top - 18.0)),
                ("width", &Px(width)),
                ("height", &Px(axis_y - lane_top + 18.0)),
                ("fill", &fill),
                ("fill-opacity", &"0.06"),
                ("data-phase", &direction.key()),
            ],
        );
        if width >= 80.0 {
            doc.text_el(
                "text",
                &[
                    ("x", &Px(x + width / 2.0)),
                    ("y", &Px(lane_top - 6.0)),
                    ("text-anchor", &"middle"),
                    ("class", &"ink"),
                ],
                label,
            );
        }
        start += run.len();
    }
}

fn draw_region_lanes(doc: &mut Doc, tl: &SpatialTimeline, step_w: f64, lane_top: f64) {
    text(doc, 28.0, lane_top - 6.0, "title", "Region tracks");
    for (r_idx, r) in tl.regions.iter().enumerate() {
        let y = lane_top + r_idx as f64 * LANE_H;
        let slot_fill = format!("var(--s{})", r.arch.slot());
        doc.leaf(
            "rect",
            &[
                ("x", &28),
                ("y", &Px(y + 6.0)),
                ("width", &6),
                ("height", &18),
                ("rx", &2),
                ("fill", &slot_fill),
            ],
        );
        column_text(doc, 40.0, y + 19.0, "ink", &r.name, 12);
        text(doc, 136.0, y + 19.0, "", r.arch.label());
        doc.leaf(
            "rect",
            &[
                ("x", &Px(PLOT_X0)),
                ("y", &Px(y + 4.0)),
                ("width", &Px(PLOT_X1 - PLOT_X0)),
                ("height", &22),
                ("fill", &"var(--q0)"),
                ("fill-opacity", &"0.45"),
            ],
        );
        let series = format!("region-op-{}", r.id);
        for (s_idx, step) in tl.steps.iter().enumerate() {
            let event = step.region_events.iter().find(|ev| ev.region_id == r.id);
            let op = event.map_or(RegionOp::Idle, |ev| ev.op);
            let channel = event
                .and_then(|ev| ev.channel_id.as_deref())
                .unwrap_or_default();
            let gap = (step_w / 4.0).min(3.0);
            let x = PLOT_X0 + s_idx as f64 * step_w + gap / 2.0;
            let w = step_w - gap;
            let (stroke, sw) = if op.is_stall() {
                ("var(--flag)", "1.8")
            } else {
                ("var(--surface)", "0.8")
            };
            doc.open(
                "rect",
                &[
                    ("x", &Px(x)),
                    ("y", &Px(y + 5.0)),
                    ("width", &Px(w)),
                    ("height", &20),
                    ("rx", &3),
                    ("fill", &op.fill()),
                    ("stroke", &stroke),
                    ("stroke-width", &if step_w < 6.0 { "0" } else { sw }),
                    ("data-series", &series),
                    ("data-index", &s_idx),
                    ("data-source", &op.code()),
                    ("data-op", &op.key()),
                    ("data-channel-id", &channel),
                    ("data-direction", &step.direction.key()),
                    ("data-tick", &step.tick),
                    ("data-stall", &op.is_stall()),
                ],
            );
            doc.text_el(
                "title",
                &[],
                &format!(
                    "{} · tick {} ({} ps) · {} · {}{}",
                    r.name,
                    step.tick,
                    exact(step.time_ps),
                    step.direction.key(),
                    op.key(),
                    if channel.is_empty() {
                        String::new()
                    } else {
                        format!(" · {channel}")
                    }
                ),
            );
            doc.close();
            if step_w >= 20.0 {
                let ink = if op == RegionOp::Idle {
                    "var(--ink2)"
                } else {
                    "#ffffff"
                };
                doc.text_el(
                    "text",
                    &[
                        ("x", &Px(x + w / 2.0)),
                        ("y", &Px(y + 19.0)),
                        ("text-anchor", &"middle"),
                        (
                            "style",
                            &format!("font-size:10px;fill:{ink};pointer-events:none"),
                        ),
                    ],
                    op.short_tag(),
                );
            }
        }
    }
}

fn draw_fifo_tracks(
    doc: &mut Doc,
    tl: &SpatialTimeline,
    step_w: f64,
    header_y: f64,
    fifo_top: f64,
) {
    let cx = |i: usize| PLOT_X0 + (i as f64 + 0.5) * step_w;
    text(
        doc,
        28.0,
        header_y,
        "title",
        "Bounded FIFO occupancy (0..=N)",
    );
    for (c_idx, ch) in tl.channels.iter().enumerate() {
        let top = fifo_top + c_idx as f64 * FIFO_H;
        let (base_y, ceil_y) = (top + 46.0, top + 8.0);
        let plot_h = base_y - ceil_y;
        let cap = f64::from(ch.capacity);
        column_text(doc, 28.0, top + 20.0, "ink", &ch.name, 21);
        doc.text_el(
            "text",
            &[
                ("x", &28),
                ("y", &Px(top + 36.0)),
                ("style", &"font:10px monospace"),
            ],
            &format!("{} · N={}", ch.link.key(), ch.capacity),
        );
        doc.leaf(
            "line",
            &[
                ("x1", &Px(PLOT_X0)),
                ("y1", &Px(ceil_y)),
                ("x2", &Px(PLOT_X1)),
                ("y2", &Px(ceil_y)),
                ("class", &"grid dash"),
            ],
        );
        doc.leaf(
            "line",
            &[
                ("x1", &Px(PLOT_X0)),
                ("y1", &Px(base_y)),
                ("x2", &Px(PLOT_X1)),
                ("y2", &Px(base_y)),
                ("class", &"axis"),
            ],
        );

        let mut pts = Vec::new();
        let mut peak = 0u32;
        let mut stalls = 0u32;
        let series = format!("fifo-occ-{}", ch.id);
        for (s_idx, step) in tl.steps.iter().enumerate() {
            let Some(sample) = step
                .channel_occupancies
                .iter()
                .find(|o| o.channel_id == ch.id)
            else {
                continue;
            };
            peak = peak.max(sample.occupancy);
            if sample.stalled {
                stalls += 1;
                doc.leaf(
                    "rect",
                    &[
                        ("x", &Px(PLOT_X0 + s_idx as f64 * step_w)),
                        ("y", &Px(ceil_y)),
                        ("width", &Px(step_w)),
                        ("height", &Px(plot_h)),
                        ("fill", &"var(--flag)"),
                        ("fill-opacity", &"0.16"),
                        ("data-stall-band", &ch.id),
                        ("data-tick", &step.tick),
                    ],
                );
            }
            pts.push((
                cx(s_idx),
                base_y - (f64::from(sample.occupancy) / cap) * plot_h,
            ));
        }
        if pts.len() > 1 {
            chart::polyline(doc, ch.link.slot(), &pts);
        }
        let cls = format!("m{}", ch.link.slot());
        for (s_idx, step) in tl.steps.iter().enumerate() {
            let Some(sample) = step
                .channel_occupancies
                .iter()
                .find(|o| o.channel_id == ch.id)
            else {
                continue;
            };
            let y = base_y - (f64::from(sample.occupancy) / cap) * plot_h;
            doc.open(
                "circle",
                &[
                    ("cx", &Px(cx(s_idx))),
                    ("cy", &Px(y)),
                    ("r", &if sample.stalled { 4.5 } else { 3.2 }),
                    ("class", &cls),
                    ("data-series", &series),
                    ("data-index", &s_idx),
                    ("data-source", &sample.occupancy),
                    ("data-capacity", &ch.capacity),
                    ("data-tick", &step.tick),
                    ("data-stalled", &sample.stalled),
                ],
            );
            doc.text_el(
                "title",
                &[],
                &format!(
                    "{} · tick {} · occupancy {}/{} · stalled={}",
                    ch.name, step.tick, sample.occupancy, ch.capacity, sample.stalled
                ),
            );
            doc.close();
        }
        doc.text_el(
            "text",
            &[
                ("x", &Px(PLOT_X1 + 8.0)),
                ("y", &Px(top + 22.0)),
                ("class", &"ink"),
                ("style", &"font:10px monospace"),
            ],
            &format!("{peak}/{}", ch.capacity),
        );
        text(doc, PLOT_X1 + 8.0, top + 38.0, "", &format!("{stalls} st"));
    }
}

fn draw_axis(doc: &mut Doc, tl: &SpatialTimeline, step_w: f64, axis_y: f64) {
    let n_steps = tl.steps.len();
    doc.leaf(
        "line",
        &[
            ("x1", &Px(PLOT_X0)),
            ("y1", &Px(axis_y)),
            ("x2", &Px(PLOT_X1)),
            ("y2", &Px(axis_y)),
            ("class", &"axis"),
        ],
    );
    let digits = tl.steps[n_steps - 1].tick.to_string().len();
    let label_width = (8.0 * (digits + 1) as f64 + 10.0).max(42.0);
    let stride = (label_width / step_w).ceil() as usize;
    for (s_idx, step) in tl.steps.iter().enumerate() {
        let x = PLOT_X0 + (s_idx as f64 + 0.5) * step_w;
        let t_src = exact(step.time_ps);
        doc.open(
            "line",
            &[
                ("x1", &Px(x)),
                ("y1", &Px(axis_y)),
                ("x2", &Px(x)),
                ("y2", &Px(axis_y + 5.0)),
                ("class", &"axis"),
                ("data-series", &"step-time-ps"),
                ("data-index", &s_idx),
                ("data-source", &t_src),
                ("data-tick", &step.tick),
            ],
        );
        doc.text_el("title", &[], &format!("tick {} · {t_src} ps", step.tick));
        doc.close();
        let remaining = n_steps - 1 - s_idx;
        if remaining == 0 || (s_idx % stride == 0 && remaining >= stride) {
            doc.text_el(
                "text",
                &[
                    ("x", &Px(x)),
                    ("y", &Px(axis_y + 18.0)),
                    ("style", &"font:12px monospace"),
                    ("text-anchor", &"middle"),
                ],
                &format!("t{}", step.tick),
            );
        }
    }
    doc.text_el(
        "text",
        &[
            ("x", &Px((PLOT_X0 + PLOT_X1) / 2.0)),
            ("y", &Px(axis_y + 38.0)),
            ("text-anchor", &"middle"),
        ],
        "Synchronized Kahn execution step (tick)",
    );
}

pub(super) fn draw(tl: &SpatialTimeline) -> String {
    let step_w = (PLOT_X1 - PLOT_X0) / tl.steps.len() as f64;
    let lane_top = 116.0;
    let fifo_header_y = lane_top + tl.regions.len() as f64 * LANE_H + 34.0;
    let fifo_top = fifo_header_y + 18.0;
    let axis_y = fifo_top + tl.channels.len() as f64 * FIFO_H + 14.0;
    let mut doc = begin_tagged_panel(
        "spatial-timeline",
        WIDTH,
        axis_y + 52.0,
        tl.provenance,
        &tl.title,
        &tl.note,
    );
    draw_badges(&mut doc, &tl.conservation);
    draw_phase_overlay(&mut doc, tl, step_w, lane_top, axis_y);
    draw_region_lanes(&mut doc, tl, step_w, lane_top);
    draw_fifo_tracks(&mut doc, tl, step_w, fifo_header_y, fifo_top);
    draw_axis(&mut doc, tl, step_w, axis_y);
    doc.finish()
}
