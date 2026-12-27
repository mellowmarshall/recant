#![doc = "Routed physical geometry structures and polyline utilities for 4-link spatial interconnects."]

use super::extract::LinkParasitics;
use super::types::{KeepoutBox, SpatialLinkSpec};

/// One orthogonal M5/M6 routing segment for a synchronous wire bus.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WireSegment {
    /// Metal layer name (`"M5"` horizontal, `"M6"` vertical).
    pub layer: &'static str,
    /// Start point `(x, y)` in µm.
    pub start_um: (f64, f64),
    /// End point `(x, y)` in µm.
    pub end_um: (f64, f64),
}

impl WireSegment {
    /// Manhattan segment length in µm.
    pub fn length_um(self) -> f64 {
        (self.end_um.0 - self.start_um.0).abs() + (self.end_um.1 - self.start_um.1).abs()
    }

    /// True iff this segment is strictly horizontal (`y0 == y1`, `x0 != x1`).
    pub fn is_horizontal(self) -> bool {
        (self.start_um.1 - self.end_um.1).abs() <= 1e-12
            && (self.start_um.0 - self.end_um.0).abs() > 1e-12
    }

    /// True iff this segment is strictly vertical (`x0 == x1`, `y0 != y1`).
    pub fn is_vertical(self) -> bool {
        (self.start_um.0 - self.end_um.0).abs() <= 1e-12
            && (self.start_um.1 - self.end_um.1).abs() > 1e-12
    }
}

/// Routed physical geometry for a planar Manhattan M5/M6 synchronous wire bus.
#[derive(Clone, Debug, PartialEq)]
pub struct SyncWireGeometry {
    /// Silicon tier carrying the wire bus.
    pub tier: u8,
    /// Centerline waypoints in µm.
    pub points_um: Vec<(f64, f64)>,
    /// Individual M5/M6 segments reconstructed from waypoints.
    pub segments: Vec<WireSegment>,
    /// Trace width per lane in µm.
    pub wire_width_um: f64,
    /// Total bus footprint width including spacing in µm.
    pub bus_width_um: f64,
    /// Total routed centerline length in µm.
    pub len_um: f64,
    /// Number of M5-M6 vias along each lane.
    pub via_count: usize,
}

/// Routed physical geometry for a 3D vertical Cu-Cu hybrid-bond micro-bump / TSV stack.
#[derive(Clone, Debug, PartialEq)]
pub struct HybridBondGeometry {
    /// Lowest silicon tier spanned by the 3D stack.
    pub tier_low: u8,
    /// Highest silicon tier spanned by the 3D stack.
    pub tier_high: u8,
    /// Number of vertical tier hops (`>= 1`).
    pub tier_span: u8,
    /// Micro-bump array center-to-center pitch in µm.
    pub bump_pitch_um: f64,
    /// Individual TSV diameter in µm.
    pub tsv_diameter_um: f64,
    /// Mechanical stress Keep-Out Zone clearance around the array in µm.
    pub koz_um: f64,
    /// Array grid rows.
    pub rows: usize,
    /// Array grid columns.
    pub cols: usize,
    /// Exact `(x, y)` center coordinate in µm for every micro-bump/TSV.
    pub bump_centers_um: Vec<(f64, f64)>,
    /// Tight bounding box of the micro-bump/TSV array in µm (anchored on `tier_low`).
    pub array_bbox_um: KeepoutBox,
    /// Keep-Out Zone bounding box expanded by `koz_um` on all sides.
    pub koz_bbox_um: KeepoutBox,
    /// Optional lateral RDL redistribution path on `src.tier` when endpoints are offset.
    pub rdl_points_um: Vec<(f64, f64)>,
    /// Lateral RDL length in µm.
    pub rdl_len_um: f64,
}

/// One shielded differential pair lane inside a SerDes link.
#[derive(Clone, Debug, PartialEq)]
pub struct DiffPairLane {
    /// Zero-based lane index.
    pub lane_index: usize,
    /// Positive trace polyline in µm.
    pub p_points_um: Vec<(f64, f64)>,
    /// Negative trace polyline in µm.
    pub n_points_um: Vec<(f64, f64)>,
    /// Routed positive trace length in µm.
    pub len_p_um: f64,
    /// Routed negative trace length in µm.
    pub len_n_um: f64,
    /// Intra-pair length skew `|len_p_um - len_n_um|` in µm.
    pub skew_um: f64,
}

/// Routed physical geometry for a shielded differential SerDes link.
#[derive(Clone, Debug, PartialEq)]
pub struct SerDesGeometry {
    /// Silicon tier carrying the SerDes channel.
    pub tier: u8,
    /// Nominal bundle centerline waypoints in µm.
    pub centerline_um: Vec<(f64, f64)>,
    /// Individual shielded differential pair lanes.
    pub lanes_geom: Vec<DiffPairLane>,
    /// Center-to-center lane pitch in µm.
    pub lane_pitch_um: f64,
    /// Inter-lane shield clearance in µm.
    pub shield_spacing_um: f64,
    /// Mean routed trace length across all lanes in µm.
    pub len_um: f64,
    /// Worst intra-pair length skew `|L_p - L_n|` across lanes in µm.
    pub max_intra_pair_skew_um: f64,
}

/// Routed physical geometry for a silicon-photonic WDM waveguide link.
#[derive(Clone, Debug, PartialEq)]
pub struct OpticalWdmGeometry {
    /// Silicon tier carrying the photonic waveguide.
    pub tier: u8,
    /// Waveguide centerline waypoints in µm.
    pub points_um: Vec<(f64, f64)>,
    /// Routed optical waveguide length in µm.
    pub len_um: f64,
    /// Minimum realized bend radius in µm.
    pub bend_radius_um: f64,
    /// Number of 90-degree bends.
    pub bend_count: usize,
    /// Number of orthogonal waveguide crossings on this guide.
    pub crossing_count: usize,
    /// Exact `(x, y)` locations of orthogonal crossings on this guide.
    pub crossing_points_um: Vec<(f64, f64)>,
    /// MRR keepout halo radius at both endpoints in µm.
    pub mrr_keepout_um: f64,
}

/// Discriminated physical geometry payload for one routed link.
#[derive(Clone, Debug, PartialEq)]
pub enum RoutedGeometry {
    /// Planar Manhattan M5/M6 synchronous bus.
    SyncWire(SyncWireGeometry),
    /// 3D vertical Cu-Cu hybrid-bond micro-bump / TSV stack.
    HybridBond(HybridBondGeometry),
    /// Shielded differential pair SerDes channel.
    SerDes(SerDesGeometry),
    /// Silicon-photonic WDM waveguide path.
    OpticalWdm(OpticalWdmGeometry),
}

/// One routed spatial interconnect with its physical geometry and extracted parasitics.
#[derive(Clone, Debug, PartialEq)]
pub struct RoutedSpatialLink {
    /// Original link specification.
    pub spec: SpatialLinkSpec,
    /// Routed physical geometry.
    pub geometry: RoutedGeometry,
    /// Extracted distributed RC / loss / energy / latency metrics.
    pub parasitics: LinkParasitics,
}

pub(crate) fn polyline_length(points: &[(f64, f64)]) -> f64 {
    points
        .windows(2)
        .map(|w| (w[1].0 - w[0].0).abs() + (w[1].1 - w[0].1).abs())
        .sum()
}

pub(crate) fn segment_crossing(
    a0: (f64, f64),
    a1: (f64, f64),
    b0: (f64, f64),
    b1: (f64, f64),
) -> Option<(f64, f64)> {
    let a_horiz = (a0.1 - a1.1).abs() <= 1e-12;
    let b_horiz = (b0.1 - b1.1).abs() <= 1e-12;
    if a_horiz == b_horiz {
        return None;
    }
    let (h0, h1, v0, v1) = if a_horiz {
        (a0, a1, b0, b1)
    } else {
        (b0, b1, a0, a1)
    };
    let (hx0, hx1) = (h0.0.min(h1.0), h0.0.max(h1.0));
    let (vy0, vy1) = (v0.1.min(v1.1), v0.1.max(v1.1));
    let (x, y) = (v0.0, h0.1);
    if x > hx0 + 1e-9 && x < hx1 - 1e-9 && y > vy0 + 1e-9 && y < vy1 - 1e-9 {
        Some((x, y))
    } else {
        None
    }
}
