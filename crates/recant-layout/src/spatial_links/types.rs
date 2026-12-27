#![doc = "Core coordinate, keepout, link specification, and error types for 4-link spatial routing."]

use std::fmt;

use super::drc::CoDrcViolation;
use super::rules::SpatialLinkRules;

/// Physical interconnect fabric class for Edition 2028 spatial channels.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SpatialLinkType {
    /// Planar Manhattan M5/M6 synchronous wire bus (`"wire"`).
    SyncWire,
    /// 3D vertical Cu-Cu hybrid-bond micro-bump and TSV stack (`"hybrid_bond"`).
    HybridBond,
    /// Planar shielded differential pair SerDes lanes (`"serdes"`).
    SerDes,
    /// Planar silicon-photonic WDM waveguide path (`"wdm"`).
    OpticalWdm,
}

impl SpatialLinkType {
    /// All four physical link classes in canonical report order.
    pub const ALL: [Self; 4] = [
        Self::SyncWire,
        Self::HybridBond,
        Self::SerDes,
        Self::OpticalWdm,
    ];

    /// Canonical lowercase fabric identifier.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::SyncWire => "wire",
            Self::HybridBond => "hybrid_bond",
            Self::SerDes => "serdes",
            Self::OpticalWdm => "wdm",
        }
    }

    /// Human-readable display label.
    pub const fn label(self) -> &'static str {
        match self {
            Self::SyncWire => "SyncWire",
            Self::HybridBond => "HybridBond",
            Self::SerDes => "SerDes",
            Self::OpticalWdm => "OpticalWdm",
        }
    }

    /// True iff this interconnect class spans vertically across distinct tiers.
    pub const fn is_vertical_3d(self) -> bool {
        matches!(self, Self::HybridBond)
    }
}

/// 3D die-stack coordinate in micrometres on a zero-based silicon tier.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TierCoord {
    /// Zero-based tier index in the 3D stack.
    pub tier: u8,
    /// Horizontal coordinate in µm.
    pub x_um: f64,
    /// Vertical coordinate in µm.
    pub y_um: f64,
}

impl TierCoord {
    /// Construct a new 3D tier coordinate.
    pub const fn new(tier: u8, x_um: f64, y_um: f64) -> Self {
        Self { tier, x_um, y_um }
    }

    /// Planar Manhattan distance in µm, ignoring tier index.
    pub fn manhattan_um(self, other: Self) -> f64 {
        (self.x_um - other.x_um).abs() + (self.y_um - other.y_um).abs()
    }

    /// Vertical tier hop count `|self.tier - other.tier|`.
    pub const fn tier_span(self, other: Self) -> u8 {
        self.tier.abs_diff(other.tier)
    }

    pub(crate) fn is_valid_in(self, die_width_um: f64, die_height_um: f64, tier_count: u8) -> bool {
        self.tier < tier_count
            && self.x_um.is_finite()
            && self.y_um.is_finite()
            && self.x_um >= 0.0
            && self.x_um <= die_width_um
            && self.y_um >= 0.0
            && self.y_um <= die_height_um
    }
}

/// Axis-aligned closed bounding box in micrometres on one silicon tier.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KeepoutBox {
    /// Zero-based silicon tier index.
    pub tier: u8,
    /// West edge in µm.
    pub x0_um: f64,
    /// South edge in µm.
    pub y0_um: f64,
    /// East edge in µm.
    pub x1_um: f64,
    /// North edge in µm.
    pub y1_um: f64,
}

impl KeepoutBox {
    /// Construct an axis-aligned box on `tier`.
    pub const fn new(tier: u8, x0_um: f64, y0_um: f64, x1_um: f64, y1_um: f64) -> Self {
        Self {
            tier,
            x0_um,
            y0_um,
            x1_um,
            y1_um,
        }
    }

    /// Box width in µm.
    pub fn width_um(self) -> f64 {
        self.x1_um - self.x0_um
    }

    /// Box height in µm.
    pub fn height_um(self) -> f64 {
        self.y1_um - self.y0_um
    }

    /// Expand on all four sides by `margin_um`.
    pub fn expand(self, margin_um: f64) -> Self {
        Self {
            tier: self.tier,
            x0_um: self.x0_um - margin_um,
            y0_um: self.y0_um - margin_um,
            x1_um: self.x1_um + margin_um,
            y1_um: self.y1_um + margin_um,
        }
    }

    pub(crate) fn is_valid_in(self, die_width_um: f64, die_height_um: f64, tier_count: u8) -> bool {
        self.tier < tier_count
            && self.x0_um.is_finite()
            && self.y0_um.is_finite()
            && self.x1_um.is_finite()
            && self.y1_um.is_finite()
            && self.x0_um >= 0.0
            && self.y0_um >= 0.0
            && self.x0_um < self.x1_um
            && self.y0_um < self.y1_um
            && self.x1_um <= die_width_um
            && self.y1_um <= die_height_um
    }

    pub(crate) fn distance_to_box(self, other: Self) -> (f64, f64, f64) {
        let (dx, wx) = if self.x1_um < other.x0_um {
            (other.x0_um - self.x1_um, self.x1_um)
        } else if other.x1_um < self.x0_um {
            (self.x0_um - other.x1_um, self.x0_um)
        } else {
            (
                0.0,
                0.5 * (self.x0_um.max(other.x0_um) + self.x1_um.min(other.x1_um)),
            )
        };
        let (dy, wy) = if self.y1_um < other.y0_um {
            (other.y0_um - self.y1_um, self.y1_um)
        } else if other.y1_um < self.y0_um {
            (self.y0_um - other.y1_um, self.y0_um)
        } else {
            (
                0.0,
                0.5 * (self.y0_um.max(other.y0_um) + self.y1_um.min(other.y1_um)),
            )
        };
        (dx.hypot(dy), wx, wy)
    }
}

/// Active transistor island keepout footprint on a silicon tier.
#[derive(Clone, Debug, PartialEq)]
pub struct IslandRegion {
    /// Unique island name.
    pub name: String,
    /// Active silicon footprint in µm.
    pub bounds: KeepoutBox,
}

/// Optional per-link geometric overrides for physical routing and negative-test fixtures.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LinkOverride {
    /// Custom M5/M6 wire width in µm for `SyncWire`.
    pub wire_width_um: Option<f64>,
    /// Custom Cu-Cu micro-bump pitch in µm for `HybridBond`.
    pub bump_pitch_um: Option<f64>,
    /// Custom TSV diameter in µm for `HybridBond`.
    pub tsv_diameter_um: Option<f64>,
    /// Custom TSV KOZ clearance in µm for `HybridBond`.
    pub koz_um: Option<f64>,
    /// Custom shield clearance in µm for `SerDes`.
    pub shield_spacing_um: Option<f64>,
    /// Optional intra-pair skew offset in µm for `SerDes`.
    pub pair_skew_offset_um: Option<f64>,
    /// Custom bend radius in µm for `OpticalWdm`.
    pub bend_radius_um: Option<f64>,
    /// Optional horizontal detour coordinate `y_um` for planar Z-routing.
    pub detour_y_um: Option<f64>,
}

/// Input specification for one spatial interconnect channel.
#[derive(Clone, Debug, PartialEq)]
pub struct SpatialLinkSpec {
    /// Unique link name.
    pub name: String,
    /// Interconnect fabric class.
    pub kind: SpatialLinkType,
    /// Source coordinate (tier, x, y).
    pub src: TierCoord,
    /// Destination coordinate (tier, x, y).
    pub dst: TierCoord,
    /// Number of parallel lanes, micro-bumps, diff-pairs, or WDM channels.
    pub lanes: usize,
    /// Logical word width in bits for energy-per-word accounting.
    pub word_bits: usize,
    /// Optional per-link geometric overrides.
    pub overrides: LinkOverride,
}

/// Complete multi-tier die specification for 4-link spatial interconnect routing.
#[derive(Clone, Debug, PartialEq)]
pub struct SpatialDieSpec {
    /// Benchmark or design name.
    pub name: String,
    /// Physical design rules and parasitic constants.
    pub rules: SpatialLinkRules,
    /// Active transistor islands across all tiers.
    pub islands: Vec<IslandRegion>,
    /// Interconnect link requests across all four classes.
    pub links: Vec<SpatialLinkSpec>,
}

/// Fail-closed error for invalid spatial link inputs or Co-DRC violations.
#[derive(Clone, Debug, PartialEq)]
pub enum SpatialLinkError {
    /// Invalid specification, geometry, or parameter failure.
    Invalid(String),
    /// One or more independently witnessed multi-domain Co-DRC violations.
    Violations(Vec<CoDrcViolation>),
}

impl fmt::Display for SpatialLinkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Invalid(msg) => f.write_str(msg),
            Self::Violations(items) => {
                write!(f, "{} spatial Co-DRC violation(s): {items:?}", items.len())
            }
        }
    }
}

impl std::error::Error for SpatialLinkError {}
