//! Tank charge-recovery efficiency and dissipation overlay panel for `clock_svg`.

use std::fmt::Write;

use super::ClockTimelineData;
use super::render::{CANVAS_H, CANVAS_W};
use crate::chart::{self, Frame, Mark};
use crate::markup::{Doc, Px, exact};
use crate::scale::Linear;

const TANK_FRAME: Frame = Frame {
    w: CANVAS_W,
    h: CANVAS_H,
    left: 72.0,
    right: 76.0,
    top: 432.0,
    bottom: 62.0,
};

pub(super) fn draw_tank_overlay(doc: &mut Doc, data: &ClockTimelineData) {
    let f = TANK_FRAME;
    let sw = &data.spec.sweep;
    let pts = &sw.points;
    let n = pts.len();
    let vary_freq = pts
        .iter()
        .any(|p| (p.frequency_hz - pts[0].frequency_hz).abs() > 1e-6);
    let vary_skew = pts
        .iter()
        .any(|p| (p.phase_skew_rad - pts[0].phase_skew_rad).abs() > 1e-9);
    let (x_vals, x_title): (Vec<f64>, &str) = if vary_freq {
        (
            pts.iter().map(|p| p.frequency_hz * 1e-6).collect(),
            "operating frequency (MHz)",
        )
    } else if vary_skew {
        (
            pts.iter()
                .map(|p| p.phase_skew_rad * 180.0 / std::f64::consts::PI)
                .collect(),
            "inter-phase clock skew (deg)",
        )
    } else {
        (
            pts.iter().map(|p| p.load_mismatch_frac * 100.0).collect(),
            "load capacitance mismatch (%)",
        )
    };
    let (x_min, x_max) = x_vals
        .iter()
        .copied()
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), v| {
            (a.min(v), b.max(v))
        });
    let (d0, d1) = if (x_max - x_min).abs() < 1e-12 {
        (x_min - 1.0, x_max + 1.0)
    } else {
        (x_min, x_max)
    };
    let x = Linear {
        d0,
        d1,
        r0: f.x0(),
        r1: f.x1(),
    };
    let y_eta = Linear {
        d0: 0.0,
        d1: 100.0,
        r0: f.y0(),
        r1: f.y1(),
    };
    let max_loss_pj = pts
        .iter()
        .map(|p| p.total_loss_j * 1e12)
        .fold(0.0_f64, f64::max)
        .max(1e-6);
    let y_loss = Linear::zero_to(max_loss_pj, f.y0(), f.y1());

    doc.text_el(
        "text",
        &[
            ("class", &"panel-title"),
            ("x", &Px(f.x0())),
            ("y", &Px(392.0)),
        ],
        &format!(
            "Resonant Tank Charge Recovery & Dissipation Overlay · nom η={:.2}% · min η={:.2}% · lock violations={} · margin violations={}",
            sw.nominal_recovery_efficiency * 100.0,
            sw.min_recovery_efficiency * 100.0,
            sw.lock_violations,
            sw.margin_violations
        ),
    );
    chart::legend(
        doc,
        f.x0(),
        412.0,
        &[
            (2, "Charge recovery η (%)", Mark::Dot),
            (1, "Total dissipation (pJ/cycle)", Mark::Dot),
            (7, "Non-adiabatic loss (pJ/cycle)", Mark::Diamond),
        ],
    );

    chart::y_axis(doc, &f, &y_eta.ticks(5), "charge recovery η (%)");
    chart::x_axis(doc, &f, &x.ticks(6), x_title);

    let r_x = Px(f.x1() + 8.0);
    for (yy, lbl) in y_loss.ticks(4) {
        doc.text_el(
            "text",
            &[("class", &"mono"), ("x", &r_x), ("y", &Px(yy + 4.0))],
            &lbl,
        );
    }
    let rx_t = Px(CANVAS_W - 14.0);
    let ry_t = Px((f.y0() + f.y1()) * 0.5);
    let rot = format_args!("rotate(90 {rx_t} {ry_t})");
    doc.text_el(
        "text",
        &[
            ("x", &rx_t),
            ("y", &ry_t),
            ("text-anchor", &"middle"),
            ("transform", &rot),
        ],
        "energy loss (pJ / cycle)",
    );

    let floor_pct = data.spec.config.min_recovery_efficiency * 100.0;
    let floor_y = y_eta.at(floor_pct);
    doc.leaf(
        "line",
        &[
            ("class", &"floor-line"),
            ("x1", &Px(f.x0())),
            ("y1", &Px(floor_y)),
            ("x2", &Px(f.x1())),
            ("y2", &Px(floor_y)),
            ("data-floor-pct", &exact(floor_pct)),
        ],
    );

    let loss_pts: Vec<(f64, f64)> = x_vals
        .iter()
        .zip(pts)
        .map(|(&xv, p)| (x.at(xv), y_loss.at(p.total_loss_j * 1e12)))
        .collect();
    if n >= 2 {
        let mut poly = String::with_capacity(n * 18 + 32);
        let _ = write!(poly, "{},{}", Px(loss_pts[0].0), Px(f.y0()));
        for &(px, py) in &loss_pts {
            let _ = write!(poly, " {},{}", Px(px), Px(py));
        }
        let _ = write!(poly, " {},{}", Px(loss_pts[n - 1].0), Px(f.y0()));
        doc.leaf(
            "polygon",
            &[
                ("class", &"loss-area"),
                ("points", &poly),
                ("aria-hidden", &"true"),
            ],
        );
    }

    let eta_pts: Vec<(f64, f64)> = x_vals
        .iter()
        .zip(pts)
        .map(|(&xv, p)| (x.at(xv), y_eta.at(p.charge_recovery_efficiency * 100.0)))
        .collect();
    doc.open("g", &[("data-series", &"charge_recovery_eta")]);
    chart::polyline(doc, 2, &eta_pts);
    for (i, (pt, &(cx, cy))) in pts.iter().zip(&eta_pts).enumerate() {
        let cls = if pt.within_adler_lock {
            "m2"
        } else {
            "lock-bad"
        };
        let tip = format!(
            "pt {i}: η={:.2}%, loss={:.3} pJ, lock={}",
            pt.charge_recovery_efficiency * 100.0,
            pt.total_loss_j * 1e12,
            pt.within_adler_lock
        );
        chart::datum(
            doc,
            "circle",
            &[
                ("class", &cls),
                ("cx", &Px(cx)),
                ("cy", &Px(cy)),
                ("r", &"3.5"),
            ],
            "charge_recovery_eta",
            i,
            pt.charge_recovery_efficiency,
            &tip,
        );
    }
    doc.close();

    doc.open("g", &[("data-series", &"total_loss_j")]);
    for (i, (pt, &(cx, cy))) in pts.iter().zip(&loss_pts).enumerate() {
        let tip = format!(
            "pt {i}: total loss={:.3} pJ (non-adiabatic {:.3} pJ)",
            pt.total_loss_j * 1e12,
            pt.non_adiabatic_loss_j * 1e12
        );
        chart::datum(
            doc,
            "circle",
            &[
                ("class", &"m1"),
                ("cx", &Px(cx)),
                ("cy", &Px(cy)),
                ("r", &"2.6"),
            ],
            "total_loss_j",
            i,
            pt.total_loss_j,
            &tip,
        );
    }
    doc.close();

    doc.open("g", &[("data-series", &"non_adiabatic_loss_j")]);
    for (i, (&xv, pt)) in x_vals.iter().zip(pts).enumerate() {
        let cx = x.at(xv);
        let cy = y_loss.at(pt.non_adiabatic_loss_j * 1e12);
        let g = chart::diamond(cx, cy);
        let mut attrs: Vec<(&str, &dyn std::fmt::Display)> = vec![("class", &"m7")];
        attrs.extend(g.iter().map(|(k, v)| (*k, v as &dyn std::fmt::Display)));
        let tip = format!(
            "pt {i}: non-adiabatic loss={:.3} pJ",
            pt.non_adiabatic_loss_j * 1e12
        );
        chart::datum(
            doc,
            "rect",
            &attrs,
            "non_adiabatic_loss_j",
            i,
            pt.non_adiabatic_loss_j,
            &tip,
        );
    }
    doc.close();
    doc.nl();
}
