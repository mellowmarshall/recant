//! Breakeven shading band and multi-row wrapped legend for adiabatic DVFS charts.

use super::{BreakevenWindow, DvfsChartSpec, VizError};
use crate::chart::Frame;
use crate::markup::{Doc, Px, exact};
use crate::pareto_svg::log_chart::{check_svg_pt, format_si_value};
use crate::scale::Log10;

pub(super) const CORNER_COLORS: [&str; 8] = [
    "#0072B2", "#009E73", "#D55E00", "#CC79A7", "#E69F00", "#56B4E9", "#882255", "#332288",
];

pub(super) const LEGEND_ROW_H: f64 = 22.0;

fn curve_legend_width(text: &str) -> f64 {
    24.0 + text.chars().count() as f64 * 6.3 + 18.0
}

pub(super) fn curve_legend_rows(spec: &DvfsChartSpec, frame: &Frame, canvas_w: f64) -> usize {
    let mut rows = 1usize;
    let mut lx = frame.x0();
    for curve in &spec.curves {
        let text = format!("{} ({})", curve.label, curve.provenance.badge());
        let item_w = curve_legend_width(&text);
        if lx > frame.x0() && lx + item_w > canvas_w - 24.0 {
            rows += 1;
            lx = frame.x0();
        }
        lx += item_w;
    }
    rows
}

pub(super) fn draw_breakeven_band(
    doc: &mut Doc,
    win: &BreakevenWindow,
    frame: &Frame,
    x_scale: &Log10,
) -> Result<(), VizError> {
    let x0_raw = x_scale.at(win.f_min_hz);
    let x1_raw = x_scale.at(win.f_max_hz);
    check_svg_pt(x0_raw, x1_raw, "breakeven_band")?;
    let bx0 = x0_raw.clamp(frame.x0(), frame.x1());
    let bx1 = x1_raw.clamp(frame.x0(), frame.x1());
    let bw = (bx1 - bx0).max(0.0);
    let fmin_s = exact(win.f_min_hz);
    let fmax_s = exact(win.f_max_hz);
    doc.open(
        "g",
        &[
            ("class", &"breakeven-window"),
            ("data-f-min-hz", &fmin_s),
            ("data-f-max-hz", &fmax_s),
        ],
    );
    doc.leaf(
        "rect",
        &[
            ("class", &"breakeven-band"),
            ("data-f-min-hz", &fmin_s),
            ("data-f-max-hz", &fmax_s),
            ("x", &Px(bx0)),
            ("y", &Px(frame.y1())),
            ("width", &Px(bw)),
            ("height", &Px(frame.y0() - frame.y1())),
        ],
    );
    for ex in [bx0, bx1] {
        doc.leaf(
            "line",
            &[
                ("class", &"breakeven-edge"),
                ("x1", &Px(ex)),
                ("y1", &Px(frame.y1())),
                ("x2", &Px(ex)),
                ("y2", &Px(frame.y0())),
            ],
        );
    }
    let badge_txt = format!(
        "{}: [{} .. {}]",
        win.label,
        format_si_value(win.f_min_hz, "Hz"),
        format_si_value(win.f_max_hz, "Hz")
    );
    doc.text_el(
        "text",
        &[
            ("class", &"breakeven-lbl"),
            ("x", &Px((bx0 + bx1) * 0.5)),
            ("y", &Px(frame.y1() + 15.0)),
            ("text-anchor", &"middle"),
        ],
        &badge_txt,
    );
    doc.close();
    doc.nl();
    Ok(())
}

pub(super) fn draw_legend(
    doc: &mut Doc,
    spec: &DvfsChartSpec,
    frame: &Frame,
    canvas_w: f64,
    has_breakeven: bool,
) {
    let mut ly = 562.0;
    doc.open("g", &[("class", &"dvfs-legend")]);
    let mut lx = frame.x0();
    for (idx, curve) in spec.curves.iter().enumerate() {
        let color = CORNER_COLORS[idx % CORNER_COLORS.len()];
        let text = format!("{} ({})", curve.label, curve.provenance.badge());
        let item_w = curve_legend_width(&text);
        if lx > frame.x0() && lx + item_w > canvas_w - 24.0 {
            ly += LEGEND_ROW_H;
            lx = frame.x0();
        }
        doc.leaf(
            "line",
            &[
                ("stroke", &color),
                ("stroke-width", &"2.6"),
                ("x1", &Px(lx)),
                ("y1", &Px(ly)),
                ("x2", &Px(lx + 18.0)),
                ("y2", &Px(ly)),
            ],
        );
        doc.leaf(
            "circle",
            &[
                ("class", &"fopt-dot"),
                ("fill", &color),
                ("cx", &Px(lx + 9.0)),
                ("cy", &Px(ly)),
                ("r", &"3.5"),
            ],
        );
        doc.text_el(
            "text",
            &[
                ("class", &"mono"),
                ("x", &Px(lx + 24.0)),
                ("y", &Px(ly + 4.0)),
            ],
            &text,
        );
        lx += item_w;
    }

    let y2 = ly + 28.0;
    let mut rx = frame.x0();
    if let Some(ref cmos) = spec.cmos_reference {
        doc.leaf(
            "line",
            &[
                ("class", &"cmos-ref"),
                ("x1", &Px(rx)),
                ("y1", &Px(y2)),
                ("x2", &Px(rx + 22.0)),
                ("y2", &Px(y2)),
            ],
        );
        let cmos_lbl = format!("{} ({})", cmos.label, cmos.provenance.badge());
        doc.text_el(
            "text",
            &[
                ("class", &"mono"),
                ("x", &Px(rx + 28.0)),
                ("y", &Px(y2 + 4.0)),
            ],
            &cmos_lbl,
        );
        rx += 28.0 + cmos_lbl.chars().count() as f64 * 6.3 + 22.0;
    }
    if has_breakeven {
        doc.leaf(
            "rect",
            &[
                ("class", &"breakeven-band"),
                ("stroke", &"#009E73"),
                ("stroke-width", &"1"),
                ("x", &Px(rx)),
                ("y", &Px(y2 - 6.0)),
                ("width", &"14"),
                ("height", &"12"),
            ],
        );
        doc.text_el(
            "text",
            &[
                ("class", &"breakeven-lbl"),
                ("x", &Px(rx + 20.0)),
                ("y", &Px(y2 + 4.0)),
            ],
            "Adiabatic-vs-CMOS Breakeven Band [f_min, f_max]",
        );
    }
    doc.close();
    doc.nl();
}
