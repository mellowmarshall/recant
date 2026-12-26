//! Deterministic self-contained multi-phase H-tree SVG renderer.

use std::fmt::Write;

use super::elmore::ClockTreeSignoff;
use super::router::RoutedClockTree;
use super::{CLOCK_TREE_SCHEMA_VERSION, ClockTreeError};
use crate::macro_svg::xml_escape;
use crate::rules::Rules;
use crate::shapes::Rect;

pub use super::json::render_clock_tree_json;

const PHASE_COLORS: [&str; 8] = [
    "#0072B2", "#D55E00", "#009E73", "#CC79A7", "#E69F00", "#56B4E9", "#882255", "#332288",
];

const MARGIN_X: f64 = 36.0;
const HEADER_H: f64 = 122.0;
const LEGEND_H: f64 = 34.0;
const FOOTER_H: f64 = 44.0;
const MIN_PLOT_W: f64 = 760.0;
const MAX_PLOT_W: f64 = 1040.0;
const MIN_PLOT_H: f64 = 320.0;

const CSS: &str = concat!(
    ".htree{color-scheme:light dark;--bg:#ffffff;--panel:#f8f9fb;--ink:#161b22;--ink2:#57606a;",
    "--grid:#d0d7de;--pass:#1a7f37;--fail:#cf222e;}\n",
    ".htree text{font:11px ui-monospace,SFMono-Regular,Menlo,monospace;fill:var(--ink2)}\n",
    ".htree .bg{fill:var(--bg)}\n",
    ".htree .title{font:700 15px system-ui,-apple-system,sans-serif;fill:var(--ink)}\n",
    ".htree .sub{font:11.5px system-ui,-apple-system,sans-serif;fill:var(--ink2)}\n",
    ".htree .panel{fill:var(--panel);stroke:#24292f;stroke-width:1.4}\n",
    ".htree .tile-cell{fill:none;stroke:#8c959f;stroke-width:0.9;stroke-dasharray:4 3}\n",
    ".htree .tile-lbl{font:600 9.5px ui-monospace,SFMono-Regular,Menlo,monospace;fill:#6e7781}\n",
    ".htree .m4{fill-opacity:0.84}\n",
    ".htree .m5{fill-opacity:0.90;stroke:#161b22;stroke-width:0.35;stroke-opacity:0.45}\n",
    ".htree .v4{fill:#161b22;stroke:#ffffff;stroke-width:0.65}\n",
    ".htree .leaf-dot{stroke:#ffffff;stroke-width:0.8}\n",
    ".htree .root-ring{fill:none;stroke:#161b22;stroke-width:1.4}\n",
    ".htree .badge-ok{fill:#dafbe1;stroke:var(--pass);stroke-width:1.5}\n",
    ".htree .badge-ok-txt{font:700 11px ui-monospace,SFMono-Regular,Menlo,monospace;fill:var(--pass)}\n",
    ".htree .badge-err{fill:#ffebe9;stroke:var(--fail);stroke-width:1.5}\n",
    ".htree .badge-err-txt{font:700 11px ui-monospace,SFMono-Regular,Menlo,monospace;fill:var(--fail)}\n",
    ".htree .prov-bg{fill:#fff8c5;stroke:#d29922;stroke-width:1.3}\n",
    ".htree .prov-txt{font:700 10.5px ui-monospace,SFMono-Regular,Menlo,monospace;fill:#9a6700}\n",
    ".htree .prov-note{font:10.5px ui-monospace,SFMono-Regular,Menlo,monospace;fill:var(--ink2)}\n",
);

fn fmt_px(v: f64) -> Result<String, ClockTreeError> {
    if !v.is_finite() {
        return Err(ClockTreeError::RenderError(format!(
            "non-finite SVG coordinate {v}"
        )));
    }
    if v == 0.0 || (v > -0.005 && v < 0.0) {
        Ok("0.00".to_string())
    } else {
        Ok(format!("{v:.2}"))
    }
}

struct Transform {
    ox: f64,
    oy: f64,
    plot_h: f64,
    scale: f64,
}

impl Transform {
    fn map_rect(&self, rect: &Rect) -> Result<(f64, f64, f64, f64), ClockTreeError> {
        let x = self.ox + rect.x0 as f64 * self.scale;
        let y = self.oy + self.plot_h - rect.y1 as f64 * self.scale;
        let w = (rect.w().max(0) as f64 * self.scale).max(1.2);
        let h = (rect.h().max(0) as f64 * self.scale).max(1.2);
        if !(x.is_finite() && y.is_finite() && w.is_finite() && h.is_finite()) {
            return Err(ClockTreeError::RenderError(
                "non-finite mapped clock rectangle".to_string(),
            ));
        }
        Ok((x, y, w, h))
    }

    fn map_pt(&self, x_du: i64, y_du: i64) -> Result<(f64, f64), ClockTreeError> {
        let x = self.ox + x_du as f64 * self.scale;
        let y = self.oy + self.plot_h - y_du as f64 * self.scale;
        if !(x.is_finite() && y.is_finite()) {
            return Err(ClockTreeError::RenderError(
                "non-finite mapped clock coordinate".to_string(),
            ));
        }
        Ok((x, y))
    }
}

pub(super) fn validate_export_inputs(
    tree: &RoutedClockTree,
    signoff: &ClockTreeSignoff,
    r: &Rules,
) -> Result<(), ClockTreeError> {
    if tree.width_du <= 0 || tree.height_du <= 0 || r.dbu.num <= 0 || r.dbu.den <= 0 {
        return Err(ClockTreeError::RenderError(
            "clock tree dimensions and dbu must be strictly positive".to_string(),
        ));
    }
    let scalars = [
        signoff.width_nm,
        signoff.height_nm,
        signoff.t_ramp_s,
        signoff.max_elmore_s,
        signoff.max_skew_s,
        signoff.worst_tau_elmore_s,
        signoff.min_tau_elmore_s,
        signoff.delta_tau_max_s,
    ];
    if scalars.iter().any(|v| !v.is_finite()) {
        return Err(ClockTreeError::RenderError(
            "non-finite summary metric in clock tree signoff".to_string(),
        ));
    }
    for pm in &signoff.phases {
        let vals = [
            pm.total_wirelength_nm,
            pm.total_wirelength_um,
            pm.m4_wirelength_um,
            pm.m5_wirelength_um,
            pm.r_clk_ohm,
            pm.c_wire_f,
            pm.c_leaf_total_f,
            pm.c_clk_f,
            pm.tau_elmore_s,
            pm.tau_min_s,
            pm.intra_phase_skew_s,
        ];
        if vals.iter().any(|v| !v.is_finite()) {
            return Err(ClockTreeError::RenderError(format!(
                "non-finite metric in phase {}",
                pm.name
            )));
        }
    }
    Ok(())
}

/// Render a routed multi-phase H-tree and its signoff report as a standalone SVG.
pub fn render_clock_tree_svg(
    tree: &RoutedClockTree,
    signoff: &ClockTreeSignoff,
    r: &Rules,
) -> Result<String, ClockTreeError> {
    validate_export_inputs(tree, signoff, r)?;
    let w_du = tree.width_du as f64;
    let h_du = tree.height_du as f64;
    let aspect = h_du / w_du;
    let target_w = (w_du * 0.04).clamp(MIN_PLOT_W, MAX_PLOT_W);
    let target_h = (target_w * aspect).clamp(MIN_PLOT_H, 760.0);
    let eff_scale = (target_w / w_du).min(target_h / h_du);
    let draw_w = w_du * eff_scale;
    let draw_h = h_du * eff_scale;
    let canvas_w = (draw_w + 2.0 * MARGIN_X).max(MIN_PLOT_W + 2.0 * MARGIN_X);
    let plot_x = (canvas_w - draw_w) * 0.5;
    let plot_y = HEADER_H + LEGEND_H;
    let canvas_h = plot_y + draw_h + FOOTER_H;
    let tr = Transform {
        ox: plot_x,
        oy: plot_y,
        plot_h: draw_h,
        scale: eff_scale,
    };

    let mut out = String::with_capacity(8192);
    let cw_s = fmt_px(canvas_w)?;
    let ch_s = fmt_px(canvas_h)?;
    let pass = signoff.is_pass();
    let _ = writeln!(
        out,
        "<svg xmlns=\"http://www.w3.org/2000/svg\" class=\"htree\" viewBox=\"0 0 {cw_s} {ch_s}\" width=\"{cw_s}\" height=\"{ch_s}\" role=\"img\" data-view=\"clock-htree\" data-name=\"{}\" data-family=\"{}\" data-phases=\"{}\" data-status=\"{}\" data-drc-violations=\"{}\" data-provenance=\"uncalibrated\" data-delay-model=\"{}\">",
        xml_escape(&tree.name),
        xml_escape(tree.family.as_str()),
        tree.phases.len(),
        signoff.status.as_str(),
        signoff.drc_violations.len(),
        xml_escape(signoff.delay_model)
    );
    let _ = writeln!(
        out,
        "<title>Adiabatic H-Tree Clock Network: {}</title>",
        xml_escape(&tree.name)
    );
    let _ = writeln!(
        out,
        "<desc>{} balanced H-tree over {}x{} macro grid ({:.2} um x {:.2} um, {} analytical Elmore pi-model, worst Elmore {:.3} ps, skew {:.3} ps, status {}).</desc>",
        xml_escape(tree.family.label()),
        tree.rows,
        tree.cols,
        signoff.width_nm * 1e-3,
        signoff.height_nm * 1e-3,
        xml_escape(signoff.provenance),
        signoff.worst_tau_elmore_s * 1e12,
        signoff.delta_tau_max_s * 1e12,
        signoff.status.as_str()
    );
    out.push_str("<style>\n");
    out.push_str(CSS);
    out.push_str("</style>\n");
    let _ = writeln!(
        out,
        "<rect class=\"bg\" x=\"0\" y=\"0\" width=\"{cw_s}\" height=\"{ch_s}\" rx=\"6\"/>"
    );
    let _ = writeln!(
        out,
        "<text class=\"title\" x=\"{}\" y=\"28\">{} Adiabatic H-Tree: {}</text>",
        fmt_px(MARGIN_X)?,
        xml_escape(tree.family.label()),
        xml_escape(&tree.name)
    );
    let sub = format!(
        "Grid {}x{} ({:.2} x {:.2} um) · τ_elmore={:.3} ps (limit {:.3} ps) · Δτ_max={:.4} ps (limit {:.3} ps) · t_ramp={:.2} ns",
        tree.rows,
        tree.cols,
        signoff.width_nm * 1e-3,
        signoff.height_nm * 1e-3,
        signoff.worst_tau_elmore_s * 1e12,
        signoff.max_elmore_s * 1e12,
        signoff.delta_tau_max_s * 1e12,
        signoff.max_skew_s * 1e12,
        signoff.t_ramp_s * 1e9,
    );
    let _ = writeln!(
        out,
        "<text class=\"sub\" x=\"{}\" y=\"50\">{}</text>",
        fmt_px(MARGIN_X)?,
        xml_escape(&sub)
    );
    let total_vias: usize = signoff.phases.iter().map(|p| p.via_count).sum();
    let wl_per_ph = signoff
        .phases
        .first()
        .map_or(0.0, |p| p.total_wirelength_um);
    let sub2 = format!(
        "Phases={} · WL/phase={:.3} um · Total V4 vias={} · Track pitch=({:.1}, {:.1}) nm · DRC violations={}",
        tree.phases.len(),
        wl_per_ph,
        total_vias,
        r.dbu.nm(tree.track_pitch_x_du),
        r.dbu.nm(tree.track_pitch_y_du),
        signoff.drc_violations.len()
    );
    let _ = writeln!(
        out,
        "<text class=\"sub\" x=\"{}\" y=\"70\">{}</text>",
        fmt_px(MARGIN_X)?,
        xml_escape(&sub2)
    );

    let badge_w = 216.0;
    let badge_x = canvas_w - MARGIN_X - badge_w;
    let (b_cls, t_cls, b_txt) = if pass {
        (
            "badge-ok",
            "badge-ok-txt",
            "SIGNOFF PASS · 0 DRC".to_string(),
        )
    } else {
        (
            "badge-err",
            "badge-err-txt",
            format!("SIGNOFF FAIL · {} ERR", signoff.failure_reasons.len()),
        )
    };
    let _ = writeln!(
        out,
        "<g class=\"signoff-badge\" data-status=\"{}\"><rect class=\"{b_cls}\" x=\"{}\" y=\"16\" width=\"{}\" height=\"28\" rx=\"14\"/><text class=\"{t_cls}\" x=\"{}\" y=\"34\" text-anchor=\"middle\">{}</text></g>",
        signoff.status.as_str(),
        fmt_px(badge_x)?,
        fmt_px(badge_w)?,
        fmt_px(badge_x + badge_w * 0.5)?,
        xml_escape(&b_txt)
    );
    let _ = writeln!(
        out,
        "<g class=\"provenance-banner\" data-provenance=\"uncalibrated\"><rect class=\"prov-bg\" x=\"{}\" y=\"82\" width=\"{}\" height=\"24\" rx=\"4\"/><text class=\"prov-txt\" x=\"{}\" y=\"98\">{}</text><text class=\"prov-note\" x=\"{}\" y=\"98\">Analytical Elmore pi-model (PDK nominal R_sq/C_per_um, not SPICE silicon)</text></g>",
        fmt_px(MARGIN_X)?,
        fmt_px(canvas_w - 2.0 * MARGIN_X)?,
        fmt_px(MARGIN_X + 10.0)?,
        xml_escape(signoff.provenance),
        fmt_px(MARGIN_X + 148.0)?
    );

    out.push_str("<g class=\"legend\">\n");
    let mut lx = MARGIN_X;
    let ly = HEADER_H + 14.0;
    for ph in &tree.phases {
        let color = PHASE_COLORS[ph.phase_index % PHASE_COLORS.len()];
        let _ = writeln!(
            out,
            "<rect x=\"{}\" y=\"{}\" width=\"12\" height=\"10\" rx=\"2\" fill=\"{color}\"/>",
            fmt_px(lx)?,
            fmt_px(ly - 8.0)?
        );
        let _ = writeln!(
            out,
            "<text x=\"{}\" y=\"{}\">{}</text>",
            fmt_px(lx + 16.0)?,
            fmt_px(ly + 1.0)?,
            xml_escape(&ph.name)
        );
        lx += 16.0 + ph.name.len() as f64 * 7.0 + 18.0;
    }
    let _ = writeln!(
        out,
        "<rect class=\"v4\" x=\"{}\" y=\"{}\" width=\"8\" height=\"8\"/><text x=\"{}\" y=\"{}\">V4 Via</text>",
        fmt_px(lx)?,
        fmt_px(ly - 7.0)?,
        fmt_px(lx + 12.0)?,
        fmt_px(ly + 1.0)?
    );
    out.push_str("</g>\n");

    let _ = writeln!(
        out,
        "<rect class=\"panel\" x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\"/>",
        fmt_px(plot_x)?,
        fmt_px(plot_y)?,
        fmt_px(draw_w)?,
        fmt_px(draw_h)?
    );
    out.push_str("<g class=\"macro-grid\">\n");
    for row in 0..tree.rows {
        for col in 0..tree.cols {
            let cell = Rect::new(
                col as i64 * tree.tile_width_du,
                row as i64 * tree.tile_height_du,
                (col + 1) as i64 * tree.tile_width_du,
                (row + 1) as i64 * tree.tile_height_du,
            );
            let (cx, cy, cw, ch) = tr.map_rect(&cell)?;
            let _ = writeln!(
                out,
                "<rect class=\"tile-cell\" data-row=\"{row}\" data-col=\"{col}\" x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\"/>",
                fmt_px(cx)?,
                fmt_px(cy)?,
                fmt_px(cw)?,
                fmt_px(ch)?
            );
            if cw >= 40.0 && ch >= 24.0 {
                let _ = writeln!(
                    out,
                    "<text class=\"tile-lbl\" x=\"{}\" y=\"{}\">r{row}c{col}</text>",
                    fmt_px(cx + 4.0)?,
                    fmt_px(cy + 12.0)?
                );
            }
        }
    }
    out.push_str("</g>\n");

    for ph in &tree.phases {
        let color = PHASE_COLORS[ph.phase_index % PHASE_COLORS.len()];
        let _ = writeln!(
            out,
            "<g class=\"phase-tree\" data-phase=\"{}\" data-phase-index=\"{}\">",
            xml_escape(&ph.name),
            ph.phase_index
        );
        for rc in &ph.m4_rects {
            let (x, y, w, h) = tr.map_rect(rc)?;
            let _ = writeln!(
                out,
                "<rect class=\"m4\" fill=\"{color}\" x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\"/>",
                fmt_px(x)?,
                fmt_px(y)?,
                fmt_px(w)?,
                fmt_px(h)?
            );
        }
        for rc in &ph.m5_rects {
            let (x, y, w, h) = tr.map_rect(rc)?;
            let _ = writeln!(
                out,
                "<rect class=\"m5\" fill=\"{color}\" x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\"/>",
                fmt_px(x)?,
                fmt_px(y)?,
                fmt_px(w)?,
                fmt_px(h)?
            );
        }
        for vc in &ph.v4_rects {
            let (x, y, w, h) = tr.map_rect(vc)?;
            let vw = w.max(3.0);
            let vh = h.max(3.0);
            let vx = x + (w - vw) * 0.5;
            let vy = y + (h - vh) * 0.5;
            let _ = writeln!(
                out,
                "<rect class=\"v4\" data-via=\"v4\" x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\"/>",
                fmt_px(vx)?,
                fmt_px(vy)?,
                fmt_px(vw)?,
                fmt_px(vh)?
            );
        }
        for leaf in &ph.leaves {
            let (lx_pt, ly_pt) = tr.map_pt(leaf.pos_du.0, leaf.pos_du.1)?;
            let _ = writeln!(
                out,
                "<circle class=\"leaf-dot\" fill=\"{color}\" data-leaf=\"r{}c{}\" cx=\"{}\" cy=\"{}\" r=\"2.4\"/>",
                leaf.row,
                leaf.col,
                fmt_px(lx_pt)?,
                fmt_px(ly_pt)?
            );
        }
        let (rx_pt, ry_pt) = tr.map_pt(ph.root_du.0, ph.root_du.1)?;
        let _ = writeln!(
            out,
            "<circle class=\"root-ring\" data-root=\"{}\" cx=\"{}\" cy=\"{}\" r=\"4.2\"/>",
            xml_escape(&ph.name),
            fmt_px(rx_pt)?,
            fmt_px(ry_pt)?
        );
        out.push_str("</g>\n");
    }

    let footer = format!(
        "{} · delay_model={} · schema_version={} · M4 horizontal / M5 vertical / V4 junctions · floorplan=[0, 0, {}, {}] du",
        signoff.provenance,
        signoff.delay_model,
        CLOCK_TREE_SCHEMA_VERSION,
        tree.width_du,
        tree.height_du
    );
    let _ = writeln!(
        out,
        "<text class=\"sub\" x=\"{}\" y=\"{}\">{}</text>",
        fmt_px(MARGIN_X)?,
        fmt_px(canvas_h - 14.0)?,
        xml_escape(&footer)
    );
    out.push_str("</svg>\n");
    Ok(out)
}
