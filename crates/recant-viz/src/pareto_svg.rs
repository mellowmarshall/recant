//! Deterministic self-contained log-log multi-architecture Pareto frontier SVG
//! chart renderer comparing Energy-per-op (J) versus Latency (s).

pub(crate) mod log_chart;
mod render;

use std::cmp::Ordering;

use recant_energy::pareto::{OperatingRegime, ParetoPoint, RegimeReport, evaluate_regime};

pub use log_chart::{ProvenanceTag, VizError};
pub use recant_energy::pareto::Architecture;
pub use render::render_pareto_svg;

/// Fail-closed upper bound on candidate points plotted on one Pareto chart.
pub const MAX_PARETO_POINTS: usize = 10_000;

/// Geometric marker shape assigned deterministically to each hardware architecture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MarkerShape {
    /// Filled circle (`Adiabatic 2LAL`).
    Circle,
    /// Square (`Adiabatic S2LAL`).
    Square,
    /// Four-point diamond (`Photonic Clements Si`).
    Diamond,
    /// Upward triangle (`Photonic Clements LiNbO3`).
    TriangleUp,
    /// Downward triangle (`RV32I CMOS`).
    TriangleDown,
}

/// Visual styling descriptor for one hardware architecture family.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArchitectureStyle {
    /// Architecture variant.
    pub architecture: Architecture,
    /// Distinct geometric marker shape.
    pub shape: MarkerShape,
    /// Colorblind-safe Okabe-Ito stroke/fill hex color.
    pub color: &'static str,
    /// Canonical display label.
    pub label: &'static str,
}

/// Ordered visual styles for all five supported hardware architectures.
pub const ARCHITECTURE_STYLES: [ArchitectureStyle; 5] = [
    ArchitectureStyle {
        architecture: Architecture::Adiabatic2Lal,
        shape: MarkerShape::Circle,
        color: "#0072B2",
        label: "Adiabatic 2LAL",
    },
    ArchitectureStyle {
        architecture: Architecture::AdiabaticS2lal,
        shape: MarkerShape::Square,
        color: "#009E73",
        label: "Adiabatic S2LAL",
    },
    ArchitectureStyle {
        architecture: Architecture::PhotonicClementsSi,
        shape: MarkerShape::Diamond,
        color: "#D55E00",
        label: "Photonic Clements Si",
    },
    ArchitectureStyle {
        architecture: Architecture::PhotonicClementsLn,
        shape: MarkerShape::TriangleUp,
        color: "#CC79A7",
        label: "Photonic Clements LiNbO3",
    },
    ArchitectureStyle {
        architecture: Architecture::Rv32iCmos,
        shape: MarkerShape::TriangleDown,
        color: "#E69F00",
        label: "RV32I CMOS",
    },
];

/// Look up the colorblind-safe color and distinct marker shape for `arch`.
pub const fn style_for(arch: Architecture) -> ArchitectureStyle {
    match arch {
        Architecture::Adiabatic2Lal => ARCHITECTURE_STYLES[0],
        Architecture::AdiabaticS2lal => ARCHITECTURE_STYLES[1],
        Architecture::PhotonicClementsSi => ARCHITECTURE_STYLES[2],
        Architecture::PhotonicClementsLn => ARCHITECTURE_STYLES[3],
        Architecture::Rv32iCmos => ARCHITECTURE_STYLES[4],
    }
}

/// Single energy-vs-latency operating point rendered on a log-log Pareto chart.
#[derive(Debug, Clone, PartialEq)]
pub struct ParetoDatum {
    /// Descriptive label for tooltips and canonical tie-breaking.
    pub label: String,
    /// Hardware architecture family.
    pub architecture: Architecture,
    /// Operation or pass latency on the X-axis, seconds (strictly positive).
    pub latency_s: f64,
    /// Energy per operation on the Y-axis, joules (strictly positive).
    pub energy_per_op_j: f64,
    /// Calibration provenance classification (`[S] CALIBRATED` vs `[I] UNCALIBRATED`).
    pub provenance: ProvenanceTag,
    /// Concise provenance or configuration note.
    pub note: String,
}

/// Complete specification for rendering a log-log Energy-vs-Latency Pareto SVG chart.
#[derive(Debug, Clone, PartialEq)]
pub struct ParetoChartSpec {
    /// Chart title.
    pub title: String,
    /// Secondary subtitle describing regime or benchmark context.
    pub subtitle: String,
    /// Horizontal log-axis title.
    pub x_axis_label: String,
    /// Vertical log-axis title.
    pub y_axis_label: String,
    /// Provenance explanation printed alongside the top banner badge.
    pub provenance_note: String,
    /// Candidate design points across architectures.
    pub points: Vec<ParetoDatum>,
}

impl ParetoChartSpec {
    /// Construct a chart spec with standard SI Energy-vs-Latency axis titles.
    pub fn new(title: impl Into<String>, points: Vec<ParetoDatum>) -> Self {
        Self {
            title: title.into(),
            subtitle: "2D Energy-per-Op vs Latency Trade Space (exact non-dominated frontier)"
                .to_string(),
            x_axis_label: "Latency per Operation (s, log scale)".to_string(),
            y_axis_label: "Energy per Operation (J, log scale)".to_string(),
            provenance_note:
                "Solid markers = [S] CALIBRATED; hollow ringed markers = [I] UNCALIBRATED analytical projection"
                    .to_string(),
            points,
        }
    }

    /// Convert a slice of `recant_energy::pareto::ParetoPoint` values into a chart spec.
    pub fn from_energy_points(
        title: impl Into<String>,
        subtitle: impl Into<String>,
        points: &[ParetoPoint],
    ) -> Self {
        let converted = points
            .iter()
            .map(|pt| ParetoDatum {
                label: pt.label.clone(),
                architecture: pt.architecture,
                latency_s: pt.latency_s,
                energy_per_op_j: pt.energy_per_op_j,
                provenance: if pt.calibrated {
                    ProvenanceTag::CalibratedSim
                } else {
                    ProvenanceTag::UncalibratedAnalytical
                },
                note: pt.provenance_note.clone(),
            })
            .collect();
        let mut spec = Self::new(title, converted);
        spec.subtitle = subtitle.into();
        spec
    }

    /// Convert a real [`RegimeReport`] from `recant-energy` into a Pareto chart spec.
    pub fn from_regime_report(report: &RegimeReport) -> Self {
        Self::from_energy_points(
            format!(
                "Multi-Architecture Pareto Frontier: {}",
                report.regime.label()
            ),
            format!(
                "Regime `{}` · {} candidates across adiabatic CMOS, photonic Clements, and RV32I CMOS",
                report.regime.key(),
                report.candidates.len()
            ),
            &report.candidates,
        )
    }

    /// Built-in multi-architecture comparison backed by `recant-energy`'s room-temp regime.
    pub fn default_room_temp_comparison() -> Result<Self, VizError> {
        let report = evaluate_regime(OperatingRegime::RoomTempBalanced).map_err(|e| {
            VizError::InvalidParameter {
                field: "regime",
                detail: e.to_string(),
            }
        })?;
        Ok(Self::from_regime_report(&report))
    }

    /// True iff every plotted point carries [`ProvenanceTag::CalibratedSim`].
    pub fn all_calibrated(&self) -> bool {
        !self.points.is_empty() && self.points.iter().all(|p| p.provenance.is_calibrated())
    }

    /// Validate labels, point cardinality, and strictly positive finite log coordinates.
    pub fn validate(&self) -> Result<(), VizError> {
        log_chart::check_xml_text(&self.title, "title", false)?;
        log_chart::check_xml_text(&self.subtitle, "subtitle", true)?;
        log_chart::check_xml_text(&self.x_axis_label, "x_axis_label", false)?;
        log_chart::check_xml_text(&self.y_axis_label, "y_axis_label", false)?;
        log_chart::check_xml_text(&self.provenance_note, "provenance_note", true)?;
        if self.points.is_empty() {
            return Err(VizError::EmptySeries("points"));
        }
        if self.points.len() > MAX_PARETO_POINTS {
            return Err(VizError::TooManyPoints {
                count: self.points.len(),
                limit: MAX_PARETO_POINTS,
            });
        }
        for pt in &self.points {
            log_chart::check_xml_text(&pt.label, "point.label", false)?;
            log_chart::check_xml_text(&pt.note, "point.note", true)?;
            log_chart::check_pos_finite(pt.latency_s, &pt.label, "latency_s")?;
            log_chart::check_pos_finite(pt.energy_per_op_j, &pt.label, "energy_per_op_j")?;
        }
        Ok(())
    }
}

/// Exact 2D minimization dominance predicate (`a` dominates `b` in latency & energy).
pub fn dominates_2d(a: &ParetoDatum, b: &ParetoDatum) -> bool {
    a.latency_s <= b.latency_s
        && a.energy_per_op_j <= b.energy_per_op_j
        && (a.latency_s < b.latency_s || a.energy_per_op_j < b.energy_per_op_j)
}

fn frontier_cmp(points: &[ParetoDatum], a: usize, b: usize) -> Ordering {
    let pa = &points[a];
    let pb = &points[b];
    pa.latency_s
        .total_cmp(&pb.latency_s)
        .then_with(|| pa.energy_per_op_j.total_cmp(&pb.energy_per_op_j))
        .then_with(|| pa.architecture.rank().cmp(&pb.architecture.rank()))
        .then_with(|| pa.label.cmp(&pb.label))
        .then_with(|| a.cmp(&b))
}

/// Compute indices of the exact 2D non-dominated Pareto frontier sorted monotonically
/// in ascending `latency_s`.
pub fn compute_pareto_frontier_2d(points: &[ParetoDatum]) -> Result<Vec<usize>, VizError> {
    if points.is_empty() {
        return Err(VizError::EmptySeries("points"));
    }
    if points.len() > MAX_PARETO_POINTS {
        return Err(VizError::TooManyPoints {
            count: points.len(),
            limit: MAX_PARETO_POINTS,
        });
    }
    for pt in points {
        log_chart::check_pos_finite(pt.latency_s, &pt.label, "latency_s")?;
        log_chart::check_pos_finite(pt.energy_per_op_j, &pt.label, "energy_per_op_j")?;
    }
    let mut order: Vec<usize> = (0..points.len()).collect();
    order.sort_by(|&a, &b| frontier_cmp(points, a, b));
    let mut frontier = Vec::new();
    let mut best_energy = f64::INFINITY;
    let mut best_latency = f64::INFINITY;
    for idx in order {
        let cand = &points[idx];
        if cand.energy_per_op_j < best_energy {
            best_energy = cand.energy_per_op_j;
            best_latency = cand.latency_s;
            frontier.push(idx);
        } else if cand.energy_per_op_j == best_energy && cand.latency_s == best_latency {
            frontier.push(idx);
        }
    }
    Ok(frontier)
}
