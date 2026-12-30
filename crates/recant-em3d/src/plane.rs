mod dodd_deeds;

use crate::{Loop, MU0, Result, peec::mutual, positive, sigma, skin_depth, strip::Z};
use std::f64::consts::{PI, TAU};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[doc = "Electromagnetic solver used for a continuous conducting reference plane."]
pub enum PlaneModel {
    #[doc = "Exact analytical complex Dodd-Deeds reflection integral for a finite-thickness slab."]
    DoddDeeds,
    #[doc = "Strong-screening Leontovich surface-impedance and receded-image approximation."]
    Leontovich,
}

#[derive(Clone, Copy, Debug, PartialEq)]
#[doc = "Magnetic boundary below the winding. Electric loading stays fixed."]
pub enum ReferencePlane {
    #[doc = "No continuous conductor under the winding."]
    KeepOut,
    #[doc = "Infinite nonmagnetic copper slab evaluated with the exact complex Dodd-Deeds reflection integral."]
    SolidCopper {
        #[doc = "Distance from the lowest turn centreline to the upper surface in metres (0.1 µm to 1 m)."]
        height_m: f64,
        #[doc = "Copper thickness in metres (10 nm to 10 mm)."]
        thickness_m: f64,
    },
}

#[derive(Default)]
pub(crate) struct Loading {
    pub image_h: f64,
    pub loss_ohm: f64,
}

impl ReferencePlane {
    pub(crate) fn validate(self, winding_thickness: f64) -> Result<()> {
        if let Self::SolidCopper {
            height_m,
            thickness_m,
        } = self
            && (!(1e-7..=1.).contains(&height_m)
                || height_m <= 0.5 * winding_thickness
                || !(1e-8..=0.01).contains(&thickness_m))
        {
            return Err("invalid copper plane height, clearance or thickness");
        }
        Ok(())
    }

    pub(crate) fn loading_with_model(
        self,
        rings: &[Loop],
        currents: &[Z],
        f: f64,
        temp: f64,
        model: PlaneModel,
    ) -> Result<Loading> {
        let Self::SolidCopper {
            height_m,
            thickness_m,
        } = self
        else {
            return Ok(Loading::default());
        };
        if !positive(height_m) || !positive(thickness_m) || !positive(f) {
            return Err("invalid copper plane height, thickness or frequency");
        }
        match model {
            PlaneModel::DoddDeeds => {
                dodd_deeds::loading(rings, currents, height_m, thickness_m, f, temp)
            }
            PlaneModel::Leontovich => {
                let (resistance, recession) = surface(thickness_m, f, temp)?;
                let omega_mu = TAU * f * MU0;
                let impedance = resistance.hypot(omega_mu * recession);
                if !(0.0..=0.15).contains(&(impedance / (omega_mu * height_m))) {
                    return Err("reference plane outside strong-screening Leontovich regime");
                }
                let field = Field { rings, currents };
                let image_h = field.image(height_m + recession);
                let loss_ohm = resistance * field.integral(height_m)?;
                if !positive(image_h) || !positive(loss_ohm) {
                    return Err("invalid image or plane loss");
                }
                Ok(Loading { image_h, loss_ohm })
            }
        }
    }
}

fn surface(thickness: f64, f: f64, temp: f64) -> Result<(f64, f64)> {
    let delta = skin_depth(f, temp)?;
    let x = thickness / delta;
    let rs = 1. / (sigma(temp) * delta);
    if x >= 20. {
        return Ok((rs, 0.5 * delta));
    }
    if x < 1e-3 {
        return Ok((rs / x * (1. + 4. * x.powi(4) / 45.), thickness / 3.));
    }
    let y = 2. * x;
    let scale = 1. / (y.cosh() - y.cos());
    let re = (y.sinh() + y.sin()) * scale;
    let im = (y.sinh() - y.sin()) * scale;
    Ok((rs * re, 0.5 * delta * im))
}

struct Field<'a> {
    rings: &'a [Loop],
    currents: &'a [Z],
}

fn small_coupling_series(a: Loop, b: Loop) -> Option<(f64, f64)> {
    let z = b.z - a.z;
    let d2 = a.radius.powi(2) + b.radius.powi(2) + z * z;
    let x = 2. * a.radius * b.radius / d2;
    if x >= 0.001 {
        return None;
    }
    let x2 = x * x;
    let scale = a.radius.powi(2) * b.radius / (d2 * d2.sqrt());
    let m = 0.5 * PI * MU0 * scale * b.radius * (1. + x2 * (15. / 32. + x2 * 315. / 1024.));
    let hr = 0.75 * z * scale / d2 * (1. + x2 * (35. / 32. + x2 * 1155. / 1024.));
    Some((m, hr))
}

impl Field<'_> {
    fn image(&self, h: f64) -> f64 {
        let mut m = 0.;
        for (i, &a) in self.rings.iter().enumerate() {
            let ci = self.currents[i];
            for (j, &b) in self.rings[..=i].iter().enumerate() {
                let cj = self.currents[j];
                let weight = ci.re * cj.re + ci.im * cj.im;
                let mirror = Loop {
                    z: -b.z - 2. * h,
                    ..b
                };
                let coupling =
                    small_coupling_series(a, mirror).map_or_else(|| mutual(a, mirror), |(m, _)| m);
                m += if i == j { 1. } else { 2. } * weight * coupling;
            }
        }
        m
    }

    fn density(&self, h: f64, radius: f64) -> f64 {
        let probe = Loop {
            radius,
            z: -h,
            wire: 0.,
        };
        let mut radial = Z::default();
        for (&ring, current) in self.rings.iter().zip(self.currents) {
            let hr = 2.
                * small_coupling_series(ring, probe)
                    .map_or_else(|| ring.field_at(probe).0, |(_, hr)| hr);
            radial.re += current.re * hr;
            radial.im += current.im * hr;
        }
        TAU * radius * (radial.re.powi(2) + radial.im.powi(2))
    }

    fn integral(&self, h: f64) -> Result<f64> {
        let mut radii: Vec<_> = self.rings.iter().map(|a| a.radius).collect();
        radii.sort_by(f64::total_cmp);
        radii.dedup();
        let outer = radii[radii.len() - 1];
        let end = outer + outer.max(h);
        radii.insert(0, 0.);
        radii.push(end);
        let mut edges = radii.clone();
        for pair in radii.windows(2) {
            let (left, right) = (pair[0], pair[1]);
            let mut step = h;
            while step < right - left {
                edges.extend([left + step, right - step]);
                step *= 2.;
            }
        }
        edges.sort_by(f64::total_cmp);
        edges.dedup();
        let integrate = |n| {
            let mut sum = gauss(0., 1., n, |u| self.density(h, end / u) * end / u.powi(2));
            for edge in edges.windows(2) {
                sum += gauss(edge[0], edge[1], n, |r| self.density(h, r));
            }
            sum
        };
        let mut previous = integrate(1);
        for n in [2, 4, 8, 16] {
            let next = integrate(n);
            if positive(next) && (next - previous).abs() <= 1e-8 * next {
                return Ok(next);
            }
            previous = next;
        }
        Err("plane field quadrature did not converge")
    }
}

fn gauss(a: f64, b: f64, panels: usize, f: impl Fn(f64) -> f64) -> f64 {
    let half = (b - a) / (2. * panels as f64);
    let mut sum = 0.;
    for i in 0..panels {
        let mid = a + (2 * i + 1) as f64 * half;
        for (node, weight) in [
            (0.1834346424956498, 0.362683783378362),
            (0.525532409916329, 0.3137066458778873),
            (0.7966664774136267, 0.2223810344533745),
            (0.9602898564975363, 0.1012285362903763),
        ] {
            let offset = node * half;
            sum += weight * (f(mid - offset) + f(mid + offset));
        }
    }
    half * sum
}

#[cfg(test)]
mod tests;
