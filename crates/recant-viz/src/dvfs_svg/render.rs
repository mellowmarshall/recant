//! Standalone deterministic SVG renderer for log-log adiabatic DVFS U-curves.

use std::fmt::Write;

use super::legend::{
    CORNER_COLORS, LEGEND_ROW_H, curve_legend_rows, draw_breakeven_band, draw_legend,
};
use super::{DvfsChartSpec, VizError, find_minimum_energy_point, resolve_breakeven_window};
use crate::chart::Frame;
use crate::markup::{Doc, Px, exact};
use crate::palette::style;
use crate::pareto_svg::log_chart::{
    LOG_CHART_CSS, check_svg_pt, draw_log_grid_and_axes, draw_provenance_banner, format_si_value,
};
use crate::scale::Log10;

const CANVAS_W: f64 = 960.0;
const BASE_CANVAS_H: f64 = 620.0;
const PLOT_FRAME: Frame = Frame {
    w: CANVAS_W,
    h: 536.0,
    left: 92.0,
    right: 36.0,
    top: 112.0,
    bottom: 58.0,
};

/// Render a validated [`DvfsChartSpec`] as a standalone log-log SVG chart.
pub fn render_dvfs_svg(spec: &DvfsChartSpec) -> Result<String, VizError> {
    spec.validate()?;
    let breakeven = resolve_breakeven_window(spec)?;

    let all_pts = spec.curves.iter().flat_map(|c| c.points.iter()).chain(
        spec.cmos_reference
            .iter()
            .flat_map(|cmos| cmos.points.iter()),
    );
    let (mut lo_f, mut hi_f) = (f64::INFINITY, 0.0_f64);
    let (mut lo_e, mut hi_e) = (f64::INFINITY, 0.0_f64);
    for pt in all_pts {
        lo_f = lo_f.min(pt.frequency_hz);
        hi_f = hi_f.max(pt.frequency_hz);
        lo_e = lo_e.min(pt.energy_j);
        hi_e = hi_e.max(pt.energy_j);
    }
    if let Some(ref win) = breakeven {
        lo_f = lo_f.min(win.f_min_hz);
        hi_f = hi_f.max(win.f_max_hz);
    }

    let x_scale = Log10::around(lo_f, hi_f, PLOT_FRAME.x0() + 14.0, PLOT_FRAME.x1() - 14.0);
    let y_scale = Log10::around(lo_e, hi_e, PLOT_FRAME.y0() - 14.0, PLOT_FRAME.y1() + 24.0);

    let extra_legend_rows = curve_legend_rows(spec, &PLOT_FRAME, CANVAS_W).saturating_sub(1);
    let canvas_h = BASE_CANVAS_H + (extra_legend_rows as f64) * LEGEND_ROW_H;
    let mut doc = Doc::new();
    let w = Px(CANVAS_W);
    let h = Px(canvas_h);
    let vb = format_args!("0 0 {w} {h}");
    let all_cal = spec.all_calibrated();
    let prov_attr = if all_cal {
        "calibrated"
    } else {
        "uncalibrated"
    };
    let curves_n = spec.curves.len();
    let has_be = breakeven.is_some();
    doc.open(
        "svg",
        &[
            ("xmlns", &"http://www.w3.org/2000/svg"),
            ("class", &"viz dvfs-ucurve"),
            ("viewBox", &vb),
            ("width", &w),
            ("height", &h),
            ("role", &"img"),
            ("data-view", &"dvfs-ucurve"),
            ("data-curves", &curves_n),
            ("data-has-breakeven", &has_be),
            ("data-provenance", &prov_attr),
        ],
    );
    doc.text_el("title", &[], &spec.title);
    doc.text_el(
        "desc",
        &[],
        &format!(
            "Log-log adiabatic DVFS energy-frequency U-curves across {} thermal/voltage corners (provenance={prov_attr}).",
            curves_n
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

    if let Some(ref win) = breakeven {
        draw_breakeven_band(&mut doc, win, &PLOT_FRAME, &x_scale)?;
    }

    draw_log_grid_and_axes(
        &mut doc,
        &PLOT_FRAME,
        &x_scale,
        &y_scale,
        "Hz",
        "J",
        &spec.x_axis_label,
        &spec.y_axis_label,
    );

    if let Some(ref cmos) = spec.cmos_reference {
        let mut pts_str = String::new();
        if cmos.points.len() == 1 {
            let py = y_scale.at(cmos.points[0].energy_j);
            check_svg_pt(PLOT_FRAME.x0(), py, "cmos_ref")?;
            let _ = write!(
                pts_str,
                "{},{} {},{}",
                Px(PLOT_FRAME.x0()),
                Px(py),
                Px(PLOT_FRAME.x1()),
                Px(py)
            );
        } else {
            for (k, pt) in cmos.points.iter().enumerate() {
                let (px, py) = check_svg_pt(
                    x_scale.at(pt.frequency_hz),
                    y_scale.at(pt.energy_j),
                    "cmos_ref",
                )?;
                if k > 0 {
                    pts_str.push(' ');
                }
                let _ = write!(pts_str, "{},{}", Px(px), Px(py));
            }
        }
        doc.leaf(
            "polyline",
            &[
                ("class", &"cmos-ref"),
                ("data-series", &"cmos_reference"),
                ("points", &pts_str),
            ],
        );
        doc.nl();
    }

    for (c_idx, curve) in spec.curves.iter().enumerate() {
        let color = CORNER_COLORS[c_idx % CORNER_COLORS.len()];
        let prov = curve.provenance.data_attr();
        doc.open(
            "g",
            &[
                ("class", &"dvfs-corner"),
                ("data-corner", &curve.id),
                ("data-provenance", &prov),
            ],
        );
        let mut poly = String::with_capacity(curve.points.len() * 18);
        for (k, pt) in curve.points.iter().enumerate() {
            let (px, py) = check_svg_pt(
                x_scale.at(pt.frequency_hz),
                y_scale.at(pt.energy_j),
                "dvfs_curve",
            )?;
            if k > 0 {
                poly.push(' ');
            }
            let _ = write!(poly, "{},{}", Px(px), Px(py));
        }
        doc.leaf(
            "polyline",
            &[
                ("fill", &"none"),
                ("stroke", &color),
                ("stroke-width", &"2.4"),
                ("data-series", &curve.id),
                ("points", &poly),
            ],
        );

        let stride = (curve.points.len() / 16).max(1);
        for (j, pt) in curve.points.iter().enumerate() {
            if j % stride != 0 && j + 1 != curve.points.len() {
                continue;
            }
            let (px, py) = check_svg_pt(
                x_scale.at(pt.frequency_hz),
                y_scale.at(pt.energy_j),
                "dvfs_point",
            )?;
            let src_e = exact(pt.energy_j);
            let src_f = exact(pt.frequency_hz);
            let tip = format!(
                "{} @ {}: {}",
                curve.label,
                format_si_value(pt.frequency_hz, "Hz"),
                format_si_value(pt.energy_j, "J")
            );
            doc.open(
                "circle",
                &[
                    ("fill", &color),
                    ("stroke", &"#ffffff"),
                    ("stroke-width", &"0.8"),
                    ("cx", &Px(px)),
                    ("cy", &Px(py)),
                    ("r", &"2.6"),
                    ("data-series", &curve.id),
                    ("data-index", &j),
                    ("data-source", &src_e),
                    ("data-hz", &src_f),
                ],
            );
            doc.text_el("title", &[], &tip);
            doc.close();
        }

        let opt = find_minimum_energy_point(curve)?;
        let (ox, oy) = check_svg_pt(
            x_scale.at(opt.frequency_hz),
            y_scale.at(opt.energy_j),
            "dvfs_fopt",
        )?;
        let opt_f_s = exact(opt.frequency_hz);
        let opt_e_s = exact(opt.energy_j);
        let opt_tip = format!(
            "{} f_opt = {}, E_min = {}",
            curve.label,
            format_si_value(opt.frequency_hz, "Hz"),
            format_si_value(opt.energy_j, "J")
        );
        doc.leaf(
            "circle",
            &[
                ("class", &"fopt-ring"),
                ("cx", &Px(ox)),
                ("cy", &Px(oy)),
                ("r", &"8.0"),
                ("aria-hidden", &"true"),
            ],
        );
        doc.open(
            "circle",
            &[
                ("class", &"fopt-dot"),
                ("fill", &color),
                ("cx", &Px(ox)),
                ("cy", &Px(oy)),
                ("r", &"5.0"),
                ("data-corner", &curve.id),
                ("data-f-opt-hz", &opt_f_s),
                ("data-e-opt-j", &opt_e_s),
            ],
        );
        doc.text_el("title", &[], &opt_tip);
        doc.close();

        let dy_lbl = if c_idx % 2 == 0 {
            -12.0 - (c_idx as f64 * 4.0)
        } else {
            20.0 + ((c_idx - 1) as f64 * 4.0)
        };
        let ly = (oy + dy_lbl).clamp(PLOT_FRAME.y1() + 26.0, PLOT_FRAME.y0() - 10.0);
        let lx = ox.clamp(PLOT_FRAME.x0() + 80.0, PLOT_FRAME.x1() - 80.0);
        let opt_lbl = format!(
            "f_opt={} ({})",
            format_si_value(opt.frequency_hz, "Hz"),
            format_si_value(opt.energy_j, "J")
        );
        doc.text_el(
            "text",
            &[
                ("class", &"fopt-lbl"),
                ("data-fopt-label", &curve.id),
                ("x", &Px(lx)),
                ("y", &Px(ly)),
                ("text-anchor", &"middle"),
            ],
            &opt_lbl,
        );
        doc.close();
        doc.nl();
    }

    draw_legend(&mut doc, spec, &PLOT_FRAME, CANVAS_W, has_be);
    Ok(doc.finish())
}
