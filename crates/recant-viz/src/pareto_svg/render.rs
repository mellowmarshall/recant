//! Standalone deterministic SVG renderer for log-log Pareto frontier charts.

use std::fmt::Write;

use super::log_chart::{
    LOG_CHART_CSS, ProvenanceTag, check_svg_pt, draw_log_grid_and_axes, draw_provenance_banner,
    format_si_value,
};
use super::{
    ARCHITECTURE_STYLES, MarkerShape, ParetoChartSpec, ParetoDatum, VizError,
    compute_pareto_frontier_2d, style_for,
};
use crate::chart::Frame;
use crate::markup::{Doc, Px, exact};
use crate::palette::style;
use crate::scale::Log10;

const CANVAS_W: f64 = 960.0;
const CANVAS_H: f64 = 610.0;
const PLOT_FRAME: Frame = Frame {
    w: CANVAS_W,
    h: 530.0,
    left: 92.0,
    right: 36.0,
    top: 112.0,
    bottom: 58.0,
};

struct MarkerGeom<'a> {
    shape: MarkerShape,
    cx: f64,
    cy: f64,
    radius: f64,
    color: &'a str,
    calibrated: bool,
}

fn draw_shape(
    doc: &mut Doc,
    mg: MarkerGeom<'_>,
    extra: &[(&str, &dyn std::fmt::Display)],
    tip: Option<&str>,
) {
    let (cx, cy, radius) = (mg.cx, mg.cy, mg.radius);
    let fill = if mg.calibrated { mg.color } else { "#ffffff" };
    let stroke = if mg.calibrated { "#ffffff" } else { mg.color };
    let stroke_w = if mg.calibrated { "1.2" } else { "2.2" };
    let mut attrs: Vec<(&str, &dyn std::fmt::Display)> = vec![
        ("fill", &fill),
        ("stroke", &stroke),
        ("stroke-width", &stroke_w),
    ];
    attrs.extend_from_slice(extra);

    match mg.shape {
        MarkerShape::Circle => {
            let (x_p, y_p, r_p) = (Px(cx), Px(cy), Px(radius));
            attrs.extend_from_slice(&[("cx", &x_p), ("cy", &y_p), ("r", &r_p)]);
            emit_marker_el(doc, "circle", &attrs, tip);
        }
        MarkerShape::Square => {
            let side = radius * 1.8;
            let (x_p, y_p, s_p) = (Px(cx - side * 0.5), Px(cy - side * 0.5), Px(side));
            attrs.extend_from_slice(&[("x", &x_p), ("y", &y_p), ("width", &s_p), ("height", &s_p)]);
            emit_marker_el(doc, "rect", &attrs, tip);
        }
        MarkerShape::Diamond => {
            let d = radius * 1.3;
            let pts = format!(
                "{},{} {},{} {},{} {},{}",
                Px(cx),
                Px(cy - d),
                Px(cx + d),
                Px(cy),
                Px(cx),
                Px(cy + d),
                Px(cx - d),
                Px(cy)
            );
            attrs.push(("points", &pts));
            emit_marker_el(doc, "polygon", &attrs, tip);
        }
        MarkerShape::TriangleUp => {
            let d = radius * 1.25;
            let pts = format!(
                "{},{} {},{} {},{}",
                Px(cx),
                Px(cy - d),
                Px(cx + d),
                Px(cy + d * 0.85),
                Px(cx - d),
                Px(cy + d * 0.85)
            );
            attrs.push(("points", &pts));
            emit_marker_el(doc, "polygon", &attrs, tip);
        }
        MarkerShape::TriangleDown => {
            let d = radius * 1.25;
            let pts = format!(
                "{},{} {},{} {},{}",
                Px(cx - d),
                Px(cy - d * 0.85),
                Px(cx + d),
                Px(cy - d * 0.85),
                Px(cx),
                Px(cy + d)
            );
            attrs.push(("points", &pts));
            emit_marker_el(doc, "polygon", &attrs, tip);
        }
    }
}

fn emit_marker_el(
    doc: &mut Doc,
    tag: &'static str,
    attrs: &[(&str, &dyn std::fmt::Display)],
    tip: Option<&str>,
) {
    if let Some(title) = tip {
        doc.open(tag, attrs);
        doc.text_el("title", &[], title);
        doc.close();
    } else {
        doc.leaf(tag, attrs);
    }
}

fn draw_legend(doc: &mut Doc, y_arch: f64, y_prov: f64) {
    doc.open("g", &[("class", &"pareto-legend")]);
    let mut lx = PLOT_FRAME.x0();
    for st in &ARCHITECTURE_STYLES {
        draw_shape(
            doc,
            MarkerGeom {
                shape: st.shape,
                cx: lx + 6.0,
                cy: y_arch,
                radius: 5.0,
                color: st.color,
                calibrated: true,
            },
            &[("class", &"legend-mark")],
            None,
        );
        doc.text_el(
            "text",
            &[
                ("class", &"mono"),
                ("x", &Px(lx + 16.0)),
                ("y", &Px(y_arch + 4.0)),
            ],
            st.label,
        );
        lx += 20.0 + st.label.chars().count() as f64 * 6.5 + 16.0;
    }

    let px0 = PLOT_FRAME.x0();
    doc.leaf(
        "line",
        &[
            ("class", &"pareto-frontier"),
            ("x1", &Px(px0)),
            ("y1", &Px(y_prov)),
            ("x2", &Px(px0 + 24.0)),
            ("y2", &Px(y_prov)),
        ],
    );
    doc.text_el(
        "text",
        &[
            ("class", &"mono-ink"),
            ("x", &Px(px0 + 30.0)),
            ("y", &Px(y_prov + 4.0)),
        ],
        "2D Non-Dominated Pareto Frontier",
    );

    let bx1 = px0 + 276.0;
    draw_shape(
        doc,
        MarkerGeom {
            shape: MarkerShape::Circle,
            cx: bx1,
            cy: y_prov,
            radius: 5.0,
            color: "#1a7f37",
            calibrated: true,
        },
        &[("data-legend-provenance", &"calibrated")],
        None,
    );
    doc.text_el(
        "text",
        &[
            ("class", &"prov-cal-txt"),
            ("x", &Px(bx1 + 10.0)),
            ("y", &Px(y_prov + 4.0)),
        ],
        ProvenanceTag::CalibratedSim.badge(),
    );

    let bx2 = bx1 + 140.0;
    draw_shape(
        doc,
        MarkerGeom {
            shape: MarkerShape::Circle,
            cx: bx2,
            cy: y_prov,
            radius: 5.0,
            color: "#9a6700",
            calibrated: false,
        },
        &[("data-legend-provenance", &"uncalibrated")],
        None,
    );
    doc.text_el(
        "text",
        &[
            ("class", &"prov-uncal-txt"),
            ("x", &Px(bx2 + 10.0)),
            ("y", &Px(y_prov + 4.0)),
        ],
        "[I] UNCALIBRATED (analytical projection)",
    );
    doc.close();
    doc.nl();
}

fn draw_point(doc: &mut Doc, pt: &ParetoDatum, idx: usize, is_frontier: bool, cx: f64, cy: f64) {
    let st = style_for(pt.architecture);
    let arch_key = pt.architecture.key();
    let prov = pt.provenance.data_attr();
    let opt = if is_frontier { "true" } else { "false" };
    let src_e = exact(pt.energy_per_op_j);
    let src_l = exact(pt.latency_s);
    if is_frontier {
        doc.leaf(
            "circle",
            &[
                ("class", &"fopt-ring"),
                ("cx", &Px(cx)),
                ("cy", &Px(cy)),
                ("r", &"9.0"),
                ("aria-hidden", &"true"),
            ],
        );
    }
    let tip = format!(
        "{} ({}, {}): latency={}, energy={} [{}]{}",
        pt.label,
        st.label,
        pt.provenance.badge(),
        format_si_value(pt.latency_s, "s"),
        format_si_value(pt.energy_per_op_j, "J"),
        if is_frontier { "PARETO" } else { "dominated" },
        if pt.note.is_empty() {
            String::new()
        } else {
            format!(" — {}", pt.note)
        }
    );
    draw_shape(
        doc,
        MarkerGeom {
            shape: st.shape,
            cx,
            cy,
            radius: if is_frontier { 6.0 } else { 5.0 },
            color: st.color,
            calibrated: pt.provenance.is_calibrated(),
        },
        &[
            ("data-series", &arch_key),
            ("data-index", &idx),
            ("data-source", &src_e),
            ("data-latency-s", &src_l),
            ("data-energy-j", &src_e),
            ("data-architecture", &arch_key),
            ("data-provenance", &prov),
            ("data-pareto-optimal", &opt),
        ],
        Some(&tip),
    );
}

/// Render a validated [`ParetoChartSpec`] as a standalone log-log SVG chart.
pub fn render_pareto_svg(spec: &ParetoChartSpec) -> Result<String, VizError> {
    spec.validate()?;
    let frontier = compute_pareto_frontier_2d(&spec.points)?;
    let mut is_frontier = vec![false; spec.points.len()];
    for &idx in &frontier {
        is_frontier[idx] = true;
    }

    let (mut lo_l, mut hi_l) = (f64::INFINITY, 0.0_f64);
    let (mut lo_e, mut hi_e) = (f64::INFINITY, 0.0_f64);
    for pt in &spec.points {
        lo_l = lo_l.min(pt.latency_s);
        hi_l = hi_l.max(pt.latency_s);
        lo_e = lo_e.min(pt.energy_per_op_j);
        hi_e = hi_e.max(pt.energy_per_op_j);
    }
    let x_scale = Log10::around(lo_l, hi_l, PLOT_FRAME.x0() + 18.0, PLOT_FRAME.x1() - 18.0);
    let y_scale = Log10::around(lo_e, hi_e, PLOT_FRAME.y0() - 12.0, PLOT_FRAME.y1() + 12.0);

    let mut doc = Doc::new();
    let w = Px(CANVAS_W);
    let h = Px(CANVAS_H);
    let vb = format_args!("0 0 {w} {h}");
    let all_cal = spec.all_calibrated();
    let prov_attr = if all_cal {
        "calibrated"
    } else {
        "uncalibrated"
    };
    let pts_n = spec.points.len();
    let front_n = frontier.len();
    doc.open(
        "svg",
        &[
            ("xmlns", &"http://www.w3.org/2000/svg"),
            ("class", &"viz pareto-loglog"),
            ("viewBox", &vb),
            ("width", &w),
            ("height", &h),
            ("role", &"img"),
            ("data-view", &"pareto-loglog"),
            ("data-points", &pts_n),
            ("data-frontier-count", &front_n),
            ("data-provenance", &prov_attr),
        ],
    );
    doc.text_el("title", &[], &spec.title);
    doc.text_el(
        "desc",
        &[],
        &format!(
            "Log-log Energy-per-Op vs Latency Pareto frontier comparing {} design points ({} Pareto-optimal, provenance={prov_attr}).",
            pts_n, front_n
        ),
    );
    doc.open("style", &[]);
    doc.raw(&style());
    doc.raw(LOG_CHART_CSS);
    doc.close();
    doc.leaf(
        "rect",
        &[
            ("class", &"bg"),
            ("width", &w),
            ("height", &h),
            ("rx", &"6"),
        ],
    );
    doc.nl();

    doc.text_el(
        "text",
        &[("class", &"title"), ("x", &Px(24.0)), ("y", &Px(28.0))],
        &spec.title,
    );
    doc.text_el(
        "text",
        &[("class", &"mono"), ("x", &Px(24.0)), ("y", &Px(46.0))],
        &spec.subtitle,
    );
    draw_provenance_banner(&mut doc, CANVAS_W, 56.0, all_cal, &spec.provenance_note);

    draw_log_grid_and_axes(
        &mut doc,
        &PLOT_FRAME,
        &x_scale,
        &y_scale,
        "s",
        "J",
        &spec.x_axis_label,
        &spec.y_axis_label,
    );

    let mut poly_pts = String::with_capacity(frontier.len() * 18);
    for (k, &idx) in frontier.iter().enumerate() {
        let pt = &spec.points[idx];
        let (px, py) = check_svg_pt(
            x_scale.at(pt.latency_s),
            y_scale.at(pt.energy_per_op_j),
            "pareto_frontier",
        )?;
        if k > 0 {
            poly_pts.push(' ');
        }
        let _ = write!(poly_pts, "{},{}", Px(px), Px(py));
    }
    doc.leaf(
        "polyline",
        &[
            ("class", &"pareto-frontier"),
            ("data-series", &"pareto_frontier"),
            ("data-frontier-count", &front_n),
            ("points", &poly_pts),
        ],
    );
    doc.nl();

    doc.open("g", &[("class", &"pareto-points")]);
    for (idx, pt) in spec.points.iter().enumerate() {
        let (cx, cy) = check_svg_pt(
            x_scale.at(pt.latency_s),
            y_scale.at(pt.energy_per_op_j),
            "pareto_point",
        )?;
        draw_point(&mut doc, pt, idx, is_frontier[idx], cx, cy);
    }
    doc.close();
    doc.nl();

    draw_legend(&mut doc, 554.0, 582.0);
    Ok(doc.finish())
}
