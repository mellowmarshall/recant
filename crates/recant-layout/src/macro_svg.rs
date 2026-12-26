//! Deterministic standalone layer-colored SVG and JSON renderer for assembled
//! multi-row 2LAL/S2LAL reversible macro tiles.

mod json;
mod style;

use std::fmt::Write;

use style::{CSS, draw_legend, layer_order};

use crate::drc_budget::is_power_rail;
use crate::macro_tile::{AssembledMacroTile, MacroSignoffReport};
use crate::rules::Rules;
use crate::shapes::Rect;

pub use json::{MACRO_TILE_JSON_SCHEMA, MacroExportBundle, render_macro_bundle, render_macro_json};

/// Maximum layout rectangles accepted by [`render_macro_svg`] before failing closed.
pub const MAX_SVG_RECTS: usize = 100_000;

/// Maximum pin labels accepted by [`render_macro_svg`] before failing closed.
pub const MAX_SVG_LABELS: usize = 20_000;

/// Maximum DRC markers accepted by [`render_macro_svg`] before failing closed.
pub const MAX_SVG_DRC_MARKERS: usize = 2_048;

const HEADER_H: f64 = 104.0;
const LEGEND_H: f64 = 36.0;
const FOOTER_H: f64 = 48.0;
pub(super) const MARGIN_X: f64 = 36.0;
const MIN_PLOT_W: f64 = 840.0;
const MAX_PLOT_W: f64 = 1280.0;
const MIN_PLOT_H: f64 = 240.0;

pub(crate) fn xml_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

pub(super) fn fmt_px(v: f64) -> Result<String, String> {
    if !v.is_finite() {
        return Err(format!("non-finite SVG coordinate {v}"));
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
    fn map_rect(&self, rect: &Rect) -> Result<(f64, f64, f64, f64), String> {
        let x = self.ox + rect.x0 as f64 * self.scale;
        let y = self.oy + self.plot_h - rect.y1 as f64 * self.scale;
        let w = (rect.w().max(0) as f64 * self.scale).max(0.6);
        let h = (rect.h().max(0) as f64 * self.scale).max(0.6);
        if !(x.is_finite() && y.is_finite() && w.is_finite() && h.is_finite()) {
            return Err("non-finite mapped layout rectangle".to_string());
        }
        Ok((x, y, w, h))
    }

    fn map_pt(&self, x_du: i64, y_du: i64) -> Result<(f64, f64), String> {
        let x = self.ox + x_du as f64 * self.scale;
        let y = self.oy + self.plot_h - y_du as f64 * self.scale;
        if !(x.is_finite() && y.is_finite()) {
            return Err("non-finite mapped layout point".to_string());
        }
        Ok((x, y))
    }
}

pub(super) fn validate_render_inputs(
    tile: &AssembledMacroTile,
    signoff: &MacroSignoffReport,
    r: &Rules,
) -> Result<(), String> {
    if tile.layout.width <= 0 || tile.layout.height <= 0 || r.dbu.num <= 0 || r.dbu.den <= 0 {
        return Err(format!(
            "macro tile '{}' must have positive dimensions ({}x{}) and positive dbu",
            tile.name, tile.layout.width, tile.layout.height
        ));
    }
    if tile.layout.rects.len() > MAX_SVG_RECTS {
        return Err(format!(
            "macro tile rect count {} exceeds limit {MAX_SVG_RECTS}",
            tile.layout.rects.len()
        ));
    }
    if tile.layout.labels.len() > MAX_SVG_LABELS {
        return Err(format!(
            "macro tile label count {} exceeds limit {MAX_SVG_LABELS}",
            tile.layout.labels.len()
        ));
    }
    if signoff.markers.len() > MAX_SVG_DRC_MARKERS {
        return Err(format!(
            "DRC marker count {} exceeds limit {MAX_SVG_DRC_MARKERS}",
            signoff.markers.len()
        ));
    }
    let p = &signoff.parasitics;
    let metrics = [
        p.width_nm,
        p.height_nm,
        p.area_um2,
        p.gate_cap_ff,
        p.metal_cap_ff,
        p.total_cap_ff,
        p.total_resistance_ohm,
        p.clock_spine_cap_ff,
        p.clock_spine_r_ohm,
        p.clock_spine_rc_ps,
        p.wirelength_um.total_signal_and_clock(),
        r.dbu.nm(tile.layout.width),
        r.dbu.nm(tile.layout.height),
    ];
    if metrics.iter().any(|v| !v.is_finite()) {
        return Err("non-finite parasitic or geometry metric in macro signoff".to_string());
    }
    Ok(())
}

/// Render an assembled macro tile and its physical signoff report as a
/// deterministic, standalone, layer-colored SVG document.
pub fn render_macro_svg(
    tile: &AssembledMacroTile,
    signoff: &MacroSignoffReport,
    r: &Rules,
) -> Result<String, String> {
    validate_render_inputs(tile, signoff, r)?;
    let w_du = tile.layout.width as f64;
    let h_du = tile.layout.height as f64;
    let aspect = h_du / w_du;
    let plot_w = (w_du * 0.14).clamp(MIN_PLOT_W, MAX_PLOT_W);
    let scale = plot_w / w_du;
    let plot_h = (plot_w * aspect).max(MIN_PLOT_H);
    let eff_scale = (plot_h / h_du).min(scale);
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

    let p = &signoff.parasitics;
    let clean = signoff.is_clean();
    let v_count = signoff.violations.len();
    let mut out = String::with_capacity(4096 + tile.layout.rects.len() * 64);
    let cw_s = fmt_px(canvas_w)?;
    let ch_s = fmt_px(canvas_h)?;
    let _ = writeln!(
        out,
        "<svg xmlns=\"http://www.w3.org/2000/svg\" class=\"macro\" viewBox=\"0 0 {cw_s} {ch_s}\" width=\"{cw_s}\" height=\"{ch_s}\" role=\"img\" data-view=\"macro-tile\" data-tile=\"{}\" data-cells=\"{}\" data-drc-violations=\"{v_count}\" data-drc-clean=\"{clean}\">",
        xml_escape(&tile.name),
        p.cell_count
    );
    let _ = writeln!(
        out,
        "<title>2LAL/S2LAL Macro Tile: {}</title>",
        xml_escape(&tile.name)
    );
    let _ = writeln!(
        out,
        "<desc>ASAP7 multi-row reversible macro tile layout ({:.1} nm x {:.1} nm, {} cells, {} FETs, {} DRC violations).</desc>",
        p.width_nm, p.height_nm, p.cell_count, p.transistor_count, v_count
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
        "<text class=\"title\" x=\"{}\" y=\"28\">Reversible 2LAL/S2LAL Macro Tile: {}</text>",
        fmt_px(MARGIN_X)?,
        xml_escape(&tile.name)
    );
    let subtitle = format!(
        "{:.1} nm x {:.1} nm ({:.3} um^2) · {} rows x {} cols ({} cells, {} FETs) · WL {:.2} um · Ctot {:.2} fF · Clk RC {:.3} ps",
        p.width_nm,
        p.height_nm,
        p.area_um2,
        tile.macro_rows,
        tile.max_cols,
        p.cell_count,
        p.transistor_count,
        p.wirelength_um.total_signal_and_clock(),
        p.total_cap_ff,
        p.clock_spine_rc_ps,
    );
    let _ = writeln!(
        out,
        "<text class=\"sub\" x=\"{}\" y=\"50\">{}</text>",
        fmt_px(MARGIN_X)?,
        xml_escape(&subtitle)
    );

    let badge_w = 210.0;
    let badge_x = canvas_w - MARGIN_X - badge_w;
    let (b_cls, t_cls, b_txt) = if clean {
        (
            "badge-ok",
            "badge-ok-txt",
            "DRC PASS · 0 VIOLATIONS".to_string(),
        )
    } else {
        (
            "badge-err",
            "badge-err-txt",
            format!("DRC FAIL · {v_count} VIOLATIONS"),
        )
    };
    let _ = writeln!(
        out,
        "<g class=\"drc-badge\" data-status=\"{}\"><rect class=\"{b_cls}\" x=\"{}\" y=\"16\" width=\"{}\" height=\"28\" rx=\"14\"/><text class=\"{t_cls}\" x=\"{}\" y=\"34\" text-anchor=\"middle\">{}</text></g>",
        if clean { "pass" } else { "fail" },
        fmt_px(badge_x)?,
        fmt_px(badge_w)?,
        fmt_px(badge_x + badge_w * 0.5)?,
        xml_escape(&b_txt)
    );

    let parasitic_line = format!(
        "Cgate {:.2} fF · Cmetal {:.2} fF · Rtot {:.1} ohm · Vias V0={} V1={} V2={} V4={} · 4-phase spine phi0..phi3",
        p.gate_cap_ff,
        p.metal_cap_ff,
        p.total_resistance_ohm,
        p.base_vias.v0,
        p.base_vias.v1,
        p.base_vias.v2,
        p.v4_count,
    );
    let _ = writeln!(
        out,
        "<text class=\"sub\" x=\"{}\" y=\"70\">{}</text>",
        fmt_px(MARGIN_X)?,
        xml_escape(&parasitic_line)
    );
    draw_legend(&mut out, HEADER_H + 14.0)?;

    let _ = writeln!(
        out,
        "<rect class=\"panel\" x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\"/>",
        fmt_px(plot_x)?,
        fmt_px(plot_y)?,
        fmt_px(draw_w)?,
        fmt_px(draw_h)?
    );

    out.push_str("<g class=\"regions\">\n");
    for reg in &tile.regions {
        let (x, y, w, h) = tr.map_rect(&reg.bbox_du)?;
        let cls = if reg.role == "tapcell" {
            "region-tap"
        } else {
            "region-fill"
        };
        let _ = writeln!(
            out,
            "<rect class=\"{cls}\" data-region=\"{}\" data-row=\"{}\" x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\"/>",
            xml_escape(reg.role),
            reg.row,
            fmt_px(x)?,
            fmt_px(y)?,
            fmt_px(w)?,
            fmt_px(h)?
        );
    }
    out.push_str("</g>\n");

    let l = &r.layers;
    for (layer, name, default_cls) in layer_order(r) {
        let _ = writeln!(out, "<g class=\"layer-{name}\" data-layer=\"{name}\">");
        for rect in tile.layout.on(layer) {
            let (x, y, w, h) = tr.map_rect(rect)?;
            let cls = if layer == l.m1 && is_power_rail(&tile.layout, rect) {
                "l-pwr"
            } else {
                default_cls
            };
            let _ = writeln!(
                out,
                "<rect class=\"{cls}\" x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\"/>",
                fmt_px(x)?,
                fmt_px(y)?,
                fmt_px(w)?,
                fmt_px(h)?
            );
        }
        out.push_str("</g>\n");
    }

    out.push_str("<g class=\"layer-v2v4\" data-layer=\"vias_upper\">\n");
    for via_layer in [l.v2, l.v3, l.v4] {
        for rect in tile.layout.on(via_layer) {
            let (x, y, w, h) = tr.map_rect(rect)?;
            let _ = writeln!(
                out,
                "<rect class=\"l-via\" x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\"/>",
                fmt_px(x)?,
                fmt_px(y)?,
                fmt_px(w)?,
                fmt_px(h)?
            );
        }
    }
    out.push_str("</g>\n");

    out.push_str("<g class=\"cell-outlines\">\n");
    for cell in &tile.placements {
        let (x, y, w, h) = tr.map_rect(&cell.bbox_du)?;
        let _ = writeln!(
            out,
            "<rect class=\"cell-box\" data-instance=\"{}\" data-kind=\"{}\" data-phase=\"phi{}\" x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\"/>",
            xml_escape(&cell.instance),
            xml_escape(cell.kind.as_str()),
            cell.phase_index,
            fmt_px(x)?,
            fmt_px(y)?,
            fmt_px(w)?,
            fmt_px(h)?
        );
        let lbl = format!("{} (φ{})", cell.kind.short_label(), cell.phase_index);
        let _ = writeln!(
            out,
            "<text class=\"cell-lbl\" x=\"{}\" y=\"{}\" text-anchor=\"middle\">{}</text>",
            fmt_px(x + w * 0.5)?,
            fmt_px(y + 13.0)?,
            xml_escape(&lbl)
        );
    }
    out.push_str("</g>\n");

    out.push_str("<g class=\"port-labels\">\n");
    for rail in &tile.power_rails {
        let (_, py) = tr.map_pt(0, rail.y_du)?;
        let _ = writeln!(
            out,
            "<text class=\"pin-lbl\" data-port=\"{}\" x=\"{}\" y=\"{}\" text-anchor=\"end\">{}</text>",
            xml_escape(rail.net),
            fmt_px(plot_x - 4.0)?,
            fmt_px(py + 3.0)?,
            xml_escape(&rail.net.to_ascii_uppercase())
        );
    }
    for spine in &tile.clock_spines {
        let sx = (spine.spine_du.x0 + spine.spine_du.x1) / 2;
        let (px, _) = tr.map_pt(sx, tile.layout.height)?;
        let _ = writeln!(
            out,
            "<text class=\"clk-lbl\" data-port=\"{}\" x=\"{}\" y=\"{}\" text-anchor=\"middle\">{}</text>",
            xml_escape(&spine.name),
            fmt_px(px)?,
            fmt_px(plot_y - 4.0)?,
            xml_escape(&spine.name)
        );
    }
    for lbl in &tile.layout.labels {
        if lbl.layer != l.m2_pin {
            continue;
        }
        let (px, py) = tr.map_pt(lbl.x, lbl.y)?;
        let _ = writeln!(
            out,
            "<g class=\"signal-pin\" data-port=\"{}\"><circle class=\"l-via\" cx=\"{}\" cy=\"{}\" r=\"1.8\"/><title>{}</title></g>",
            xml_escape(&lbl.text),
            fmt_px(px)?,
            fmt_px(py)?,
            xml_escape(&lbl.text)
        );
    }
    out.push_str("</g>\n");

    out.push_str("<g class=\"drc-markers\">\n");
    for (idx, m) in signoff.markers.iter().enumerate() {
        let (mx, my) = tr.map_pt(m.x_du, m.y_du)?;
        let tip = format!("{}: {}", m.rule, m.detail);
        let _ = writeln!(
            out,
            "<g class=\"drc-marker\" data-index=\"{idx}\" data-rule=\"{}\"><circle class=\"drc-ring\" cx=\"{}\" cy=\"{}\" r=\"7.5\"/><line class=\"drc-x\" x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\"/><line class=\"drc-x\" x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\"/><title>{}</title></g>",
            xml_escape(&m.rule),
            fmt_px(mx)?,
            fmt_px(my)?,
            fmt_px(mx - 4.5)?,
            fmt_px(my - 4.5)?,
            fmt_px(mx + 4.5)?,
            fmt_px(my + 4.5)?,
            fmt_px(mx + 4.5)?,
            fmt_px(my - 4.5)?,
            fmt_px(mx - 4.5)?,
            fmt_px(my + 4.5)?,
            xml_escape(&tip)
        );
    }
    out.push_str("</g>\n");

    let footer = format!(
        "bbox_du=[0, 0, {}, {}] · dbu={}/{} nm · flavor={} · clock_spines=phi0..phi3",
        tile.layout.width,
        tile.layout.height,
        r.dbu.num,
        r.dbu.den,
        tile.flavor.suffix()
    );
    let _ = writeln!(
        out,
        "<text class=\"sub\" x=\"{}\" y=\"{}\">{}</text>",
        fmt_px(MARGIN_X)?,
        fmt_px(canvas_h - 16.0)?,
        xml_escape(&footer)
    );
    out.push_str("</svg>\n");
    Ok(out)
}

#[cfg(test)]
#[path = "macro_svg_tests.rs"]
mod tests;
