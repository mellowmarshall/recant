use crate::{
    Family::*,
    Loop, PlaneModel, ReferencePlane, Result, inductance,
    peec::round_loss,
    positive,
    rf_cap::{Parasitics, extract},
    sigma, srf,
    strip::{Strip, Z},
};
use serde::{Deserialize, Serialize};
use std::f64::consts::{PI, TAU};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[doc = "Conductor cross-section and electrical environment."]
pub enum Family {
    #[doc = "Single-layer air solenoid with round wire."]
    Air,
    #[doc = "Copper spiral on a printed circuit board."]
    Pcb,
    #[doc = "Round wire spiral in a package."]
    Package,
    #[doc = "Thick copper spiral on oxide over silicon."]
    Chip,
}

impl Family {
    pub(crate) fn round(self) -> bool {
        matches!(self, Air | Package)
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[doc = "Single-layer design with all dimensions in metres."]
pub struct Geometry {
    #[doc = "Fabrication type."]
    pub family: Family,
    #[doc = "Centreline radius of the outer turn."]
    pub radius_m: f64,
    #[doc = "Wire diameter or trace width."]
    pub width_m: f64,
    #[doc = "Wire diameter or trace thickness."]
    pub thickness_m: f64,
    #[doc = "Axial or radial centre spacing."]
    pub pitch_m: f64,
    #[doc = "Complete turns."]
    pub turns: usize,
}

#[derive(Serialize, Debug)]
#[doc = "Port response at 25 degrees Celsius ambient with 10 mA RMS in the winding."]
pub struct Performance {
    #[doc = "Selected design."]
    pub design: Geometry,
    #[doc = "Drive frequency."]
    pub f_hz: f64,
    #[doc = "External inductance."]
    pub l_h: f64,
    #[doc = "Copper resistance at DC."]
    pub r_dc_ohm: f64,
    #[doc = "Copper resistance including skin and proximity effects."]
    pub r_ac_cu_ohm: f64,
    #[doc = "Eddy-current resistance of the reference plane, in ohms. Zero for keep-out."]
    #[serde(skip_serializing_if = "no_plane_loss")]
    pub r_plane_ohm: f64,
    #[doc = "Series resistance including leads, radiation, magnetic substrate and plane losses."]
    pub r_ac_ohm: f64,
    #[doc = "Parallel loss conductance."]
    pub g_loss_s: f64,
    #[doc = "Effective inter-turn capacitance."]
    pub interturn_f: f64,
    #[doc = "Capacitance to the reference plane."]
    pub shield_f: f64,
    #[doc = "Pad and crossover capacitance."]
    pub terminals_f: f64,
    #[doc = "Total electrostatic capacitance."]
    pub c_p_f: f64,
    #[doc = "Damped self-resonance with the full electrostatic load."]
    pub f_srf_hz: f64,
    #[doc = "Winding Q before shunt loading."]
    pub q_winding: f64,
    #[doc = "Port reactance divided by port resistance."]
    pub q_eff: f64,
    #[doc = "Steady-state temperature rise."]
    pub delta_t_k: f64,
    #[doc = "Heat dissipation including substrate losses."]
    pub loss_w: f64,
    #[doc = "Thermal resistance to ambient."]
    pub theta_k_w: f64,
}

fn no_plane_loss(r: &f64) -> bool {
    *r == 0.
}

impl Geometry {
    fn rings(&self) -> Result<Vec<Loop>> {
        if !(2..=16).contains(&self.turns)
            || ![self.radius_m, self.width_m, self.thickness_m, self.pitch_m]
                .into_iter()
                .all(positive)
            || self.pitch_m - self.width_m < 1e-7
            || self.thickness_m > self.width_m
            || (self.family.round() && self.thickness_m != self.width_m)
            || self.thickness_m < 1e-7
            || self.radius_m > 0.1
            || self.pitch_m > 0.1
        {
            return Err("invalid or overlapping turns");
        }
        let mut rings = Vec::new();
        for i in 0..self.turns {
            let offset = i as f64 * self.pitch_m;
            let (radius, z) = if self.family == Air {
                (self.radius_m, offset)
            } else {
                (self.radius_m - offset, 0.)
            };
            if radius < 1.5 * self.width_m
                || (self.family != Air && 2. * radius <= self.pitch_m + self.width_m)
            {
                return Err("collapsed inner radius");
            }
            rings.push(Loop {
                radius,
                z,
                wire: self.width_m / 2.,
            });
        }
        Ok(rings)
    }

    fn theta(&self, length: f64, area: f64) -> f64 {
        let conduction = 12. * 385. * area / length;
        let footprint = length * self.width_m;
        match self.family {
            Air => 1. / (12. * PI * footprint + conduction),
            Package => 1. / (conduction + 0.8 * footprint / 0.25e-3),
            Pcb => 25. + 1. / (conduction + 0.3 * footprint / 1.6e-3),
            Chip => 6e-6 / (1.3 * footprint) + 1. / (4. * 148. * self.radius_m) + 10.,
        }
    }

    fn shunt(&self, c: &Parasitics, w: f64) -> (f64, f64) {
        let loss = w * c.total() * c.loss;
        if self.family != Chip {
            return (loss, w * c.total());
        }
        let c_si = 0.18 * c.shield;
        let g = TAU * 1e9 * c_si * 1.45;
        let b = w * c_si;
        let rs = g / (g * g + b * b);
        let xs = 1. / (w * c.shield) + b / (g * g + b * b);
        let denom = rs * rs + xs * xs;
        (
            loss + rs / denom,
            w * (c.interturn + c.terminals) + xs / denom,
        )
    }
}

fn check_frequency(f: f64) -> Result<()> {
    if !(5e5..=5e8).contains(&f) {
        return Err("frequency outside 500 kHz to 500 MHz");
    }
    Ok(())
}

#[doc = "Compute a candidate response, rejecting operation at or above resonance."]
#[doc = "Assumes a magnetic keep-out. Use evaluate_with_plane for a continuous conductor."]
pub fn evaluate(d: Geometry, f: f64) -> Result<Performance> {
    solve(d, f, 2, ReferencePlane::KeepOut, PlaneModel::DoddDeeds)
}

#[doc = "Evaluate magnetic plane loading with the exact complex Dodd-Deeds slab model."]
#[doc = "Measure height from the lowest winding centreline to the plane surface."]
#[doc = "The plane uses fixed isolated strip or wire currents at each temperature, ignoring"]
#[doc = "plane-induced current redistribution across turns and filaments (which shifts PCB Q"]
#[doc = "by approximately 4.2% to 13.9% across 1 to 500 MHz at 35 um copper, and under 0.3%"]
#[doc = "for the qualified 500 MHz package spiral)."]
pub fn evaluate_with_plane(d: Geometry, f: f64, plane: ReferencePlane) -> Result<Performance> {
    evaluate_with_plane_model(d, f, plane, PlaneModel::DoddDeeds)
}

#[doc = "Evaluate magnetic plane loading with an explicit plane solver model."]
#[doc = "Uses fixed isolated filament currents (ignoring plane-induced current redistribution,"]
#[doc = "which shifts PCB Q by approximately 4.2% to 13.9% across 1 to 500 MHz at 35 um Cu)."]
pub fn evaluate_with_plane_model(
    d: Geometry,
    f: f64,
    plane: ReferencePlane,
    model: PlaneModel,
) -> Result<Performance> {
    match plane {
        ReferencePlane::KeepOut => evaluate(d, f),
        ReferencePlane::SolidCopper { .. } if d.family == Chip => {
            Err("chip geometry already includes a substrate and shield")
        }
        ReferencePlane::SolidCopper { .. } => solve(d, f, 2, plane, model),
    }
}

fn solve(
    d: Geometry,
    f: f64,
    refine: usize,
    plane: ReferencePlane,
    model: PlaneModel,
) -> Result<Performance> {
    check_frequency(f)?;
    let rings = d.rings()?;
    plane.validate(d.thickness_m)?;
    let length = rings.iter().map(|a| TAU * a.radius).sum::<f64>();
    let area = if d.family.round() {
        PI * 0.25 * d.width_m.powi(2)
    } else {
        d.width_m * d.thickness_m
    };
    let w = TAU * f;
    let lambda = 299792458. / f;
    let radiating_area = rings.iter().map(|a| PI * a.radius.powi(2)).sum::<f64>();
    let radiation = 31200. * (radiating_area / lambda.powi(2)).powi(2);
    let theta = d.theta(length, area);
    let (leads, r_contact) = match d.family {
        Air => (4e-3, 0.01),
        Pcb => (d.radius_m + 3.2e-3, 0.01),
        Package => (d.radius_m + 0.5e-3, 0.02),
        Chip => (d.radius_m, 0.04),
    };
    let c = extract(&d, &rings, refine)?;
    let (g, b) = d.shunt(&c, w);
    let external = inductance(&rings)?;
    let correction = if refine > 1 {
        crate::neumann::correction(d, &rings)?
    } else {
        0.
    };
    let strip = (!d.family.round())
        .then(|| Strip::new(&rings, d.width_m, d.thickness_m, f, 8 * refine + 1));
    let unit = [Z { re: 1., im: 0. }; 16];
    let mut temp = 25.;
    for _ in 0..16 {
        let (l, r, loading) = if let Some(strip) = &strip {
            let (l, r, currents) = strip.solve(temp)?;
            (
                l,
                r,
                plane.loading_with_model(&strip.filaments, &currents, f, temp, model)?,
            )
        } else {
            (
                external,
                round_loss(&rings, f, temp)?,
                plane.loading_with_model(&rings, &unit[..rings.len()], f, temp, model)?,
            )
        };
        let l = l + correction - loading.image_h;
        if !positive(l) {
            return Err("non-positive effective inductance");
        }
        let dc = (length + leads) / (area * sigma(temp));
        let cu = (r * (1. + leads / length)).max(dc);
        let x = w * l;
        let eddy = if d.family == Chip {
            0.35 * x * x * (0.7 * d.radius_m).min(380e-6) / (4. * PI * 0.1)
        } else {
            0.
        };
        let series = cu + r_contact + radiation + eddy + loading.loss_ohm;
        let denom = x * x + series * series;
        let resonance = srf(l, c.total(), series)?;
        if resonance <= f {
            return Err("at or above resonance");
        }
        let q = (x / denom - b) / (series / denom + g);
        let heat = 0.01f64.powi(2) * (series - radiation + g * denom);
        let rise = theta * heat;
        if !positive(q) || !positive(rise) || rise >= 155. {
            return Err("invalid loss or thermal runaway");
        }
        if (temp - 25. - rise).abs() < 1e-7 {
            return Ok(Performance {
                design: d,
                f_hz: f,
                l_h: l,
                r_dc_ohm: dc,
                r_ac_cu_ohm: cu,
                r_plane_ohm: loading.loss_ohm,
                r_ac_ohm: series,
                g_loss_s: g,
                interturn_f: c.interturn,
                shield_f: c.shield,
                terminals_f: c.terminals,
                c_p_f: c.total(),
                f_srf_hz: resonance,
                q_winding: x / series,
                q_eff: q,
                delta_t_k: rise,
                loss_w: heat,
                theta_k_w: theta,
            });
        }
        temp = 25. + rise;
    }
    Err("temperature failed to converge")
}

fn candidates(family: Family) -> Vec<Geometry> {
    let (radii, widths, turns, t) = match family {
        Air => (
            [1200., 2500., 5000., 10000., 15000.],
            [200., 500., 1000.],
            [2, 3, 5, 8, 12, 16],
            0.,
        ),
        Pcb => (
            [1500., 2500., 5000., 8000., 12000.],
            [150., 350., 700.],
            [2, 3, 4, 5, 6, 8],
            35.,
        ),
        Package => (
            [300., 500., 750., 1000., 1500.],
            [25., 50., 75.],
            [2, 3, 4, 5, 6, 8],
            0.,
        ),
        Chip => (
            [100., 175., 250., 400., 600.],
            [10., 25., 50.],
            [2, 3, 4, 5, 6, 8],
            5.,
        ),
    };
    let mut all = Vec::new();
    for radius in radii {
        for width in widths {
            for pitch in [1.5, 2.5] {
                for n in turns {
                    let d = Geometry {
                        family,
                        radius_m: radius * 1e-6,
                        width_m: width * 1e-6,
                        thickness_m: if family.round() { width } else { t } * 1e-6,
                        pitch_m: pitch * width * 1e-6,
                        turns: n,
                    };
                    if d.rings().is_ok() {
                        all.push(d);
                    }
                }
            }
        }
    }
    all
}

#[derive(Serialize)]
#[doc = "Search counts and best refined candidate per family."]
pub struct Search {
    #[doc = "Fabrication type."]
    pub family: Family,
    #[doc = "Valid geometries in the grid."]
    pub geometries: usize,
    #[doc = "Coarse designs meeting the threefold margin."]
    pub eligible: usize,
    #[doc = "Number of designs reconsidered on the finer grid."]
    pub refined: usize,
    #[doc = "Highest Q among refined designs that pass all filters."]
    pub best: Option<Performance>,
}

fn eligible(v: &Performance) -> bool {
    let d = v.design;
    let length = TAU
        * d.turns as f64
        * (d.radius_m
            - if d.family == Air {
                0.
            } else {
                0.5 * d.pitch_m * (d.turns - 1) as f64
            });
    let epsilon: f64 = match d.family {
        Air => 1.,
        Pcb => 2.6,
        Package => 3.4,
        Chip => 3.9,
    };
    v.f_srf_hz >= 3. * v.f_hz && length * epsilon.sqrt() * 6. * v.f_hz <= 299792458.
}

#[doc = "Search one construction family with a minimum threefold SRF margin."]
pub fn optimize_family(family: Family, f: f64) -> Result<Search> {
    check_frequency(f)?;
    let grid = candidates(family);
    let mut valid = Vec::new();
    for &d in &grid {
        match solve(d, f, 1, ReferencePlane::KeepOut, PlaneModel::DoddDeeds) {
            Ok(v) if eligible(&v) => valid.push(v),
            Ok(_) | Err("at or above resonance" | "invalid or overdamped resonator") => {}
            Err(e) => return Err(e),
        }
    }
    valid.sort_by(|a, b| b.q_eff.total_cmp(&a.q_eff));
    let mut best: Option<Performance> = None;
    let mut refined = 0;
    for v in valid.iter().take(8) {
        let candidate = solve(
            v.design,
            f,
            2,
            ReferencePlane::KeepOut,
            PlaneModel::DoddDeeds,
        )?;
        refined += 1;
        if eligible(&candidate) && best.as_ref().is_none_or(|b| candidate.q_eff > b.q_eff) {
            best = Some(candidate);
        }
    }
    Ok(Search {
        family,
        geometries: grid.len(),
        eligible: valid.len(),
        refined,
        best,
    })
}

#[doc = "Search each construction independently, with a minimum threefold SRF margin."]
pub fn optimize(f: f64) -> Result<Vec<Search>> {
    check_frequency(f)?;
    let mut output = Vec::with_capacity(4);
    for family in [Air, Pcb, Package, Chip] {
        output.push(optimize_family(family, f)?);
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interturn_clearance() {
        let mut d = Geometry {
            family: Chip,
            radius_m: 1e-4,
            width_m: 1e-7,
            thickness_m: 1e-7,
            pitch_m: 2e-7,
            turns: 2,
        };
        assert!(d.rings().is_ok());
        d.pitch_m = d.pitch_m.next_down();
        assert!(d.rings().is_err());
    }
}
