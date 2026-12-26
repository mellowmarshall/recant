//! Shared log-log SI axis layout, provenance banners, and typed `VizError`
//! for standalone Pareto frontier and DVFS U-curve SVG chart renderers.

use std::fmt;

use crate::chart::Frame;
use crate::markup::{Doc, Px};
use crate::scale::Log10;

/// Maximum decade span permitted on one log axis before clamping minor grids.
const MAX_MINOR_DECADES: i32 = 8;

/// Extra CSS shared by log-log Pareto frontier and DVFS U-curve SVG charts.
pub(crate) const LOG_CHART_CSS: &str = concat!(
    ".viz .prov-uncal-bg{fill:#fff8c5;stroke:#d29922;stroke-width:1.5}\n",
    ".viz .prov-uncal-txt{font:700 11px ui-monospace,SFMono-Regular,Menlo,monospace;fill:#9a6700}\n",
    ".viz .prov-cal-bg{fill:#dafbe1;stroke:#1a7f37;stroke-width:1.5}\n",
    ".viz .prov-cal-txt{font:700 11px ui-monospace,SFMono-Regular,Menlo,monospace;fill:#1a7f37}\n",
    ".viz .grid-minor{stroke:var(--grid);stroke-width:0.55;stroke-opacity:0.55}\n",
    ".viz .plot-border{fill:none;stroke:var(--axis);stroke-width:1.1}\n",
    ".viz .mono{font:10.5px ui-monospace,SFMono-Regular,Menlo,monospace;fill:var(--ink2)}\n",
    ".viz .mono-ink{font:700 10.5px ui-monospace,SFMono-Regular,Menlo,monospace;fill:var(--ink)}\n",
    ".viz .axis-title{font:600 12px system-ui,-apple-system,sans-serif;fill:var(--ink)}\n",
    ".viz .pareto-frontier{fill:none;stroke:#111827;stroke-width:2.2;stroke-dasharray:6 3}\n",
    ".viz .cmos-ref{fill:none;stroke:#57606a;stroke-width:2.0;stroke-dasharray:7 4}\n",
    ".viz .breakeven-band{fill:#009E73;fill-opacity:0.13}\n",
    ".viz .breakeven-edge{stroke:#009E73;stroke-width:1.3;stroke-dasharray:4 3}\n",
    ".viz .breakeven-lbl{font:700 10px ui-monospace,SFMono-Regular,Menlo,monospace;fill:#007052}\n",
    ".viz .fopt-dot{stroke:#ffffff;stroke-width:1.6}\n",
    ".viz .fopt-ring{fill:none;stroke:#111827;stroke-width:1.2}\n",
    ".viz .fopt-lbl{font:700 10px ui-monospace,SFMono-Regular,Menlo,monospace;fill:var(--ink)}\n",
);

/// Calibration provenance tag following Recant's `[S]` vs `[I]` discipline.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ProvenanceTag {
    /// Gate-closed simulation-calibrated figure (`[S] CALIBRATED`).
    CalibratedSim,
    /// Analytical model projection not backed by measured silicon (`[I] UNCALIBRATED`).
    UncalibratedAnalytical,
}

impl ProvenanceTag {
    /// True iff this tag represents a gate-closed calibrated figure.
    pub const fn is_calibrated(self) -> bool {
        matches!(self, Self::CalibratedSim)
    }

    /// Canonical legend badge string (`"[S] CALIBRATED"` or `"[I] UNCALIBRATED"`).
    pub const fn badge(self) -> &'static str {
        match self {
            Self::CalibratedSim => "[S] CALIBRATED",
            Self::UncalibratedAnalytical => "[I] UNCALIBRATED",
        }
    }

    /// Canonical lowercase `data-provenance` attribute token.
    pub const fn data_attr(self) -> &'static str {
        match self {
            Self::CalibratedSim => "calibrated",
            Self::UncalibratedAnalytical => "uncalibrated",
        }
    }
}

/// Fail-closed validation error returned by log-log SVG chart renderers.
#[derive(Debug, Clone, PartialEq)]
pub enum VizError {
    /// A required title, axis label, or series identifier was blank.
    EmptyLabel(&'static str),
    /// A required series, curve, or point collection was empty.
    EmptySeries(&'static str),
    /// Input cardinality exceeded the safe rendering bound.
    TooManyPoints {
        /// Actual point or curve count.
        count: usize,
        /// Configured upper bound.
        limit: usize,
    },
    /// A logarithmic-axis value was NaN, infinite, or `<= 0`.
    InvalidLogValue {
        /// Series or curve label containing the invalid datum.
        series: String,
        /// Axis name (`"latency_s"`, `"energy_per_op_j"`, `"frequency_hz"`, `"energy_j"`).
        axis: &'static str,
        /// Offending numeric value.
        value: f64,
    },
    /// A DVFS curve frequency grid was not strictly monotonically increasing.
    NonMonotonicFrequency {
        /// Curve label.
        series: String,
        /// Index of the offending step (`prev_hz >= next_hz`).
        index: usize,
        /// Previous frequency sample in hertz.
        prev_hz: f64,
        /// Next frequency sample in hertz.
        next_hz: f64,
    },
    /// A physical parameter such as temperature or supply voltage was invalid.
    InvalidParameter {
        /// Field name.
        field: &'static str,
        /// Explanation.
        detail: String,
    },
    /// A breakeven window had non-finite, non-positive, or reversed bounds.
    InvalidBreakevenWindow {
        /// Lower bound in hertz.
        f_min_hz: f64,
        /// Upper bound in hertz.
        f_max_hz: f64,
    },
    /// A projected SVG screen coordinate was non-finite.
    NonFiniteCoordinate(&'static str),
}

impl fmt::Display for VizError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyLabel(field) => write!(f, "chart {field} must not be empty"),
            Self::EmptySeries(field) => write!(f, "chart {field} must not be empty"),
            Self::TooManyPoints { count, limit } => {
                write!(f, "chart element count {count} exceeds limit {limit}")
            }
            Self::InvalidLogValue {
                series,
                axis,
                value,
            } => write!(
                f,
                "series `{series}` has invalid positive log-axis value {axis}={value}"
            ),
            Self::NonMonotonicFrequency {
                series,
                index,
                prev_hz,
                next_hz,
            } => write!(
                f,
                "curve `{series}` frequency grid is non-monotonic at step {index}: {prev_hz} >= {next_hz}"
            ),
            Self::InvalidParameter { field, detail } => {
                write!(f, "invalid parameter `{field}`: {detail}")
            }
            Self::InvalidBreakevenWindow { f_min_hz, f_max_hz } => {
                write!(
                    f,
                    "invalid breakeven window [{f_min_hz}, {f_max_hz}] Hz (must satisfy 0 < f_min < f_max)"
                )
            }
            Self::NonFiniteCoordinate(ctx) => write!(f, "non-finite SVG coordinate in {ctx}"),
        }
    }
}

impl std::error::Error for VizError {}

pub(crate) fn check_xml_text(
    s: &str,
    field: &'static str,
    allow_empty: bool,
) -> Result<(), VizError> {
    if !allow_empty && s.trim().is_empty() {
        return Err(VizError::EmptyLabel(field));
    }
    if s.bytes()
        .any(|b| b < 0x20 && !matches!(b, b'\t' | b'\n' | b'\r'))
    {
        return Err(VizError::InvalidParameter {
            field,
            detail: "must not contain XML 1.0 forbidden control characters".to_string(),
        });
    }
    Ok(())
}

pub(crate) fn scale_at_log10(s: &Log10, log10_v: f64) -> f64 {
    let decades = (i64::from(s.e1) - i64::from(s.e0)).max(1) as f64;
    let t = (log10_v - f64::from(s.e0)) / decades;
    s.r0 + t * (s.r1 - s.r0)
}

pub(crate) fn check_pos_finite(v: f64, series: &str, axis: &'static str) -> Result<(), VizError> {
    if v.is_finite() && v > 0.0 {
        Ok(())
    } else {
        Err(VizError::InvalidLogValue {
            series: series.to_string(),
            axis,
            value: v,
        })
    }
}

pub(crate) fn check_svg_pt(x: f64, y: f64, ctx: &'static str) -> Result<(f64, f64), VizError> {
    if x.is_finite() && y.is_finite() {
        Ok((x, y))
    } else {
        Err(VizError::NonFiniteCoordinate(ctx))
    }
}

pub(crate) fn format_si_decade(exp: i32, unit: &str) -> String {
    let prefixes = [
        (-18, "a"),
        (-15, "f"),
        (-12, "p"),
        (-9, "n"),
        (-6, "µ"),
        (-3, "m"),
        (0, ""),
        (3, "k"),
        (6, "M"),
        (9, "G"),
        (12, "T"),
    ];
    for (base, prefix) in prefixes {
        if exp >= base && exp < base + 3 {
            let coeff = match exp - base {
                0 => "1",
                1 => "10",
                _ => "100",
            };
            return format!("{coeff} {prefix}{unit}");
        }
    }
    format!("1e{exp} {unit}")
}

pub(crate) fn format_si_value(val: f64, unit: &str) -> String {
    if !val.is_finite() || val <= 0.0 {
        return format!("{val} {unit}");
    }
    let exp = val.log10().floor() as i32;
    let group = (exp.div_euclid(3) * 3).clamp(-18, 12);
    let prefix = match group {
        -18 => "a",
        -15 => "f",
        -12 => "p",
        -9 => "n",
        -6 => "µ",
        -3 => "m",
        0 => "",
        3 => "k",
        6 => "M",
        9 => "G",
        12 => "T",
        _ => return format!("{val:.2e} {unit}"),
    };
    let scaled = val / 10f64.powi(group);
    if (0.01..10_000.0).contains(&scaled) {
        if scaled >= 100.0 {
            format!("{scaled:.0} {prefix}{unit}")
        } else if scaled >= 10.0 {
            format!("{scaled:.1} {prefix}{unit}")
        } else {
            format!("{scaled:.2} {prefix}{unit}")
        }
    } else {
        format!("{val:.2e} {unit}")
    }
}

pub(crate) fn draw_provenance_banner(
    doc: &mut Doc,
    canvas_w: f64,
    y: f64,
    calibrated: bool,
    note: &str,
) {
    let (bg_cls, txt_cls, state, badge) = if calibrated {
        (
            "prov-cal-bg",
            "prov-cal-txt",
            "calibrated",
            ProvenanceTag::CalibratedSim.badge(),
        )
    } else {
        (
            "prov-uncal-bg",
            "prov-uncal-txt",
            "uncalibrated",
            ProvenanceTag::UncalibratedAnalytical.badge(),
        )
    };
    doc.open(
        "g",
        &[("class", &"provenance-banner"), ("data-provenance", &state)],
    );
    doc.leaf(
        "rect",
        &[
            ("class", &bg_cls),
            ("x", &Px(24.0)),
            ("y", &Px(y)),
            ("width", &Px(canvas_w - 48.0)),
            ("height", &Px(28.0)),
            ("rx", &"5"),
        ],
    );
    doc.text_el(
        "text",
        &[("class", &txt_cls), ("x", &Px(36.0)), ("y", &Px(y + 18.0))],
        badge,
    );
    doc.text_el(
        "text",
        &[("class", &"mono"), ("x", &Px(188.0)), ("y", &Px(y + 18.0))],
        note,
    );
    doc.close();
    doc.nl();
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_log_grid_and_axes(
    doc: &mut Doc,
    f: &Frame,
    x_scale: &Log10,
    y_scale: &Log10,
    x_unit: &str,
    y_unit: &str,
    x_title: &str,
    y_title: &str,
) {
    let x_decades = i64::from(x_scale.e1) - i64::from(x_scale.e0);
    let y_decades = i64::from(y_scale.e1) - i64::from(y_scale.e0);
    doc.open("g", &[("class", &"log-grid")]);
    if x_decades > 0 && x_decades <= i64::from(MAX_MINOR_DECADES) {
        for e in x_scale.e0..x_scale.e1 {
            for m in 2..=9 {
                let gx = scale_at_log10(x_scale, f64::from(e) + (m as f64).log10());
                doc.leaf(
                    "line",
                    &[
                        ("class", &"grid-minor"),
                        ("x1", &Px(gx)),
                        ("y1", &Px(f.y1())),
                        ("x2", &Px(gx)),
                        ("y2", &Px(f.y0())),
                    ],
                );
            }
        }
    }
    if y_decades > 0 && y_decades <= i64::from(MAX_MINOR_DECADES) {
        for e in y_scale.e0..y_scale.e1 {
            for m in 2..=9 {
                let gy = scale_at_log10(y_scale, f64::from(e) + (m as f64).log10());
                doc.leaf(
                    "line",
                    &[
                        ("class", &"grid-minor"),
                        ("x1", &Px(f.x0())),
                        ("y1", &Px(gy)),
                        ("x2", &Px(f.x1())),
                        ("y2", &Px(gy)),
                    ],
                );
            }
        }
    }
    let x_step = (x_decades / 12).max(1) as i32;
    let mut xe = x_scale.e0;
    while xe <= x_scale.e1 {
        let gx = scale_at_log10(x_scale, f64::from(xe));
        doc.leaf(
            "line",
            &[
                ("class", &"grid"),
                ("data-decade-x", &xe),
                ("x1", &Px(gx)),
                ("y1", &Px(f.y1())),
                ("x2", &Px(gx)),
                ("y2", &Px(f.y0())),
            ],
        );
        doc.leaf(
            "line",
            &[
                ("class", &"axis"),
                ("x1", &Px(gx)),
                ("y1", &Px(f.y0())),
                ("x2", &Px(gx)),
                ("y2", &Px(f.y0() + 5.0)),
            ],
        );
        doc.text_el(
            "text",
            &[
                ("x", &Px(gx)),
                ("y", &Px(f.y0() + 19.0)),
                ("text-anchor", &"middle"),
            ],
            &format_si_decade(xe, x_unit),
        );
        match xe.checked_add(x_step) {
            Some(next) => xe = next,
            None => break,
        }
    }

    let y_step = (y_decades / 10).max(1) as i32;
    let mut ye = y_scale.e0;
    while ye <= y_scale.e1 {
        let gy = scale_at_log10(y_scale, f64::from(ye));
        doc.leaf(
            "line",
            &[
                ("class", &"grid"),
                ("data-decade-y", &ye),
                ("x1", &Px(f.x0())),
                ("y1", &Px(gy)),
                ("x2", &Px(f.x1())),
                ("y2", &Px(gy)),
            ],
        );
        doc.leaf(
            "line",
            &[
                ("class", &"axis"),
                ("x1", &Px(f.x0() - 5.0)),
                ("y1", &Px(gy)),
                ("x2", &Px(f.x0())),
                ("y2", &Px(gy)),
            ],
        );
        doc.text_el(
            "text",
            &[
                ("x", &Px(f.x0() - 9.0)),
                ("y", &Px(gy + 4.0)),
                ("text-anchor", &"end"),
            ],
            &format_si_decade(ye, y_unit),
        );
        match ye.checked_add(y_step) {
            Some(next) => ye = next,
            None => break,
        }
    }
    doc.leaf(
        "rect",
        &[
            ("class", &"plot-border"),
            ("x", &Px(f.x0())),
            ("y", &Px(f.y1())),
            ("width", &Px(f.x1() - f.x0())),
            ("height", &Px(f.y0() - f.y1())),
        ],
    );
    doc.close();
    doc.nl();

    doc.text_el(
        "text",
        &[
            ("class", &"axis-title"),
            ("x", &Px((f.x0() + f.x1()) * 0.5)),
            ("y", &Px(f.y0() + 38.0)),
            ("text-anchor", &"middle"),
        ],
        x_title,
    );
    let (xt, ym) = (Px(20.0), Px((f.y0() + f.y1()) * 0.5));
    let rot = format_args!("rotate(-90 {xt} {ym})");
    doc.text_el(
        "text",
        &[
            ("class", &"axis-title"),
            ("x", &xt),
            ("y", &ym),
            ("text-anchor", &"middle"),
            ("transform", &rot),
        ],
        y_title,
    );
    doc.nl();
}
