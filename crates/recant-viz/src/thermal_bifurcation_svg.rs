#![doc = "Equilibria and feedback gain for a 3D electro-thermal-optical stack."]

use crate::VizError;
use crate::chart::{self, Frame, Mark};
use crate::markup::{Doc, Px};
use crate::panel::{Axis, begin_panel, frame, invalid, label, limit, short, text};

/// A failed solve is a diagnostic, never part of the equilibrium line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stability {
    /// Converged equilibrium below all three limits.
    Stable,
    /// Last observation from a failed solve.
    ThermalRunaway,
}

/// A resistance sweep sample, with its solve outcome.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ThermalPoint {
    /// Thermal resistance in kelvin per watt.
    pub r_th_k_per_w: f64,
    /// Junction temperature in kelvin.
    pub junction_k: f64,
    /// Dimensionless R_th · dP/dT at this junction temperature.
    pub loop_gain: f64,
    /// Outcome of the equilibrium solve.
    pub state: Stability,
}

/// One ordered sweep, including a stable sample at the nominal resistance.
#[derive(Clone, Debug, PartialEq)]
pub struct TierCurve {
    /// Number of tiers (1, 2, 4 or 8).
    pub tiers: u8,
    /// Increasing thermal resistance, without duplicates.
    pub points: Vec<ThermalPoint>,
}

/// The limiting stack sets a common operating envelope for all curves.
#[derive(Clone, Debug, PartialEq)]
pub struct ThermalBifurcation {
    /// Ambient and stack conditions.
    pub label: String,
    /// Junction temperature ceiling in kelvin.
    pub t_max_k: f64,
    /// Onset of the excluded region in kelvin per watt.
    pub r_crit_k_per_w: f64,
    /// Operating resistance shared by all tier sweeps, in kelvin per watt.
    pub nominal_r_th_k_per_w: f64,
    /// One curve per selected tier count.
    pub curves: Vec<TierCurve>,
}

impl TierCurve {
    fn name(&self) -> String {
        format!(
            "{} tier{}",
            self.tiers,
            if self.tiers == 1 { "" } else { "s" }
        )
    }

    fn slot(&self) -> usize {
        [0, 5, 6, 1][self.tiers.trailing_zeros() as usize]
    }

    pub(super) fn nominal(&self, r: f64) -> Option<&ThermalPoint> {
        self.points
            .iter()
            .find(|p| p.r_th_k_per_w == r && p.state == Stability::Stable)
    }
}

impl ThermalBifurcation {
    pub(super) fn canonical(&self) -> Result<Self, VizError> {
        label(&self.label, "thermal label")?;
        if self.curves.is_empty() {
            return Err(VizError::EmptySeries("tier curves"));
        }
        limit(self.curves.len(), 4)?;
        let nominal = self.nominal_r_th_k_per_w;
        let crit = self.r_crit_k_per_w;
        if ![self.t_max_k, nominal, crit]
            .iter()
            .all(|v| v.is_finite() && *v > 0.0)
            || nominal >= crit
        {
            return Err(invalid(
                "thermal envelope",
                "expected positive limits and nominal R_th below R_crit",
            ));
        }
        for curve in &self.curves {
            limit(curve.points.len(), 4096)?;
            if curve.points.is_empty() {
                return Err(VizError::EmptySeries("thermal samples"));
            }
        }
        let mut data = self.clone();
        data.curves.sort_by_key(|c| c.tiers);
        let mut previous = 0;
        for curve in &mut data.curves {
            if !matches!(curve.tiers, 1 | 2 | 4 | 8) || curve.tiers == previous {
                return Err(invalid(
                    "tiers",
                    "expected distinct 1, 2, 4 or 8 tier stacks",
                ));
            }
            previous = curve.tiers;
            let mut last = 0.0;
            for point in &mut curve.points {
                point.loop_gain += 0.0;
                let ThermalPoint {
                    r_th_k_per_w: r,
                    junction_k: t,
                    loop_gain: g,
                    state,
                } = *point;
                if !r.is_finite()
                    || r <= last
                    || !t.is_finite()
                    || t <= 0.0
                    || !g.is_finite()
                    || g < 0.0
                {
                    return Err(invalid(
                        "thermal sample",
                        "expected increasing positive R_th, positive T_j and nonnegative gain",
                    ));
                }
                if state == Stability::Stable && (g >= 1.0 || r >= crit || t >= self.t_max_k) {
                    return Err(invalid(
                        "stable point",
                        "gain, resistance or temperature at or above its limit",
                    ));
                }
                last = r;
            }
            if curve.nominal(nominal).is_none() {
                return Err(invalid("nominal R_th", "missing stable sample"));
            }
            let first = curve.points[0];
            if curve
                .points
                .iter()
                .all(|p| p.junction_k == first.junction_k)
                || curve.points.iter().all(|p| p.loop_gain == first.loop_gain)
            {
                return Err(invalid("thermal curve", "zero temperature or gain span"));
            }
        }
        Ok(data)
    }
}

fn boundaries(doc: &mut Doc, f: &Frame, x: Axis, data: &ThermalBifurcation, panel: usize) {
    let fold = x.at(data.r_crit_k_per_w);
    doc.leaf(
        "rect",
        &[
            ("x", &Px(fold)),
            ("y", &Px(f.y1())),
            ("width", &Px(f.x1() - fold)),
            ("height", &Px(f.y0() - f.y1())),
            ("fill", &"var(--flag)"),
            ("fill-opacity", &"0.11"),
            ("data-region", &"ThermalRunaway"),
        ],
    );
    for (series, value, class) in [
        ("r-crit", data.r_crit_k_per_w, "flag dash"),
        ("r-nominal", data.nominal_r_th_k_per_w, "axis dash"),
    ] {
        let cx = Px(x.at(value));
        chart::datum(
            doc,
            "line",
            &[
                ("x1", &cx),
                ("x2", &cx),
                ("y1", &Px(f.y1())),
                ("y2", &Px(f.y0())),
                ("class", &class),
            ],
            series,
            panel,
            value,
            &format!("{series} = {value} K/W"),
        );
    }
}

fn plot(doc: &mut Doc, data: &ThermalBifurcation, gain: bool) {
    let (f, name, title, threshold) = if gain {
        (frame(385.0, 589.0), "gain", "Feedback gain G", 1.0)
    } else {
        (
            frame(117.0, 321.0),
            "junction-k",
            "Junction temperature (K)",
            data.t_max_k,
        )
    };
    let read = |p: &ThermalPoint| if gain { p.loop_gain } else { p.junction_k };
    let points = data.curves.iter().flat_map(|c| &c.points);
    let x_min = points
        .clone()
        .map(|p| p.r_th_k_per_w)
        .fold(f64::MAX, f64::min);
    let crit = data.r_crit_k_per_w;
    let x_max = crit + (crit - x_min) / 6.0;
    let x = Axis::new(
        points
            .clone()
            .map(|p| p.r_th_k_per_w)
            .chain([x_max.min(f64::MAX)]),
        f.x0(),
        f.x1(),
    );
    let base = if gain { 0.0 } else { threshold };
    let y = Axis::new(points.map(read).chain([base, threshold]), f.y0(), f.y1());
    chart::y_axis(doc, &f, &y.nice_ticks(6), title);
    chart::x_axis(
        doc,
        &f,
        &x.nice_ticks(6),
        if gain {
            "Thermal resistance R_th (K/W)"
        } else {
            ""
        },
    );
    let panel = usize::from(gain);
    boundaries(doc, &f, x, data, panel);
    let cy = Px(y.at(threshold));
    chart::datum(
        doc,
        "line",
        &[
            ("x1", &Px(f.x0())),
            ("x2", &Px(f.x1())),
            ("y1", &cy),
            ("y2", &cy),
            ("class", &"flag dash"),
        ],
        if gain { "gain-limit" } else { "t-max" },
        0,
        threshold,
        &format!("{title} limit = {threshold}"),
    );
    let heading = if gain {
        "G = R_th × dP/dT     /     Instability at G = 1.0".into()
    } else {
        format!(
            "T_j     /     Thermal ceiling T_max = {} K",
            short(threshold)
        )
    };
    text(doc, f.x0(), f.y1() - 15.0, "ink", &heading);
    text(
        doc,
        652.0,
        f.y1() - 15.0,
        "ink",
        &format!("ThermalRunaway     /     R_crit = {} K/W", short(crit)),
    );
    for curve in &data.curves {
        let slot = curve.slot();
        let position = |p: &ThermalPoint| (x.at(p.r_th_k_per_w), y.at(read(p)));
        for segment in curve.points.split(|p| p.state != Stability::Stable) {
            if segment.len() > 1 {
                chart::polyline(doc, slot, &segment.iter().map(position).collect::<Vec<_>>());
            }
        }
        let series = format!("{name}-{}", curve.tiers);
        let stack = curve.name();
        for (i, p) in curve.points.iter().enumerate() {
            let (cx, cy) = position(p);
            let r = p.r_th_k_per_w;
            let value = read(p);
            let class = if p.state == Stability::Stable {
                "m"
            } else {
                "o"
            };
            chart::datum(
                doc,
                "circle",
                &[
                    ("cx", &Px(cx)),
                    ("cy", &Px(cy)),
                    ("r", &if r == data.nominal_r_th_k_per_w { 5 } else { 3 }),
                    ("class", &format!("{class}{slot}")),
                    ("data-r-th-k-per-w", &r),
                    ("data-tiers", &curve.tiers),
                    ("data-state", &format!("{:?}", p.state)),
                ],
                &series,
                i,
                value,
                &format!("{stack} · {:?} · {r} K/W · {title} = {value}", p.state),
            );
        }
    }
}

fn margins(doc: &mut Doc, data: &ThermalBifurcation) {
    let r = data.nominal_r_th_k_per_w;
    text(
        doc,
        28.0,
        663.0,
        "title",
        &format!("Stability margin at nominal R_th = {} K/W", short(r)),
    );
    text(doc, 496.0, 663.0, "ink", "G");
    text(doc, 584.0, 663.0, "ink", "1 − G");
    text(doc, 811.0, 663.0, "", "Remaining margin");
    for (i, curve) in data.curves.iter().enumerate() {
        let y = 692.0 + 24.0 * i as f64;
        let point = curve.nominal(r).expect("validated nominal sample");
        let g = point.loop_gain;
        let margin = 1.0 - g;
        text(doc, 28.0, y, "ink", &curve.name());
        text(
            doc,
            163.0,
            y,
            "",
            &format!("T_j = {} K", short(point.junction_k)),
        );
        text(doc, 496.0, y, "", &short(g));
        text(doc, 584.0, y, "ink", &margin.to_string());
        let top = Px(y - 10.0);
        doc.leaf(
            "rect",
            &[
                ("x", &811),
                ("y", &top),
                ("width", &176),
                ("height", &10),
                ("class", &"q0"),
            ],
        );
        chart::datum(
            doc,
            "rect",
            &[
                ("x", &811),
                ("y", &top),
                ("width", &Px(176.0 * margin)),
                ("height", &10),
                ("fill", &format!("var(--s{})", curve.slot())),
                ("data-tiers", &curve.tiers),
                ("data-r-th-k-per-w", &r),
            ],
            "stability-margin",
            i,
            margin,
            &format!("1 − {g} = {margin}"),
        );
    }
}

pub(super) fn draw(data: &ThermalBifurcation) -> String {
    let mut doc = begin_panel(
        "thermal-bifurcation",
        692.0 + 24.0 * data.curves.len() as f64,
        "3D electro-thermal-optical stability",
        &data.label,
    );
    let names: Vec<_> = data.curves.iter().map(TierCurve::name).collect();
    let key: Vec<_> = data
        .curves
        .iter()
        .zip(&names)
        .map(|(c, n)| (c.slot(), n.as_str(), Mark::Dot))
        .collect();
    chart::legend(&mut doc, 28.0, 69.0, &key);
    text(
        &mut doc,
        481.0,
        73.0,
        "",
        "Solid dots are stable. Open dots mark failed solves. Large dots mark nominal R_th.",
    );
    plot(&mut doc, data, false);
    plot(&mut doc, data, true);
    margins(&mut doc, data);
    doc.finish()
}

/// Draw both panels from the same validated samples. Each tier accepts
/// up to 4,096 strictly increasing resistances and exactly one nominal point.
pub fn render_thermal_bifurcation_svg(data: &ThermalBifurcation) -> Result<String, VizError> {
    Ok(draw(&data.canonical()?))
}
