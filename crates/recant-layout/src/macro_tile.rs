//! Multi-row 2LAL/S2LAL reversible macro tile assembly on ASAP7 CPP/row grids.
//!
//! Composes placed 2LAL/S2LAL standard cells ([`crate::generate_placed`] and
//! [`crate::stage_cell::generate`]) into deterministic multi-row macro tiles
//! with latch-up tap columns, unbroken filler alignment, continuous cross-row
//! `VDD`/`VSS` power rails, and an aligned 4-phase (`phi0`..`phi3`) `M4`/`M5`
//! resonant clock spine.

mod drc;
mod geom;
mod signoff;
mod spec;

use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};

use geom::{emit_filler_strip, emit_tap_column, translate_rect};
use recant_spice::asap7::Flavor;

use crate::drc_budget::{ParasiticModel, is_power_rail};
use crate::rules::{Layer, Rules};
use crate::shapes::{Label, Layout, Rect};
use crate::{Generated, gds};

pub use signoff::{
    DrcMarker, LayerWirelengthUm, MacroParasiticBudget, MacroParasiticSummary, MacroSignoffReport,
    signoff_macro_tile,
};
pub use spec::{MacroCellKind, MacroRowSpec, MacroTileBounds, MacroTileError, MacroTileSpec};

/// Default maximum macro rows permitted during assembly.
pub const DEFAULT_MAX_MACRO_ROWS: usize = 32;

/// Default maximum macro columns permitted during assembly.
pub const DEFAULT_MAX_MACRO_COLS: usize = 32;

/// Number of 2LAL clock spine phases (`phi0`..`phi3`).
pub const CLOCK_SPINE_PHASES: usize = 4;

/// Gate pitches reserved for the left latch-up tap column.
pub const TAP_COLUMN_CPPS: i64 = 3;

/// Gate pitches of filler inserted between adjacent 4-row dual-band stage cells
/// to preserve M2/V2/M3 inter-cell clearance (matching [`crate::slice::SPACER`]).
pub const STAGE_SPACER_CPPS: i64 = crate::slice::SPACER;

/// Gate pitches reserved for the right 4-phase `M5` clock spine channel.
pub const CLOCK_CHANNEL_CPPS: i64 = 5;

/// One placed cell instance inside an assembled macro tile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlacedMacroCell {
    /// Deterministic instance identifier (e.g. `r0_c1_inverter`).
    pub instance: String,
    /// Cell kind.
    pub kind: MacroCellKind,
    /// Underlying schematic cell name.
    pub cell_name: String,
    /// Zero-based macro row index.
    pub row: usize,
    /// Zero-based column index within the row.
    pub col: usize,
    /// Assigned 2LAL clock phase index (`0..4`).
    pub phase_index: usize,
    /// Placement bounding box in database units.
    pub bbox_du: Rect,
    /// Transistor count of this cell instance.
    pub transistor_count: usize,
}

/// Geometry of a horizontal filler or tap strip placed inside a macro tile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MacroRegionGeom {
    /// Region role (`"tapcell"`, `"filler"`, or `"clock_channel"`).
    pub role: &'static str,
    /// Zero-based macro row index.
    pub row: usize,
    /// Bounding box in database units.
    pub bbox_du: Rect,
}

/// Geometry of one cross-row vertical `M5` clock spine (`phi0`..`phi3`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClockSpineGeom {
    /// Phase index (`0..4`).
    pub phase_index: usize,
    /// Canonical net name (`phi0`..`phi3`).
    pub name: String,
    /// Spine `M5` rectangle in database units.
    pub spine_du: Rect,
    /// Per-row horizontal `M4` clock branch rectangles in database units.
    pub branches_du: Vec<Rect>,
    /// `V4` via rectangles joining each `M4` branch to the `M5` spine.
    pub vias_du: Vec<Rect>,
}

/// Geometry of one tile-wide horizontal `M1` power rail (`vss` or `vdd`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PowerRailGeom {
    /// Power rail net name (`"vss"` or `"vdd"`).
    pub net: &'static str,
    /// Centre y coordinate in database units.
    pub y_du: i64,
    /// Drawn `M1` rail rectangle in database units.
    pub rect_du: Rect,
}

/// A fully assembled deterministic multi-row 2LAL/S2LAL reversible macro tile.
#[derive(Debug, Clone)]
pub struct AssembledMacroTile {
    /// Top-level macro tile name.
    pub name: String,
    /// Transistor VT flavor.
    pub flavor: Flavor,
    /// Number of stacked macro rows.
    pub macro_rows: usize,
    /// Maximum column count across macro rows.
    pub max_cols: usize,
    /// Total height in ASAP7 standard-cell rows.
    pub total_std_rows: i64,
    /// Flat merged GDS-ready layout of the entire macro tile.
    pub layout: Layout,
    /// Placed standard-cell instances in deterministic row-major order.
    pub placements: Vec<PlacedMacroCell>,
    /// Tapcell, row-padding filler, and clock-channel regions.
    pub regions: Vec<MacroRegionGeom>,
    /// Continuous cross-row `VDD`/`VSS` power rails, bottom to top.
    pub power_rails: Vec<PowerRailGeom>,
    /// Aligned 4-phase (`phi0`..`phi3`) `M4`/`M5`/`V4` clock spines.
    pub clock_spines: Vec<ClockSpineGeom>,
    pub(crate) library: BTreeMap<MacroCellKind, Generated>,
}

impl AssembledMacroTile {
    /// Export the assembled macro tile as a valid GDSII binary stream.
    pub fn gds(&self, r: &Rules) -> Vec<u8> {
        gds::write(&self.layout, r.dbu)
    }

    /// Run full physical DRC and wirelength/RC parasitic signoff on this tile.
    pub fn signoff(
        &self,
        r: &Rules,
        model: &ParasiticModel,
        budget: &MacroParasiticBudget,
    ) -> MacroSignoffReport {
        signoff_macro_tile(self, r, model, budget)
    }

    /// Total transistor count summed across all placed cell instances.
    pub fn total_transistors(&self) -> usize {
        self.placements.iter().map(|p| p.transistor_count).sum()
    }
}

/// Assemble a deterministic multi-row 2LAL/S2LAL macro tile under PDK rules `r`.
pub fn assemble_macro_tile(
    spec: &MacroTileSpec,
    r: &Rules,
) -> Result<AssembledMacroTile, MacroTileError> {
    spec.validate(r)?;
    let mut library: BTreeMap<MacroCellKind, Generated> = BTreeMap::new();
    for row in &spec.rows {
        for &kind in &row.cells {
            if let Entry::Vacant(entry) = library.entry(kind) {
                let cell_gen = kind
                    .generate(r, spec.flavor)
                    .map_err(|detail| MacroTileError::CellGeneration { kind, detail })?;
                entry.insert(cell_gen);
            }
        }
    }
    let tap_w = TAP_COLUMN_CPPS * r.cpp;
    let clk_w = CLOCK_CHANNEL_CPPS * r.cpp;
    let stage_gap = |row: &MacroRowSpec| -> i64 {
        if row.cells[0].band_rows() >= 4 {
            STAGE_SPACER_CPPS * r.cpp
        } else {
            0
        }
    };
    let row_widths: Vec<i64> = spec
        .rows
        .iter()
        .map(|row| {
            let cells_w: i64 = row.cells.iter().map(|k| library[k].layout.width).sum();
            let gaps_w = stage_gap(row) * row.cells.len().saturating_sub(1) as i64;
            cells_w + gaps_w
        })
        .collect();
    let core_w = row_widths.iter().copied().max().unwrap_or(0);
    let tile_w = tap_w + core_w + clk_w;
    let row_heights: Vec<i64> = spec
        .rows
        .iter()
        .map(|row| library[&row.cells[0]].layout.height)
        .collect();
    let tile_h: i64 = row_heights.iter().sum();
    let total_std_rows: i64 = spec.rows.iter().map(|row| row.cells[0].band_rows()).sum();
    let max_cols = spec
        .rows
        .iter()
        .map(|row| row.cells.len())
        .max()
        .unwrap_or(0);

    let l = &r.layers;
    let mut rects: Vec<(Layer, Rect)> = Vec::new();
    let mut labels: Vec<Label> = Vec::new();
    let mut placements: Vec<PlacedMacroCell> = Vec::new();
    let mut regions: Vec<MacroRegionGeom> = Vec::new();
    let mut rail_map: BTreeMap<i64, &'static str> = BTreeMap::new();
    let mut seen_tap_v0: BTreeSet<(i64, i64)> = BTreeSet::new();
    let mut row_origins_y: Vec<i64> = Vec::with_capacity(spec.rows.len());

    rects.push((l.boundary, Rect::new(0, 0, tile_w, tile_h)));
    let mut y_fin = r.fin_y0;
    while y_fin + r.fin_w <= tile_h {
        rects.push((l.fin, Rect::new(0, y_fin, tile_w, y_fin + r.fin_w)));
        y_fin += r.fin_pitch;
    }

    let mut cur_y = 0_i64;
    for (row_idx, row) in spec.rows.iter().enumerate() {
        row_origins_y.push(cur_y);
        let row_h = row_heights[row_idx];
        let row_tpl = library[&row.cells[0]].template(r);
        for (ry, net) in row_tpl.rails() {
            rail_map.insert(cur_y + ry, net);
        }
        emit_tap_column(
            r,
            &row_tpl,
            spec.flavor,
            0,
            cur_y,
            &mut seen_tap_v0,
            &mut rects,
        );
        regions.push(MacroRegionGeom {
            role: "tapcell",
            row: row_idx,
            bbox_du: Rect::new(0, cur_y, tap_w, cur_y + row_h),
        });

        let mut cur_x = tap_w;
        let gap_w = stage_gap(row);
        for (col_idx, &kind) in row.cells.iter().enumerate() {
            if col_idx > 0 && gap_w > 0 {
                emit_filler_strip(r, &row_tpl, spec.flavor, cur_x, cur_y, gap_w, &mut rects);
                regions.push(MacroRegionGeom {
                    role: "filler",
                    row: row_idx,
                    bbox_du: Rect::new(cur_x, cur_y, cur_x + gap_w, cur_y + row_h),
                });
                cur_x += gap_w;
            }
            let cell = &library[&kind];
            let cw = cell.layout.width;
            for &(layer, rect) in &cell.layout.rects {
                if layer == l.boundary || layer == l.fin {
                    continue;
                }
                if layer == l.m1 && is_power_rail(&cell.layout, &rect) {
                    continue;
                }
                rects.push((layer, translate_rect(&rect, cur_x, cur_y)));
            }
            for lbl in &cell.layout.labels {
                if lbl.layer == l.m1_pin {
                    continue;
                }
                labels.push(Label {
                    layer: lbl.layer,
                    x: lbl.x + cur_x,
                    y: lbl.y + cur_y,
                    text: format!("r{row_idx}c{col_idx}_{}", lbl.text),
                });
            }
            placements.push(PlacedMacroCell {
                instance: format!("r{row_idx}_c{col_idx}_{}", kind.as_str()),
                kind,
                cell_name: cell.schematic.name.clone(),
                row: row_idx,
                col: col_idx,
                phase_index: (row_idx + col_idx) % CLOCK_SPINE_PHASES,
                bbox_du: Rect::new(cur_x, cur_y, cur_x + cw, cur_y + row_h),
                transistor_count: cell.schematic.fets.len(),
            });
            cur_x += cw;
        }
        let filler_w = (tap_w + core_w) - cur_x;
        if filler_w > 0 {
            emit_filler_strip(r, &row_tpl, spec.flavor, cur_x, cur_y, filler_w, &mut rects);
            regions.push(MacroRegionGeom {
                role: "filler",
                row: row_idx,
                bbox_du: Rect::new(cur_x, cur_y, cur_x + filler_w, cur_y + row_h),
            });
        }
        emit_filler_strip(
            r,
            &row_tpl,
            spec.flavor,
            tap_w + core_w,
            cur_y,
            clk_w,
            &mut rects,
        );
        regions.push(MacroRegionGeom {
            role: "clock_channel",
            row: row_idx,
            bbox_du: Rect::new(tap_w + core_w, cur_y, tile_w, cur_y + row_h),
        });
        cur_y += row_h;
    }

    let mut power_rails = Vec::with_capacity(rail_map.len());
    for (y_rail, net) in rail_map {
        let rect = Rect::new(0, y_rail - r.rail_w / 2, tile_w, y_rail + r.rail_w / 2);
        rects.push((l.m1, rect));
        labels.push(Label {
            layer: l.m1_pin,
            x: tile_w / 2,
            y: y_rail,
            text: net.to_string(),
        });
        power_rails.push(PowerRailGeom {
            net,
            y_du: y_rail,
            rect_du: rect,
        });
    }

    let spine_margin = (clk_w - (CLOCK_SPINE_PHASES as i64 - 1) * r.m5_pitch) / 2;
    let spine_x0 = tap_w + core_w + spine_margin;
    let v4_reach = r.v4_w / 2 + r.v4_m4_end;
    let mut clock_spines = Vec::with_capacity(CLOCK_SPINE_PHASES);
    for p in 0..CLOCK_SPINE_PHASES {
        let name = format!("phi{p}");
        let sx = spine_x0 + p as i64 * r.m5_pitch;
        let spine_rect = Rect::new(sx - r.m5_w / 2, 0, sx + r.m5_w / 2, tile_h);
        rects.push((l.m5, spine_rect));
        labels.push(Label {
            layer: l.m5_pin,
            x: sx,
            y: (tile_h - r.m5_w).max(0),
            text: name.clone(),
        });
        let mut branches_du = Vec::with_capacity(spec.rows.len());
        let mut vias_du = Vec::with_capacity(spec.rows.len());
        for (row_idx, &ry0) in row_origins_y.iter().enumerate() {
            let ty = ry0 + r.m4_pitch / 2 + (p as i64 + 1) * r.m4_pitch;
            let m4_rect = Rect::new(tap_w, ty - r.m4_w / 2, sx + v4_reach, ty + r.m4_w / 2);
            let v4_rect = Rect::square(sx, ty, r.v4_w);
            rects.push((l.m4, m4_rect));
            rects.push((l.v4, v4_rect));
            labels.push(Label {
                layer: l.m4_pin,
                x: tap_w + core_w / 2,
                y: ty,
                text: format!("{name}_r{row_idx}"),
            });
            branches_du.push(m4_rect);
            vias_du.push(v4_rect);
        }
        clock_spines.push(ClockSpineGeom {
            phase_index: p,
            name,
            spine_du: spine_rect,
            branches_du,
            vias_du,
        });
    }

    let layout = Layout {
        name: spec.name.clone(),
        rects,
        labels,
        width: tile_w,
        height: tile_h,
    };

    Ok(AssembledMacroTile {
        name: spec.name.clone(),
        flavor: spec.flavor,
        macro_rows: spec.rows.len(),
        max_cols,
        total_std_rows,
        layout,
        placements,
        regions,
        power_rails,
        clock_spines,
        library,
    })
}

#[cfg(test)]
#[path = "macro_tile_tests.rs"]
mod tests;
