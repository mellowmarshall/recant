//! Upper-metal geometry types, track-pitch derivation, and floorplan clearance checks.

use super::{ClockFamily, ClockTreeError, ClockTreeSpec};
use crate::rules::Rules;
use crate::shapes::{Layout, Rect};

/// Upper-metal routing layer used by an H-tree segment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ClockMetal {
    /// Horizontal upper metal (`M4`).
    M4,
    /// Vertical upper metal (`M5`).
    M5,
}

impl ClockMetal {
    /// Canonical uppercase metal layer token.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::M4 => "M4",
            Self::M5 => "M5",
        }
    }
}

/// One directed Manhattan branch edge in a single clock phase's RC tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClockEdge {
    /// Parent node identifier in the phase's rooted tree.
    pub parent: usize,
    /// Child node identifier in the phase's rooted tree.
    pub child: usize,
    /// Metal layer carrying this segment (`M4` horizontal or `M5` vertical).
    pub metal: ClockMetal,
    /// Upstream coordinate `(x, y)` in database units.
    pub start_du: (i64, i64),
    /// Downstream coordinate `(x, y)` in database units.
    pub end_du: (i64, i64),
    /// Geometric segment length in database units.
    pub length_du: i64,
    /// Drawn wire width in database units.
    pub width_du: i64,
    /// True when a `V4` via connects this edge's downstream endpoint to the next layer.
    pub downstream_via: bool,
}

/// One macro leaf sink driven by a clock phase tree.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClockLeaf {
    /// Node identifier in the phase's RC tree.
    pub node_id: usize,
    /// Zero-based macro grid row index.
    pub row: usize,
    /// Zero-based macro grid column index.
    pub col: usize,
    /// Physical tap coordinate `(x, y)` in database units.
    pub pos_du: (i64, i64),
    /// Capacitive load attached to this leaf tap in farads.
    pub cap_f: f64,
}

/// Routed geometry and RC tree topology for one clock phase (`ph1..ph4` or `ph1..ph8`).
#[derive(Debug, Clone, PartialEq)]
pub struct PhaseClockTree {
    /// Zero-based phase index (`0..phase_count`).
    pub phase_index: usize,
    /// Canonical phase net name (`ph1..ph8`).
    pub name: String,
    /// Root feed coordinate `(x, y)` in database units.
    pub root_du: (i64, i64),
    /// Total node count in the RC tree (`0..node_count`).
    pub node_count: usize,
    /// Drawn horizontal `M4` rectangles for this phase.
    pub m4_rects: Vec<Rect>,
    /// Drawn vertical `M5` rectangles for this phase.
    pub m5_rects: Vec<Rect>,
    /// Drawn `V4` via rectangles for this phase.
    pub v4_rects: Vec<Rect>,
    /// Directed RC tree edges rooted at node `0`.
    pub edges: Vec<ClockEdge>,
    /// Macro leaf tap nodes in deterministic grid order.
    pub leaves: Vec<ClockLeaf>,
}

/// Complete multi-phase routed H-tree clock distribution network.
#[derive(Debug, Clone, PartialEq)]
pub struct RoutedClockTree {
    /// Network identifier.
    pub name: String,
    /// Four-phase 2LAL or eight-phase S2LAL family.
    pub family: ClockFamily,
    /// Macro grid row count.
    pub rows: usize,
    /// Macro grid column count.
    pub cols: usize,
    /// Total floorplan width in database units.
    pub width_du: i64,
    /// Total floorplan height in database units.
    pub height_du: i64,
    /// Single macro grid cell width in database units.
    pub tile_width_du: i64,
    /// Single macro grid cell height in database units.
    pub tile_height_du: i64,
    /// Phase-to-phase horizontal `M5` track pitch in database units.
    pub track_pitch_x_du: i64,
    /// Phase-to-phase vertical `M4` track pitch in database units.
    pub track_pitch_y_du: i64,
    /// Routed phase trees in canonical phase order.
    pub phases: Vec<PhaseClockTree>,
    /// Merged GDS-ready layout containing boundary, `M4`, `M5`, `V4`, and pin labels.
    pub layout: Layout,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct DerivedGeom {
    pub rows: usize,
    pub cols: usize,
    pub tile_w_du: i64,
    pub tile_h_du: i64,
    pub width_du: i64,
    pub height_du: i64,
    pub w_m4_du: i64,
    pub w_m5_du: i64,
    pub sp_m4_du: i64,
    pub sp_m5_du: i64,
    pub m4_tip_sp_du: i64,
    pub v4_w_du: i64,
    pub v4_m4_reach_du: i64,
    pub v4_m5_reach_du: i64,
    pub m4_pad_half_du: i64,
    pub step_x_du: i64,
    pub step_y_du: i64,
    pub extra_h: usize,
    pub extra_v: usize,
}

pub(super) fn round_even_up(v: i64) -> i64 {
    let pos = v.max(2);
    if pos % 2 == 0 { pos } else { pos + 1 }
}

pub(super) fn to_even_du(r: &Rules, nm: f64) -> i64 {
    let raw = (nm * r.dbu.den as f64 / r.dbu.num as f64).round() as i64;
    round_even_up(raw)
}

pub(super) fn derive_geom(spec: &ClockTreeSpec, r: &Rules) -> Result<DerivedGeom, ClockTreeError> {
    if r.m4_w <= 0 || r.m5_w <= 0 || r.v4_w <= 0 || r.m4_pitch <= 0 || r.m5_pitch <= 0 {
        return Err(ClockTreeError::InvalidParameter {
            field: "rules",
            detail: "upper-metal rules must have positive widths and pitches".to_string(),
        });
    }
    let tile_w_du = to_even_du(r, spec.tile_width_nm);
    let tile_h_du = to_even_du(r, spec.tile_height_nm);
    let width_du = tile_w_du
        .checked_mul(spec.cols as i64)
        .ok_or_else(|| ClockTreeError::InvalidGeometry("floorplan width overflow".to_string()))?;
    let height_du = tile_h_du
        .checked_mul(spec.rows as i64)
        .ok_or_else(|| ClockTreeError::InvalidGeometry("floorplan height overflow".to_string()))?;
    let w_m4_du = to_even_du(r, spec.wire_width_nm).max(round_even_up(r.m4_w));
    let w_m5_du = to_even_du(r, spec.wire_width_nm).max(round_even_up(r.m5_w));
    let sp_m4_du = r.du(spec.wire_spacing_nm).max(r.m4_space);
    let sp_m5_du = r.du(spec.wire_spacing_nm).max(r.m5_space);
    let m4_tip_sp_du = sp_m4_du.max(r.m4_tip_space);
    let v4_w_du = r.v4_w;
    let v4_m4_reach_du = v4_w_du / 2 + r.v4_m4_end;
    let v4_m5_reach_du = (v4_w_du / 2).max(w_m5_du / 2);
    let m4_pad_half_du = round_even_up((r.m4_run / 2 + 4).max(v4_m4_reach_du).max(w_m4_du / 2));

    let mut step_x_du = round_even_up((w_m5_du + sp_m5_du).max(r.m5_pitch).max(v4_w_du + 2));
    let mut step_y_du = round_even_up((w_m4_du + sp_m4_du).max(r.m4_pitch).max(v4_w_du + 2));
    let v4_sp2 = r.v4_space.saturating_mul(r.v4_space);
    while {
        let gx = step_x_du - v4_w_du;
        let gy = step_y_du - v4_w_du;
        gx <= 0 || gy <= 0 || gx.saturating_mul(gx) + gy.saturating_mul(gy) < v4_sp2
    } {
        step_x_du += 2;
        step_y_du += 2;
    }

    let r_bits = spec.rows.trailing_zeros() as usize;
    let c_bits = spec.cols.trailing_zeros() as usize;
    let extra_h = c_bits.saturating_sub(r_bits + 1);
    let extra_v = r_bits.saturating_sub(c_bits + 1);

    Ok(DerivedGeom {
        rows: spec.rows,
        cols: spec.cols,
        tile_w_du,
        tile_h_du,
        width_du,
        height_du,
        w_m4_du,
        w_m5_du,
        sp_m4_du,
        sp_m5_du,
        m4_tip_sp_du,
        v4_w_du,
        v4_m4_reach_du,
        v4_m5_reach_du,
        m4_pad_half_du,
        step_x_du,
        step_y_du,
        extra_h,
        extra_v,
    })
}

pub(super) fn jog_band_sep(tile_du: i64, dim: usize, extra: usize) -> i64 {
    if extra == 0 {
        tile_du / 2
    } else if dim == 1 {
        tile_du / (extra as i64 + 1)
    } else {
        let half = tile_du / 2;
        let k_lo = extra.div_ceil(2) as i64;
        half / (k_lo + 1)
    }
}

pub(super) fn jog_edge_margin(tile_du: i64, dim: usize, extra: usize) -> i64 {
    if dim == 1 && extra > 0 {
        (tile_du / (extra as i64 + 1)) / 2
    } else {
        tile_du / 2
    }
}

pub(super) fn axis_center(
    i0: usize,
    i1: usize,
    dim: usize,
    tile_du: i64,
    extra: usize,
    step: usize,
) -> i64 {
    let base = ((i0 + i1) as i64 * tile_du) / 2;
    if extra == 0 || i1 - i0 != dim {
        return base;
    }
    if dim == 1 {
        let band = tile_du / (extra as i64 + 1);
        return i0 as i64 * tile_du + band / 2 + step as i64 * band;
    }
    if step >= extra {
        return base;
    }
    let half = tile_du / 2;
    let k_lo = extra.div_ceil(2);
    let k_hi = extra / 2;
    if step < k_lo {
        let idx = (step + 1) as i64;
        base - half + (idx * half) / (k_lo as i64 + 1)
    } else {
        let idx = (step - k_lo + 1) as i64;
        base + (idx * half) / (k_hi as i64 + 1)
    }
}

pub(super) fn validate_geometry_fit(spec: &ClockTreeSpec, r: &Rules) -> Result<(), ClockTreeError> {
    let g = derive_geom(spec, r)?;
    let p_cnt = spec.family.phase_count() as i64;
    let max_dx = (p_cnt - 1) * (g.step_x_du / 2);
    let max_dy = (p_cnt - 1) * (g.step_y_du / 2);
    let x_margin = max_dx + g.m4_pad_half_du.max(g.v4_m4_reach_du).max(g.w_m5_du / 2);
    let y_margin = max_dy + (g.w_m4_du / 2).max(g.v4_m5_reach_du);

    let x_edge = jog_edge_margin(g.tile_w_du, spec.cols, g.extra_v);
    let y_edge = jog_edge_margin(g.tile_h_du, spec.rows, g.extra_h);
    if x_edge < x_margin || y_edge < y_margin {
        return Err(ClockTreeError::InvalidGeometry(format!(
            "tile {}x{} nm cannot fit {}-phase H-tree tracks within floorplan bounds",
            spec.tile_width_nm, spec.tile_height_nm, p_cnt
        )));
    }
    let min_x_sep = jog_band_sep(g.tile_w_du, spec.cols, g.extra_v);
    let min_y_sep = jog_band_sep(g.tile_h_du, spec.rows, g.extra_h);
    let need_x_sep = 2 * max_dx + (g.w_m5_du + g.sp_m5_du).max(g.v4_w_du + r.v4_space);
    let need_y_sep = 2 * max_dy + (g.w_m4_du + g.sp_m4_du).max(g.v4_w_du + r.v4_space);
    if (spec.cols > 1 || g.extra_v > 0) && min_x_sep < need_x_sep {
        return Err(ClockTreeError::InvalidGeometry(format!(
            "horizontal track separation {} du < required {} du for {}-phase M5/V4 spacing",
            min_x_sep, need_x_sep, p_cnt
        )));
    }
    if (spec.rows > 1 || g.extra_h > 0) && min_y_sep < need_y_sep {
        return Err(ClockTreeError::InvalidGeometry(format!(
            "vertical track separation {} du < required {} du for {}-phase M4/V4 spacing",
            min_y_sep, need_y_sep, p_cnt
        )));
    }
    if spec.cols > 1 {
        let m4_tip_clear = g.tile_w_du - 2 * max_dx - 2 * g.v4_m4_reach_du;
        if m4_tip_clear < g.m4_tip_sp_du {
            return Err(ClockTreeError::InvalidGeometry(format!(
                "collinear M4 tip gap {m4_tip_clear} du < required {} du",
                g.m4_tip_sp_du
            )));
        }
        if g.tile_w_du + 2 * g.v4_m4_reach_du <= r.m4_run {
            return Err(ClockTreeError::InvalidGeometry(
                "M4 trunk length must exceed PDK M4 minimum run length".to_string(),
            ));
        }
    }
    if spec.rows > 1 {
        let m5_tip_clear = g.tile_h_du - 2 * max_dy - 2 * g.v4_m5_reach_du;
        if m5_tip_clear < g.sp_m5_du {
            return Err(ClockTreeError::InvalidGeometry(format!(
                "collinear M5 tip gap {m5_tip_clear} du < required {} du",
                g.sp_m5_du
            )));
        }
    }
    Ok(())
}
