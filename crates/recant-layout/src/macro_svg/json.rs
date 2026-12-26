//! Deterministic RFC 8259 JSON summary exporter for assembled 2LAL/S2LAL
//! reversible macro tiles and their physical signoff reports.

use std::fmt::Write;

use super::{render_macro_svg, validate_render_inputs};
use crate::macro_tile::{AssembledMacroTile, MacroSignoffReport};
use crate::rules::Rules;

/// Canonical JSON schema version for macro tile summaries.
pub const MACRO_TILE_JSON_SCHEMA: &str = "recant.layout.macro_tile.v1";

/// Combined GDS, standalone SVG, and JSON export bundle for a macro tile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MacroExportBundle {
    /// GDSII binary stream bytes.
    pub gds: Vec<u8>,
    /// Standalone layer-colored SVG document.
    pub svg: String,
    /// Deterministic RFC 8259 JSON tile summary.
    pub json: String,
}

fn push_json_str(out: &mut String, s: &str) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '<' => out.push_str("\\u003c"),
            '>' => out.push_str("\\u003e"),
            '&' => out.push_str("\\u0026"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

fn push_json_f64(out: &mut String, v: f64) -> Result<(), String> {
    if !v.is_finite() {
        return Err(format!("non-finite numeric field in macro JSON: {v}"));
    }
    if v.abs() < 5e-10 {
        out.push_str("0.0");
    } else {
        let _ = write!(out, "{v:.6}");
    }
    Ok(())
}

/// Serialize `tile` and `signoff` to deterministic machine-readable RFC 8259 JSON.
pub fn render_macro_json(
    tile: &AssembledMacroTile,
    signoff: &MacroSignoffReport,
    r: &Rules,
) -> Result<String, String> {
    validate_render_inputs(tile, signoff, r)?;
    let p = &signoff.parasitics;
    let wl = &p.wirelength_um;
    let mut out = String::with_capacity(2048 + tile.placements.len() * 180);
    out.push_str("{\"schema\":");
    push_json_str(&mut out, MACRO_TILE_JSON_SCHEMA);
    out.push_str(",\"name\":");
    push_json_str(&mut out, &tile.name);
    out.push_str(",\"flavor\":");
    push_json_str(&mut out, tile.flavor.suffix());
    out.push_str(",\"width_nm\":");
    push_json_f64(&mut out, p.width_nm)?;
    out.push_str(",\"height_nm\":");
    push_json_f64(&mut out, p.height_nm)?;
    out.push_str(",\"area_um2\":");
    push_json_f64(&mut out, p.area_um2)?;
    let _ = write!(
        out,
        ",\"macro_rows\":{},\"max_cols\":{},\"total_std_rows\":{},\"cell_count\":{},\"transistor_count\":{},\"drc_violation_count\":{},\"drc_clean\":{}",
        tile.macro_rows,
        tile.max_cols,
        tile.total_std_rows,
        p.cell_count,
        p.transistor_count,
        signoff.violations.len(),
        signoff.is_clean()
    );
    let b = signoff.bbox_du;
    let _ = write!(
        out,
        ",\"bbox_du\":{{\"x0\":{},\"y0\":{},\"x1\":{},\"y1\":{}}},\"bbox_nm\":{{\"x0\":",
        b.x0, b.y0, b.x1, b.y1
    );
    push_json_f64(&mut out, r.dbu.nm(b.x0))?;
    out.push_str(",\"y0\":");
    push_json_f64(&mut out, r.dbu.nm(b.y0))?;
    out.push_str(",\"x1\":");
    push_json_f64(&mut out, r.dbu.nm(b.x1))?;
    out.push_str(",\"y1\":");
    push_json_f64(&mut out, r.dbu.nm(b.y1))?;
    out.push_str("},\"parasitic_summary\":{\"wirelength_um\":{\"lig\":");
    push_json_f64(&mut out, wl.lig)?;
    out.push_str(",\"lisd\":");
    push_json_f64(&mut out, wl.lisd)?;
    out.push_str(",\"m1_signal\":");
    push_json_f64(&mut out, wl.m1_signal)?;
    out.push_str(",\"m1_power\":");
    push_json_f64(&mut out, wl.m1_power)?;
    out.push_str(",\"m2\":");
    push_json_f64(&mut out, wl.m2)?;
    out.push_str(",\"m3\":");
    push_json_f64(&mut out, wl.m3)?;
    out.push_str(",\"m4\":");
    push_json_f64(&mut out, wl.m4)?;
    out.push_str(",\"m5\":");
    push_json_f64(&mut out, wl.m5)?;
    out.push_str(",\"total_signal_and_clock\":");
    push_json_f64(&mut out, wl.total_signal_and_clock())?;
    out.push_str("},\"gate_cap_ff\":");
    push_json_f64(&mut out, p.gate_cap_ff)?;
    out.push_str(",\"metal_cap_ff\":");
    push_json_f64(&mut out, p.metal_cap_ff)?;
    out.push_str(",\"total_cap_ff\":");
    push_json_f64(&mut out, p.total_cap_ff)?;
    out.push_str(",\"total_resistance_ohm\":");
    push_json_f64(&mut out, p.total_resistance_ohm)?;
    out.push_str(",\"clock_spine_cap_ff\":");
    push_json_f64(&mut out, p.clock_spine_cap_ff)?;
    out.push_str(",\"clock_spine_r_ohm\":");
    push_json_f64(&mut out, p.clock_spine_r_ohm)?;
    out.push_str(",\"clock_spine_rc_ps\":");
    push_json_f64(&mut out, p.clock_spine_rc_ps)?;
    let _ = write!(
        out,
        ",\"vias\":{{\"v0\":{},\"v1\":{},\"v2\":{},\"v3\":{},\"v4\":{}}}}}",
        p.base_vias.v0, p.base_vias.v1, p.base_vias.v2, p.v3_count, p.v4_count
    );

    out.push_str(",\"cells\":[");
    for (i, c) in tile.placements.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str("{\"instance\":");
        push_json_str(&mut out, &c.instance);
        out.push_str(",\"kind\":");
        push_json_str(&mut out, c.kind.as_str());
        out.push_str(",\"cell_name\":");
        push_json_str(&mut out, &c.cell_name);
        let _ = write!(
            out,
            ",\"row\":{},\"col\":{},\"phase_index\":{},\"transistor_count\":{},\"x_nm\":",
            c.row, c.col, c.phase_index, c.transistor_count
        );
        push_json_f64(&mut out, r.dbu.nm(c.bbox_du.x0))?;
        out.push_str(",\"y_nm\":");
        push_json_f64(&mut out, r.dbu.nm(c.bbox_du.y0))?;
        out.push_str(",\"width_nm\":");
        push_json_f64(&mut out, r.dbu.nm(c.bbox_du.w()))?;
        out.push_str(",\"height_nm\":");
        push_json_f64(&mut out, r.dbu.nm(c.bbox_du.h()))?;
        out.push('}');
    }
    out.push_str("],\"power_rails\":[");
    for (i, pr) in tile.power_rails.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str("{\"net\":");
        push_json_str(&mut out, pr.net);
        out.push_str(",\"y_nm\":");
        push_json_f64(&mut out, r.dbu.nm(pr.y_du))?;
        out.push('}');
    }
    out.push_str("],\"clock_spines\":[");
    for (i, cs) in tile.clock_spines.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str("{\"name\":");
        push_json_str(&mut out, &cs.name);
        let _ = write!(
            out,
            ",\"phase_index\":{},\"branch_count\":{},\"x_nm\":",
            cs.phase_index,
            cs.branches_du.len()
        );
        push_json_f64(&mut out, r.dbu.nm((cs.spine_du.x0 + cs.spine_du.x1) / 2))?;
        out.push('}');
    }
    out.push_str("],\"drc_violations\":[");
    for (i, v) in signoff.violations.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str("{\"kind\":");
        push_json_str(&mut out, &format!("{:?}", v.kind));
        out.push_str(",\"rule\":");
        push_json_str(&mut out, &v.rule);
        out.push_str(",\"detail\":");
        push_json_str(&mut out, &v.detail);
        out.push('}');
    }
    out.push_str("]}");
    Ok(out)
}

/// Export GDSII bytes, standalone SVG, and JSON summary for `tile` in one call.
pub fn render_macro_bundle(
    tile: &AssembledMacroTile,
    signoff: &MacroSignoffReport,
    r: &Rules,
) -> Result<MacroExportBundle, String> {
    let svg = render_macro_svg(tile, signoff, r)?;
    let json = render_macro_json(tile, signoff, r)?;
    let gds = tile.gds(r);
    Ok(MacroExportBundle { gds, svg, json })
}
