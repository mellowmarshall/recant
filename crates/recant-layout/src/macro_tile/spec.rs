//! Macro tile specification types, built-in reversible presets, and fail-closed validation.

use std::fmt;

use recant_spice::asap7::Flavor;
use recant_spice::lal2_chain::Op;
use recant_spice::s2lal::Cell;

use super::{
    CLOCK_CHANNEL_CPPS, CLOCK_SPINE_PHASES, DEFAULT_MAX_MACRO_COLS, DEFAULT_MAX_MACRO_ROWS,
};
use crate::rules::Rules;
use crate::{Generated, generate_placed, stage_cell};

/// A placed 2LAL/S2LAL standard cell or stage cell usable inside a macro tile.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum MacroCellKind {
    /// Two-row placed 2LAL buffer (`generate_placed`, 8 CPP).
    Buffer,
    /// Two-row placed 2LAL inverter (`generate_placed`, 8 CPP).
    Inverter,
    /// Two-row placed 2LAL AND gate (`generate_placed`, 16 CPP).
    And,
    /// Two-row placed 2LAL OR gate (`generate_placed`, 16 CPP).
    Or,
    /// Four-row dual-band placed 2LAL latch stage (`stage_cell::generate`, 12 CPP).
    LatchStage,
    /// Four-row dual-band placed 2LAL reversible AND stage (`stage_cell::generate`, 24 CPP).
    AndStage,
}

impl MacroCellKind {
    /// Canonical snake_case identifier for JSON and SVG metadata.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Buffer => "buffer",
            Self::Inverter => "inverter",
            Self::And => "and",
            Self::Or => "or",
            Self::LatchStage => "latch_stage",
            Self::AndStage => "and_stage",
        }
    }

    /// Short uppercase label rendered on cell outlines.
    pub const fn short_label(self) -> &'static str {
        match self {
            Self::Buffer => "BUF",
            Self::Inverter => "INV",
            Self::And => "AND",
            Self::Or => "OR",
            Self::LatchStage => "LATCH",
            Self::AndStage => "AND4",
        }
    }

    /// Height of this cell kind in ASAP7 standard-cell rows (always even).
    pub const fn band_rows(self) -> i64 {
        match self {
            Self::Buffer | Self::Inverter | Self::And | Self::Or => 2,
            Self::LatchStage | Self::AndStage => stage_cell::ROWS,
        }
    }

    pub(super) fn generate(self, r: &Rules, flavor: Flavor) -> Result<Generated, String> {
        match self {
            Self::Buffer => generate_placed(r, Cell::Buffer, flavor),
            Self::Inverter => generate_placed(r, Cell::Inverter, flavor),
            Self::And => generate_placed(r, Cell::And, flavor),
            Self::Or => generate_placed(r, Cell::Or, flavor),
            Self::LatchStage => stage_cell::generate(r, Op::Buf, flavor),
            Self::AndStage => stage_cell::generate(r, Op::And, flavor),
        }
    }
}

/// Fail-closed input bounds for macro tile assembly.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MacroTileBounds {
    /// Maximum allowed macro rows (must be `>= 1`).
    pub max_rows: usize,
    /// Maximum allowed columns per macro row (must be `>= 1`).
    pub max_cols: usize,
}

impl Default for MacroTileBounds {
    fn default() -> Self {
        Self {
            max_rows: DEFAULT_MAX_MACRO_ROWS,
            max_cols: DEFAULT_MAX_MACRO_COLS,
        }
    }
}

/// One row of placed 2LAL/S2LAL cells inside a macro tile specification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MacroRowSpec {
    /// Ordered cell kinds placed left to right on exact CPP boundaries.
    pub cells: Vec<MacroCellKind>,
}

/// Specification for assembling a deterministic multi-row 2LAL/S2LAL macro tile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MacroTileSpec {
    /// Top-level GDS structure and report name.
    pub name: String,
    /// Transistor VT flavor applied across cells, taps, and fillers.
    pub flavor: Flavor,
    /// Stacked macro rows, bottom (`row = 0`) to top.
    pub rows: Vec<MacroRowSpec>,
    /// Bounds guarding row and column cardinality.
    pub bounds: MacroTileBounds,
}

/// Typed error returned when macro tile assembly fails validation or routing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MacroTileError {
    /// Macro tile name was empty or contained ASCII control characters.
    InvalidName(String),
    /// Configured `max_rows` or `max_cols` bound was zero.
    InvalidBounds {
        /// Configured max rows.
        max_rows: usize,
        /// Configured max cols.
        max_cols: usize,
    },
    /// Specification contained zero rows or an empty row.
    EmptyGrid(String),
    /// Row or column count exceeded configured bounds.
    BoundsExceeded {
        /// Dimension name (`"rows"` or `"cols"`).
        axis: &'static str,
        /// Actual count.
        actual: usize,
        /// Configured upper bound.
        limit: usize,
    },
    /// A single row mixed cells with incompatible standard-cell row heights.
    IncompatibleRowHeight {
        /// Zero-based macro row index.
        row: usize,
        /// Expected row height in standard-cell rows.
        expected_rows: i64,
        /// Conflicting cell height in standard-cell rows.
        found_rows: i64,
    },
    /// Rule file dimensions were non-positive or cannot fit tap/clock geometry.
    InvalidRules(String),
    /// Underlying cell placement or routing failed.
    CellGeneration {
        /// Cell kind that failed.
        kind: MacroCellKind,
        /// Underlying router error.
        detail: String,
    },
}

impl fmt::Display for MacroTileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidName(msg) => write!(f, "invalid macro tile name: {msg}"),
            Self::InvalidBounds { max_rows, max_cols } => {
                write!(
                    f,
                    "invalid macro bounds: max_rows={max_rows}, max_cols={max_cols}"
                )
            }
            Self::EmptyGrid(msg) => write!(f, "empty macro grid: {msg}"),
            Self::BoundsExceeded {
                axis,
                actual,
                limit,
            } => write!(f, "macro {axis} count {actual} exceeds limit {limit}"),
            Self::IncompatibleRowHeight {
                row,
                expected_rows,
                found_rows,
            } => write!(
                f,
                "macro row {row} mixes {expected_rows}-row and {found_rows}-row cells"
            ),
            Self::InvalidRules(msg) => write!(f, "invalid layout rules: {msg}"),
            Self::CellGeneration { kind, detail } => {
                write!(f, "failed to generate {}: {detail}", kind.as_str())
            }
        }
    }
}

impl std::error::Error for MacroTileError {}

impl MacroTileSpec {
    /// Preset: 4-stage adiabatic 2LAL buffer/inverter chain across 2 stacked rows (8 cells).
    pub fn adiabatic_buffer_chain_4stage(flavor: Flavor) -> Self {
        let stage = vec![
            MacroCellKind::Buffer,
            MacroCellKind::Inverter,
            MacroCellKind::Buffer,
            MacroCellKind::Inverter,
        ];
        Self {
            name: format!("lal2_buf_chain4_{}", flavor.suffix().to_ascii_lowercase()),
            flavor,
            rows: vec![
                MacroRowSpec {
                    cells: stage.clone(),
                },
                MacroRowSpec { cells: stage },
            ],
            bounds: MacroTileBounds::default(),
        }
    }

    /// Preset: `bits`-row reversible 2LAL logic slice pairing a latch stage and AND stage per bit.
    pub fn reversible_logic_slice(bits: usize, flavor: Flavor) -> Self {
        let rows = (0..bits)
            .map(|_| MacroRowSpec {
                cells: vec![MacroCellKind::LatchStage, MacroCellKind::AndStage],
            })
            .collect();
        Self {
            name: format!(
                "lal2_rev_slice_{bits}b_{}",
                flavor.suffix().to_ascii_lowercase()
            ),
            flavor,
            rows,
            bounds: MacroTileBounds::default(),
        }
    }

    /// Preset: `bits`-row dual-rail 4-phase adiabatic register stage (2 latch stages per bit).
    pub fn dual_rail_register_stage(bits: usize, flavor: Flavor) -> Self {
        let rows = (0..bits)
            .map(|_| MacroRowSpec {
                cells: vec![MacroCellKind::LatchStage, MacroCellKind::LatchStage],
            })
            .collect();
        Self {
            name: format!(
                "lal2_reg_stage_{bits}b_{}",
                flavor.suffix().to_ascii_lowercase()
            ),
            flavor,
            rows,
            bounds: MacroTileBounds::default(),
        }
    }

    /// Validate naming, bounds, non-empty dimensions, and per-row height compatibility.
    pub fn validate(&self, r: &Rules) -> Result<(), MacroTileError> {
        if self.name.trim().is_empty() || self.name.bytes().any(|b| b < 0x20 || b == 0x7f) {
            return Err(MacroTileError::InvalidName(
                "name must be non-empty printable text".to_string(),
            ));
        }
        if self.bounds.max_rows == 0 || self.bounds.max_cols == 0 {
            return Err(MacroTileError::InvalidBounds {
                max_rows: self.bounds.max_rows,
                max_cols: self.bounds.max_cols,
            });
        }
        if self.rows.is_empty() {
            return Err(MacroTileError::EmptyGrid(
                "at least one macro row is required".to_string(),
            ));
        }
        if self.rows.len() > self.bounds.max_rows {
            return Err(MacroTileError::BoundsExceeded {
                axis: "rows",
                actual: self.rows.len(),
                limit: self.bounds.max_rows,
            });
        }
        for (row_idx, row) in self.rows.iter().enumerate() {
            if row.cells.is_empty() {
                return Err(MacroTileError::EmptyGrid(format!(
                    "macro row {row_idx} contains zero cells"
                )));
            }
            if row.cells.len() > self.bounds.max_cols {
                return Err(MacroTileError::BoundsExceeded {
                    axis: "cols",
                    actual: row.cells.len(),
                    limit: self.bounds.max_cols,
                });
            }
            let expected = row.cells[0].band_rows();
            for &cell in &row.cells[1..] {
                let found = cell.band_rows();
                if found != expected {
                    return Err(MacroTileError::IncompatibleRowHeight {
                        row: row_idx,
                        expected_rows: expected,
                        found_rows: found,
                    });
                }
            }
        }
        validate_rules(r)
    }
}

fn validate_rules(r: &Rules) -> Result<(), MacroTileError> {
    let positive = [
        ("cpp", r.cpp),
        ("row_height", r.row_height),
        ("gate_w", r.gate_w),
        ("fin_pitch", r.fin_pitch),
        ("fin_w", r.fin_w),
        ("lisd_w", r.lisd_w),
        ("rail_w", r.rail_w),
        ("m4_w", r.m4_w),
        ("m4_pitch", r.m4_pitch),
        ("m5_w", r.m5_w),
        ("m5_pitch", r.m5_pitch),
        ("v4_w", r.v4_w),
    ];
    for (name, val) in positive {
        if val <= 0 {
            return Err(MacroTileError::InvalidRules(format!(
                "{name} must be > 0 (got {val})"
            )));
        }
    }
    let non_negative = [
        ("active_fin_ext", r.active_fin_ext),
        ("gate_active_space", r.gate_active_space),
        ("m4_space", r.m4_space),
        ("m4_tip_space", r.m4_tip_space),
        ("m5_space", r.m5_space),
        ("v4_space", r.v4_space),
        ("v4_m4_end", r.v4_m4_end),
    ];
    for (name, val) in non_negative {
        if val < 0 {
            return Err(MacroTileError::InvalidRules(format!(
                "{name} must be >= 0 (got {val})"
            )));
        }
    }
    if r.dbu.num <= 0 || r.dbu.den <= 0 {
        return Err(MacroTileError::InvalidRules(
            "database unit ratio must be positive".to_string(),
        ));
    }
    if r.m4_pitch < r.m4_w + r.m4_space || r.m5_pitch < r.m5_w + r.m5_space {
        return Err(MacroTileError::InvalidRules(
            "M4/M5 pitch narrower than width + spacing".to_string(),
        ));
    }
    let m4_top = r.m4_pitch / 2 + CLOCK_SPINE_PHASES as i64 * r.m4_pitch + r.m4_w / 2;
    if m4_top > 2 * r.row_height {
        return Err(MacroTileError::InvalidRules(
            "4-phase M4 clock tracks do not fit vertically inside a 2-row band".to_string(),
        ));
    }
    let tap_clear = 2 * r.cpp - r.gate_w - 2 * r.gate_active_space;
    let active_w = (r.fin_w + 2 * r.active_fin_ext).max(r.lisd_w + 4);
    if tap_clear < active_w {
        return Err(MacroTileError::InvalidRules(
            "3-CPP tap column cannot fit tap active with gate clearance".to_string(),
        ));
    }
    let spine_span =
        (CLOCK_SPINE_PHASES as i64 - 1) * r.m5_pitch + r.m5_w.max(r.v4_w + 2 * r.v4_m4_end);
    if CLOCK_CHANNEL_CPPS * r.cpp < spine_span + 2 * r.m5_space {
        return Err(MacroTileError::InvalidRules(
            "clock spine channel cannot fit 4-phase M5 tracks with clearance".to_string(),
        ));
    }
    Ok(())
}
