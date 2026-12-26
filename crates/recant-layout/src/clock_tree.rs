//! Balanced 4-phase and 8-phase adiabatic H-tree clock router, upper-metal
//! DRC verifier, distributed-RC Elmore skew analyzer, and SVG/JSON exporter.
//!
//! Synthesizes deterministic, symmetric, equal-wirelength `M4`/`M5`/`V4`
//! H-trees across power-of-two `rows x cols` macro grids (or assembled
//! [`crate::macro_tile::AssembledMacroTile`] macros) for both 4-phase 2LAL
//! (`ph1..ph4`) and 8-phase S2LAL (`ph1..ph8`) resonant power clocks.

mod drc;
pub mod elmore;
mod geom;
mod json;
pub mod render;
pub mod router;

use std::fmt;

use crate::macro_tile::AssembledMacroTile;
use crate::rules::Rules;

pub use elmore::{ClockTreeSignoff, PhaseElmoreMetrics, verify_clock_tree};
pub use render::{render_clock_tree_json, render_clock_tree_svg};
pub use router::{
    ClockEdge, ClockLeaf, ClockMetal, PhaseClockTree, RoutedClockTree, check_clock_tree_drc,
    route_clock_tree,
};

/// Canonical JSON schema version emitted by [`render_clock_tree_json`].
pub const CLOCK_TREE_SCHEMA_VERSION: &str = "1.0.0";

/// Canonical analytical timing model identifier for [`ClockTreeSignoff`].
pub const CLOCK_TREE_DELAY_MODEL: &str = "analytical_elmore_pi";

/// Canonical calibration provenance badge for analytical Elmore signoff.
pub const CLOCK_TREE_PROVENANCE: &str = "[I] UNCALIBRATED";

/// Maximum power-of-two macro grid dimension along rows or columns.
pub const MAX_HTREE_DIM: usize = 32;

/// Default maximum ratio `tau_elmore / t_ramp_s` allowed for adiabatic signoff.
pub const DEFAULT_MAX_ELMORE_FRACTION: f64 = 0.05;

/// Default maximum inter-phase skew `delta_tau_max` in seconds (10 ps).
pub const DEFAULT_MAX_SKEW_S: f64 = 10.0e-12;

/// Default capacitive load per macro leaf tap per clock phase in farads (10 fF).
pub const DEFAULT_LEAF_CAP_F: f64 = 10.0e-15;

const PHASE_NAMES_LAL2: [&str; 4] = ["ph1", "ph2", "ph3", "ph4"];
const PHASE_NAMES_S2LAL: [&str; 8] = ["ph1", "ph2", "ph3", "ph4", "ph5", "ph6", "ph7", "ph8"];

/// Adiabatic resonant clock family determining phase multiplicity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ClockFamily {
    /// Four-phase 2LAL adiabatic power clock (`ph1..ph4`).
    Lal2,
    /// Eight-phase S2LAL adiabatic power clock (`ph1..ph8`).
    S2lal,
}

impl ClockFamily {
    /// Number of balanced clock phases (`4` for 2LAL, `8` for S2LAL).
    pub const fn phase_count(self) -> usize {
        match self {
            Self::Lal2 => 4,
            Self::S2lal => 8,
        }
    }

    /// Canonical phase net names in deterministic order.
    pub const fn phase_names(self) -> &'static [&'static str] {
        match self {
            Self::Lal2 => &PHASE_NAMES_LAL2,
            Self::S2lal => &PHASE_NAMES_S2LAL,
        }
    }

    /// Canonical lowercase family token for JSON and SVG attributes.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Lal2 => "lal2_4phase",
            Self::S2lal => "s2lal_8phase",
        }
    }

    /// Human-readable family title.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Lal2 => "4-Phase 2LAL",
            Self::S2lal => "8-Phase S2LAL",
        }
    }
}

/// Fail-closed signoff verdict for a routed adiabatic H-tree clock network.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignoffStatus {
    /// Zero DRC violations, Elmore delay within ramp budget, and skew within limit.
    Pass,
    /// One or more DRC, Elmore ramp-budget, skew-budget, or numerical checks failed.
    Fail,
}

impl SignoffStatus {
    /// Canonical lowercase status token (`"pass"` or `"fail"`).
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pass => "pass",
            Self::Fail => "fail",
        }
    }

    /// True iff signoff passed all physical DRC and timing checks.
    pub const fn is_pass(self) -> bool {
        matches!(self, Self::Pass)
    }
}

/// Typed fail-closed error returned on invalid H-tree inputs or render failures.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClockTreeError {
    /// Clock network name was empty or contained ASCII control characters.
    InvalidName(String),
    /// Macro grid dimensions were zero, non-power-of-two, or exceeded [`MAX_HTREE_DIM`].
    InvalidGrid {
        /// Requested row count.
        rows: usize,
        /// Requested column count.
        cols: usize,
        /// Explanation of the grid invariant violated.
        detail: String,
    },
    /// A numeric electrical, timing, or rule parameter was NaN, infinite, or out of range.
    InvalidParameter {
        /// Parameter name.
        field: &'static str,
        /// Detailed reason.
        detail: String,
    },
    /// Floorplan geometry cannot legally accommodate non-overlapping multi-phase tracks.
    InvalidGeometry(String),
    /// SVG or JSON serialization encountered invalid or non-finite values.
    RenderError(String),
}

impl fmt::Display for ClockTreeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidName(msg) => write!(f, "invalid clock tree name: {msg}"),
            Self::InvalidGrid { rows, cols, detail } => {
                write!(f, "invalid clock tree grid {rows}x{cols}: {detail}")
            }
            Self::InvalidParameter { field, detail } => {
                write!(f, "invalid clock tree parameter `{field}`: {detail}")
            }
            Self::InvalidGeometry(msg) => write!(f, "invalid clock tree geometry: {msg}"),
            Self::RenderError(msg) => write!(f, "clock tree render error: {msg}"),
        }
    }
}

impl std::error::Error for ClockTreeError {}

/// Validated specification for synthesizing and verifying a balanced H-tree clock network.
#[derive(Debug, Clone, PartialEq)]
pub struct ClockTreeSpec {
    /// Top-level clock network identifier.
    pub name: String,
    /// Four-phase 2LAL or eight-phase S2LAL clock family.
    pub family: ClockFamily,
    /// Number of macro rows (power of two in `1..=MAX_HTREE_DIM`).
    pub rows: usize,
    /// Number of macro columns (power of two in `1..=MAX_HTREE_DIM`).
    pub cols: usize,
    /// Width of one macro leaf cell in nanometres.
    pub tile_width_nm: f64,
    /// Height of one macro leaf cell in nanometres.
    pub tile_height_nm: f64,
    /// Upper-metal `M4` sheet resistance `R_sq`, ohms per square.
    pub m4_r_sq_ohm: f64,
    /// Upper-metal `M5` sheet resistance `R_sq`, ohms per square.
    pub m5_r_sq_ohm: f64,
    /// Upper-metal `M4` nominal-width unit capacitance `C_per_um`, farads per micrometre.
    pub m4_c_per_um_f: f64,
    /// Upper-metal `M5` nominal-width unit capacitance `C_per_um`, farads per micrometre.
    pub m5_c_per_um_f: f64,
    /// `V4` via resistance `R_via`, ohms.
    pub r_via_ohm: f64,
    /// Drawn clock trunk/branch width on `M4`/`M5`, nanometres.
    pub wire_width_nm: f64,
    /// Minimum drawn clock wire spacing on `M4`/`M5`, nanometres.
    pub wire_spacing_nm: f64,
    /// Capacitive load per macro leaf tap per phase, farads.
    pub leaf_cap_f: f64,
    /// Adiabatic power-clock ramp duration `t_ramp`, seconds.
    pub t_ramp_s: f64,
    /// Maximum permissible `tau_elmore / t_ramp_s` ratio in `(0, 1]`.
    pub max_elmore_fraction: f64,
    /// Maximum permissible inter-phase Elmore skew `delta_tau_max`, seconds.
    pub max_skew_s: f64,
}

impl ClockTreeSpec {
    /// Construct an ASAP7-derived balanced H-tree specification over a `rows x cols` grid.
    #[allow(clippy::too_many_arguments)]
    pub fn asap7_grid(
        name: impl Into<String>,
        family: ClockFamily,
        rows: usize,
        cols: usize,
        tile_width_nm: f64,
        tile_height_nm: f64,
        t_ramp_s: f64,
        r: &Rules,
    ) -> Self {
        let m4_w_nm = r.dbu.nm(r.m4_w);
        let m5_w_nm = r.dbu.nm(r.m5_w);
        let min_w_nm = m4_w_nm.max(m5_w_nm);
        let min_sp_nm = r.dbu.nm(r.m4_space).max(r.dbu.nm(r.m5_space));
        Self {
            name: name.into(),
            family,
            rows,
            cols,
            tile_width_nm,
            tile_height_nm,
            m4_r_sq_ohm: r.r_m4_per_um * (m4_w_nm * 1e-3),
            m5_r_sq_ohm: r.r_m5_per_um * (m5_w_nm * 1e-3),
            m4_c_per_um_f: r.m4_c_per_um_af * 1e-18,
            m5_c_per_um_f: r.m5_c_per_um_af * 1e-18,
            r_via_ohm: r.r_v4,
            wire_width_nm: min_w_nm,
            wire_spacing_nm: min_sp_nm,
            leaf_cap_f: DEFAULT_LEAF_CAP_F,
            t_ramp_s,
            max_elmore_fraction: DEFAULT_MAX_ELMORE_FRACTION,
            max_skew_s: DEFAULT_MAX_SKEW_S,
        }
    }

    /// Construct a `rows x cols` macro-array H-tree spec where each leaf is `tile`.
    pub fn from_macro_tile(
        tile: &AssembledMacroTile,
        rows: usize,
        cols: usize,
        family: ClockFamily,
        t_ramp_s: f64,
        r: &Rules,
    ) -> Self {
        let tile_w_nm = r.dbu.nm(tile.layout.width);
        let tile_h_nm = r.dbu.nm(tile.layout.height);
        let mut spec = Self::asap7_grid(
            format!("{}_{rows}x{cols}_{}", tile.name, family.as_str()),
            family,
            rows,
            cols,
            tile_w_nm,
            tile_h_nm,
            t_ramp_s,
            r,
        );
        let est_cap_f = (tile.total_transistors().max(1) as f64) * 0.12e-15;
        spec.leaf_cap_f = est_cap_f.max(1.0e-15);
        spec
    }

    /// Construct an H-tree spec directly over a single [`AssembledMacroTile`]'s
    /// `macro_rows x max_cols` placement grid.
    pub fn over_macro_tile(
        tile: &AssembledMacroTile,
        family: ClockFamily,
        t_ramp_s: f64,
        r: &Rules,
    ) -> Result<Self, ClockTreeError> {
        if tile.macro_rows == 0 || tile.max_cols == 0 {
            return Err(ClockTreeError::InvalidGrid {
                rows: tile.macro_rows,
                cols: tile.max_cols,
                detail: "macro tile has zero rows or columns".to_string(),
            });
        }
        let cell_w_nm = r.dbu.nm(tile.layout.width) / tile.max_cols as f64;
        let cell_h_nm = r.dbu.nm(tile.layout.height) / tile.macro_rows as f64;
        let mut spec = Self::asap7_grid(
            format!("{}_htree_{}", tile.name, family.as_str()),
            family,
            tile.macro_rows,
            tile.max_cols,
            cell_w_nm,
            cell_h_nm,
            t_ramp_s,
            r,
        );
        let per_cell_fets = (tile.total_transistors() as f64)
            / (tile.macro_rows.saturating_mul(tile.max_cols).max(1) as f64);
        spec.leaf_cap_f = (per_cell_fets * 0.12e-15).max(0.5e-15);
        spec.validate(r)?;
        Ok(spec)
    }

    /// Validate all grid dimensions, electrical parameters, PDK rules, and track clearances.
    pub fn validate(&self, r: &Rules) -> Result<(), ClockTreeError> {
        if self.name.trim().is_empty() || self.name.bytes().any(|b| b < 0x20 || b == 0x7f) {
            return Err(ClockTreeError::InvalidName(
                "name must be non-empty printable text".to_string(),
            ));
        }
        if self.rows == 0
            || self.cols == 0
            || self.rows > MAX_HTREE_DIM
            || self.cols > MAX_HTREE_DIM
            || !self.rows.is_power_of_two()
            || !self.cols.is_power_of_two()
        {
            return Err(ClockTreeError::InvalidGrid {
                rows: self.rows,
                cols: self.cols,
                detail: format!("rows and cols must be powers of two in 1..={MAX_HTREE_DIM}"),
            });
        }
        if r.dbu.num <= 0 || r.dbu.den <= 0 {
            return Err(ClockTreeError::InvalidParameter {
                field: "rules.dbu",
                detail: "database unit ratio must be strictly positive".to_string(),
            });
        }
        let positive_fields = [
            ("tile_width_nm", self.tile_width_nm),
            ("tile_height_nm", self.tile_height_nm),
            ("m4_r_sq_ohm", self.m4_r_sq_ohm),
            ("m5_r_sq_ohm", self.m5_r_sq_ohm),
            ("m4_c_per_um_f", self.m4_c_per_um_f),
            ("m5_c_per_um_f", self.m5_c_per_um_f),
            ("r_via_ohm", self.r_via_ohm),
            ("wire_width_nm", self.wire_width_nm),
            ("wire_spacing_nm", self.wire_spacing_nm),
            ("leaf_cap_f", self.leaf_cap_f),
            ("t_ramp_s", self.t_ramp_s),
            ("max_skew_s", self.max_skew_s),
        ];
        for (field, val) in positive_fields {
            if !val.is_finite() || val <= 0.0 {
                return Err(ClockTreeError::InvalidParameter {
                    field,
                    detail: format!("must be finite and > 0 (got {val})"),
                });
            }
        }
        if !self.max_elmore_fraction.is_finite()
            || self.max_elmore_fraction <= 0.0
            || self.max_elmore_fraction > 1.0
        {
            return Err(ClockTreeError::InvalidParameter {
                field: "max_elmore_fraction",
                detail: format!(
                    "must be finite and in (0, 1] (got {})",
                    self.max_elmore_fraction
                ),
            });
        }
        let min_rule_w = r.dbu.nm(r.m4_w).max(r.dbu.nm(r.m5_w)).max(r.dbu.nm(r.v4_w));
        if self.wire_width_nm + 1e-9 < min_rule_w {
            return Err(ClockTreeError::InvalidParameter {
                field: "wire_width_nm",
                detail: format!(
                    "width {:.3} nm is below PDK M4/M5/V4 minimum {:.3} nm",
                    self.wire_width_nm, min_rule_w
                ),
            });
        }
        let min_rule_sp = r.dbu.nm(r.m4_space).max(r.dbu.nm(r.m5_space));
        if self.wire_spacing_nm + 1e-9 < min_rule_sp {
            return Err(ClockTreeError::InvalidParameter {
                field: "wire_spacing_nm",
                detail: format!(
                    "spacing {:.3} nm is below PDK M4/M5 minimum {:.3} nm",
                    self.wire_spacing_nm, min_rule_sp
                ),
            });
        }
        geom::validate_geometry_fit(self, r)
    }
}

/// Complete synthesized H-tree bundle containing geometry, signoff report, SVG, and JSON.
#[derive(Debug, Clone)]
pub struct ClockTreeBundle {
    /// Routed multi-phase H-tree geometry and RC network.
    pub tree: RoutedClockTree,
    /// Upper-metal DRC and Elmore delay/skew signoff report.
    pub signoff: ClockTreeSignoff,
    /// Standalone multi-phase H-tree SVG document.
    pub svg: String,
    /// Canonical RFC 8259 JSON signoff report.
    pub json: String,
}

/// Synthesize a balanced H-tree, verify DRC and Elmore skew, and emit SVG and JSON.
pub fn synthesize_and_verify(
    spec: &ClockTreeSpec,
    r: &Rules,
) -> Result<ClockTreeBundle, ClockTreeError> {
    let tree = route_clock_tree(spec, r)?;
    let signoff = verify_clock_tree(&tree, spec, r)?;
    let svg = render_clock_tree_svg(&tree, &signoff, r)?;
    let json = render_clock_tree_json(&tree, &signoff, r)?;
    Ok(ClockTreeBundle {
        tree,
        signoff,
        svg,
        json,
    })
}

#[cfg(test)]
#[path = "clock_tree_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "clock_tree_signoff_tests.rs"]
mod signoff_tests;
