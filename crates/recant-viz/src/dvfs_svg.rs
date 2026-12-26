//! Deterministic self-contained log-log adiabatic DVFS energy-frequency U-curve
//! SVG chart renderer across thermal/voltage corners with `f_opt` callouts and
//! adiabatic-vs-CMOS breakeven frequency window shading.

mod legend;
mod render;

use recant_energy::adiabatic::{Calibration, Clock, Family, Sweep};
use recant_energy::{Reference, default_set, estimate};

pub use crate::pareto_svg::log_chart::{ProvenanceTag, VizError};
pub use render::render_dvfs_svg;

/// Maximum thermal/voltage curves accepted on one DVFS chart.
pub const MAX_DVFS_CURVES: usize = 32;

/// Maximum frequency samples accepted per DVFS or CMOS reference curve.
pub const MAX_DVFS_POINTS: usize = 4_096;

/// One `(frequency, energy)` sample on a DVFS U-curve or CMOS reference curve.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DvfsPoint {
    /// Operating frequency in hertz (strictly positive).
    pub frequency_hz: f64,
    /// Energy per operation or per workload run in joules (strictly positive).
    pub energy_j: f64,
}

/// One thermal/voltage corner adiabatic DVFS energy-frequency U-curve.
#[derive(Debug, Clone, PartialEq)]
pub struct DvfsCornerCurve {
    /// Stable lowercase identifier (`"cryo_77k"`, `"room_300k"`, `"hot_358k"`).
    pub id: String,
    /// Human-readable corner label rendered in the legend and tooltips.
    pub label: String,
    /// Operating temperature in kelvin (strictly positive).
    pub temperature_k: f64,
    /// Supply voltage in volts (strictly positive).
    pub vdd_v: f64,
    /// Calibration provenance classification (`[S] CALIBRATED` vs `[I] UNCALIBRATED`).
    pub provenance: ProvenanceTag,
    /// Strictly monotonically increasing frequency samples and positive energies.
    pub points: Vec<DvfsPoint>,
}

impl DvfsCornerCurve {
    /// Construct a corner curve from a `recant_energy::adiabatic::Sweep`.
    pub fn from_adiabatic_sweep(
        id: impl Into<String>,
        label: impl Into<String>,
        temperature_k: f64,
        vdd_v: f64,
        provenance: ProvenanceTag,
        sweep: &Sweep,
    ) -> Result<Self, VizError> {
        let mut pts: Vec<DvfsPoint> = sweep
            .points
            .iter()
            .map(|p| DvfsPoint {
                frequency_hz: p.hz,
                energy_j: p.total_j,
            })
            .collect();
        pts.sort_by(|a, b| a.frequency_hz.total_cmp(&b.frequency_hz));
        let curve = Self {
            id: id.into(),
            label: label.into(),
            temperature_k,
            vdd_v,
            provenance,
            points: pts,
        };
        validate_corner_curve(&curve)?;
        Ok(curve)
    }
}

/// Optional conventional CMOS reference energy curve (flat or frequency-dependent).
#[derive(Debug, Clone, PartialEq)]
pub struct CmosReferenceCurve {
    /// Legend label (e.g. `"RV32I CMOS Reference"`).
    pub label: String,
    /// Provenance tag for the CMOS reference curve.
    pub provenance: ProvenanceTag,
    /// One flat level or strictly increasing frequency points with positive energy.
    pub points: Vec<DvfsPoint>,
}

/// Adiabatic-vs-CMOS breakeven operating frequency window `[f_min_hz, f_max_hz]`.
#[derive(Debug, Clone, PartialEq)]
pub struct BreakevenWindow {
    /// Lower breakeven frequency bound in hertz (leakage-dominated edge).
    pub f_min_hz: f64,
    /// Upper breakeven frequency bound in hertz (resistive-switching edge).
    pub f_max_hz: f64,
    /// Descriptive callout label.
    pub label: String,
}

/// Complete specification for rendering a log-log adiabatic DVFS U-curve SVG chart.
#[derive(Debug, Clone, PartialEq)]
pub struct DvfsChartSpec {
    /// Chart title.
    pub title: String,
    /// Subtitle summarizing operating envelope and logic family.
    pub subtitle: String,
    /// Horizontal log-axis title.
    pub x_axis_label: String,
    /// Vertical log-axis title.
    pub y_axis_label: String,
    /// Provenance note displayed beside the top `[S]`/`[I]` banner badge.
    pub provenance_note: String,
    /// Thermal/voltage corner adiabatic DVFS curves.
    pub curves: Vec<DvfsCornerCurve>,
    /// Optional RV32I CMOS reference energy curve.
    pub cmos_reference: Option<CmosReferenceCurve>,
    /// Optional explicit breakeven window; auto-solved from CMOS reference when `None`.
    pub breakeven_window: Option<BreakevenWindow>,
}

impl DvfsChartSpec {
    /// True iff every corner curve and optional CMOS reference is `[S] CALIBRATED`.
    pub fn all_calibrated(&self) -> bool {
        let corners_ok =
            !self.curves.is_empty() && self.curves.iter().all(|c| c.provenance.is_calibrated());
        let cmos_ok = self
            .cmos_reference
            .as_ref()
            .is_none_or(|c| c.provenance.is_calibrated());
        corners_ok && cmos_ok
    }

    /// Built-in ASAP7 2LAL thermal-corner DVFS U-curve comparison (`Cryo 77 K`,
    /// `Room 300 K`, `Hot 358 K`) plus RV32I CMOS reference (`[I] UNCALIBRATED`).
    pub fn asap7_thermal_corners() -> Result<Self, VizError> {
        let params = default_set();
        let counts: Vec<(&str, u64)> = params
            .costs
            .iter()
            .map(|c| {
                let n = match c.class.as_str() {
                    "forward" | "uncompute" => 1_000_u64,
                    _ => 0_u64,
                };
                (c.class.as_str(), n)
            })
            .collect();
        let profile = estimate(&params, &counts, "forward", Some((1_000, Reference::Given)))
            .map_err(|detail| VizError::InvalidParameter {
                field: "profile",
                detail,
            })?;
        let base_cal = Calibration::asap7();
        let cmos_j_per_op = 1.6e-12;
        let freqs: Vec<f64> = (0..=48)
            .map(|i| 10f64.powf(4.0 + (i as f64) * (5.0 / 48.0)))
            .collect();

        let corners = [
            ("cryo_77k", "Cryo 77 K (0.70 V)", 77.0, 0.70, 0.55, 1.0e-3),
            ("room_300k", "Room 300 K (0.70 V)", 300.0, 0.70, 1.00, 1.0),
            ("hot_358k", "Hot 358 K (0.70 V)", 358.0, 0.70, 1.25, 12.0),
        ];
        let mut curves = Vec::with_capacity(corners.len());
        for (id, label, temp_k, vdd_v, r_scale, leak_scale) in corners {
            let cal = Calibration {
                resistance_ohm: base_cal.resistance_ohm * r_scale,
                capacitance_f: base_cal.capacitance_f,
                vdd_v,
                leakage_w: base_cal.leakage_w * leak_scale,
            };
            let sweep = cal
                .sweep(Family::Lal2, &profile, cmos_j_per_op, Clock::Hertz(&freqs))
                .map_err(|detail| VizError::InvalidParameter {
                    field: "calibration",
                    detail,
                })?;
            curves.push(DvfsCornerCurve::from_adiabatic_sweep(
                id,
                label,
                temp_k,
                vdd_v,
                ProvenanceTag::UncalibratedAnalytical,
                &sweep,
            )?);
        }

        let cmos_total_j = 1_000.0 * cmos_j_per_op;
        let cmos_reference = Some(CmosReferenceCurve {
            label: "RV32I CMOS Reference (iso-work)".to_string(),
            provenance: ProvenanceTag::UncalibratedAnalytical,
            points: vec![
                DvfsPoint {
                    frequency_hz: freqs[0],
                    energy_j: cmos_total_j,
                },
                DvfsPoint {
                    frequency_hz: *freqs.last().unwrap_or(&freqs[0]),
                    energy_j: cmos_total_j,
                },
            ],
        });

        Ok(Self {
            title: "Adiabatic 2LAL DVFS Energy-Frequency U-Curves (ASAP7 Thermal Corners)"
                .to_string(),
            subtitle: "E(f) = A·f + B/f across Cryo 77 K, Room 300 K, and Hot 358 K vs RV32I CMOS"
                .to_string(),
            x_axis_label: "Operating Frequency f (Hz, log scale)".to_string(),
            y_axis_label: "Total Energy E(f) (J, log scale)".to_string(),
            provenance_note:
                "Analytical ASAP7 thermal projection via recant-energy::adiabatic (not measured silicon)"
                    .to_string(),
            curves,
            cmos_reference,
            breakeven_window: None,
        })
    }

    /// Validate all curves, strict frequency monotonicity, CMOS reference, and bounds.
    pub fn validate(&self) -> Result<(), VizError> {
        use crate::pareto_svg::log_chart::check_xml_text;
        check_xml_text(&self.title, "title", false)?;
        check_xml_text(&self.subtitle, "subtitle", true)?;
        check_xml_text(&self.x_axis_label, "x_axis_label", false)?;
        check_xml_text(&self.y_axis_label, "y_axis_label", false)?;
        check_xml_text(&self.provenance_note, "provenance_note", true)?;
        if self.curves.is_empty() {
            return Err(VizError::EmptySeries("curves"));
        }
        if self.curves.len() > MAX_DVFS_CURVES {
            return Err(VizError::TooManyPoints {
                count: self.curves.len(),
                limit: MAX_DVFS_CURVES,
            });
        }
        for curve in &self.curves {
            validate_corner_curve(curve)?;
        }
        if let Some(ref cmos) = self.cmos_reference {
            validate_cmos_reference(cmos)?;
        }
        if let Some(ref win) = self.breakeven_window {
            check_xml_text(&win.label, "breakeven_window.label", false)?;
            if !win.f_min_hz.is_finite()
                || !win.f_max_hz.is_finite()
                || win.f_min_hz <= 0.0
                || win.f_max_hz <= 0.0
                || win.f_min_hz >= win.f_max_hz
            {
                return Err(VizError::InvalidBreakevenWindow {
                    f_min_hz: win.f_min_hz,
                    f_max_hz: win.f_max_hz,
                });
            }
        }
        Ok(())
    }
}

fn validate_points(series: &str, pts: &[DvfsPoint]) -> Result<(), VizError> {
    if pts.is_empty() {
        return Err(VizError::EmptySeries("points"));
    }
    if pts.len() > MAX_DVFS_POINTS {
        return Err(VizError::TooManyPoints {
            count: pts.len(),
            limit: MAX_DVFS_POINTS,
        });
    }
    for (idx, pt) in pts.iter().enumerate() {
        crate::pareto_svg::log_chart::check_pos_finite(pt.frequency_hz, series, "frequency_hz")?;
        crate::pareto_svg::log_chart::check_pos_finite(pt.energy_j, series, "energy_j")?;
        if idx > 0 && pts[idx - 1].frequency_hz >= pt.frequency_hz {
            return Err(VizError::NonMonotonicFrequency {
                series: series.to_string(),
                index: idx,
                prev_hz: pts[idx - 1].frequency_hz,
                next_hz: pt.frequency_hz,
            });
        }
    }
    Ok(())
}

fn validate_corner_curve(curve: &DvfsCornerCurve) -> Result<(), VizError> {
    use crate::pareto_svg::log_chart::check_xml_text;
    check_xml_text(&curve.id, "curve.id", false)?;
    check_xml_text(&curve.label, "curve.label", false)?;
    if !curve.temperature_k.is_finite() || curve.temperature_k <= 0.0 {
        return Err(VizError::InvalidParameter {
            field: "temperature_k",
            detail: format!("must be finite and > 0 (got {})", curve.temperature_k),
        });
    }
    if !curve.vdd_v.is_finite() || curve.vdd_v <= 0.0 {
        return Err(VizError::InvalidParameter {
            field: "vdd_v",
            detail: format!("must be finite and > 0 (got {})", curve.vdd_v),
        });
    }
    validate_points(&curve.label, &curve.points)
}

fn validate_cmos_reference(cmos: &CmosReferenceCurve) -> Result<(), VizError> {
    crate::pareto_svg::log_chart::check_xml_text(&cmos.label, "cmos_reference.label", false)?;
    validate_points(&cmos.label, &cmos.points)
}

/// Locate the minimum-energy operating point `(f_opt, E_min)` on `curve`.
pub fn find_minimum_energy_point(curve: &DvfsCornerCurve) -> Result<DvfsPoint, VizError> {
    validate_corner_curve(curve)?;
    let mut best = curve.points[0];
    for &pt in &curve.points[1..] {
        if pt.energy_j < best.energy_j {
            best = pt;
        }
    }
    Ok(best)
}

fn eval_cmos_at(cmos: &CmosReferenceCurve, freq_hz: f64) -> f64 {
    let pts = &cmos.points;
    if pts.len() == 1 || freq_hz <= pts[0].frequency_hz {
        return pts[0].energy_j;
    }
    let last = pts[pts.len() - 1];
    if freq_hz >= last.frequency_hz {
        return last.energy_j;
    }
    for w in pts.windows(2) {
        if freq_hz >= w[0].frequency_hz && freq_hz <= w[1].frequency_hz {
            let t = (freq_hz.ln() - w[0].frequency_hz.ln())
                / (w[1].frequency_hz.ln() - w[0].frequency_hz.ln());
            let ln_e = w[0].energy_j.ln() + t * (w[1].energy_j.ln() - w[0].energy_j.ln());
            return ln_e.exp();
        }
    }
    last.energy_j
}

/// Solve the adiabatic-vs-CMOS breakeven frequency window `[f_min, f_max]` where
/// `E_adiabatic(f) <= E_cmos(f)` using log-log crossover interpolation.
pub fn find_breakeven_window(
    curve: &DvfsCornerCurve,
    cmos: &CmosReferenceCurve,
) -> Result<Option<(f64, f64)>, VizError> {
    validate_corner_curve(curve)?;
    validate_cmos_reference(cmos)?;
    let mut f_lo: Option<f64> = None;
    let mut f_hi: Option<f64> = None;
    let mut record = |f: f64| {
        f_lo = Some(f_lo.map_or(f, |prev| prev.min(f)));
        f_hi = Some(f_hi.map_or(f, |prev| prev.max(f)));
    };

    for &pt in &curve.points {
        let ref_e = eval_cmos_at(cmos, pt.frequency_hz);
        if pt.energy_j <= ref_e {
            record(pt.frequency_hz);
        }
    }
    for w in curve.points.windows(2) {
        let r0 = eval_cmos_at(cmos, w[0].frequency_hz);
        let r1 = eval_cmos_at(cmos, w[1].frequency_hz);
        let d0 = w[0].energy_j.ln() - r0.ln();
        let d1 = w[1].energy_j.ln() - r1.ln();
        if (d0 < 0.0 && d1 > 0.0) || (d0 > 0.0 && d1 < 0.0) {
            let t = -d0 / (d1 - d0);
            let ln_f =
                w[0].frequency_hz.ln() + t * (w[1].frequency_hz.ln() - w[0].frequency_hz.ln());
            record(ln_f.exp());
        }
    }

    match (f_lo, f_hi) {
        (Some(lo), Some(hi)) if lo.is_finite() && hi.is_finite() && lo < hi => Ok(Some((lo, hi))),
        _ => Ok(None),
    }
}

pub(crate) fn resolve_breakeven_window(
    spec: &DvfsChartSpec,
) -> Result<Option<BreakevenWindow>, VizError> {
    if let Some(ref explicit) = spec.breakeven_window {
        return Ok(Some(explicit.clone()));
    }
    let Some(ref cmos) = spec.cmos_reference else {
        return Ok(None);
    };
    let preferred = spec
        .curves
        .iter()
        .find(|c| (c.temperature_k - 300.0).abs() <= 15.0)
        .or_else(|| spec.curves.first());
    if let Some(curve) = preferred
        && let Some((f_min_hz, f_max_hz)) = find_breakeven_window(curve, cmos)?
    {
        return Ok(Some(BreakevenWindow {
            f_min_hz,
            f_max_hz,
            label: format!("Breakeven ({})", curve.label),
        }));
    }
    for curve in &spec.curves {
        if let Some((f_min_hz, f_max_hz)) = find_breakeven_window(curve, cmos)? {
            return Ok(Some(BreakevenWindow {
                f_min_hz,
                f_max_hz,
                label: format!("Breakeven ({})", curve.label),
            }));
        }
    }
    Ok(None)
}
