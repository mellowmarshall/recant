use crate::{MU0, Result, positive, sigma};
use std::f64::consts::{PI, TAU};

#[doc = "Copper skin depth in metres at the specified temperature in degrees Celsius."]
pub fn skin_depth(freq_hz: f64, temp_c: f64) -> Result<f64> {
    let depth = (PI * freq_hz * MU0 * sigma(temp_c)).sqrt().recip();
    if !positive(freq_hz) || !positive(depth) || !(-100.0..=200.).contains(&temp_c) {
        return Err("invalid copper operating point");
    }
    Ok(depth)
}

pub(crate) fn strand_factors(diameter: f64, f: f64, temp: f64) -> Result<(f64, f64)> {
    let x = 0.5 * diameter / skin_depth(f, temp)?;
    if x < 1e-3 {
        return Ok((1. + x.powi(4) / 48., x.powi(4) / 4.));
    }
    if x > 1e4 {
        return Err("strand too large for skin model");
    }
    let mut re = 0.;
    let mut im = 0.;
    for n in (1..=(2. * x + 32.) as usize).rev() {
        let a = 2. * n as f64 - re;
        let b = -im;
        let k = -2. * x * x / (a * a + b * b);
        re = k * b;
        im = k * a;
    }
    Ok(((-x * x * im / (re * re + im * im)).max(1.), (-re).max(0.)))
}

#[derive(Debug, Clone, Copy)]
#[doc = "Coaxial circular filament with a round cross-section, in metres."]
pub struct Loop {
    #[doc = "Turn centreline radius."]
    pub radius: f64,
    #[doc = "Axial position."]
    pub z: f64,
    #[doc = "Wire radius."]
    pub wire: f64,
}

fn elliptic(a: Loop, b: Loop) -> (f64, f64, f64) {
    let d2 = (a.radius + b.radius).powi(2) + (a.z - b.z).powi(2);
    let m = 4. * a.radius * b.radius / d2;
    let mut u = 1.;
    let mut v = (((a.radius - b.radius).powi(2) + (a.z - b.z).powi(2)) / d2).sqrt();
    let mut loss = m * 0.5;
    let mut scale = 1.;
    for _ in 0..16 {
        let c = (u - v) * 0.5;
        if c < 1e-16 {
            break;
        }
        loss += scale * c * c;
        scale *= 2.;
        (u, v) = ((u + v) * 0.5, (u * v).sqrt());
    }
    let k = PI / (2. * u);
    (k, k * (1. - loss), m)
}

pub(crate) fn mutual(a: Loop, b: Loop) -> f64 {
    let (k, e, m) = elliptic(a, b);
    MU0 * (a.radius * b.radius / m).sqrt() * ((2. - m) * k - 2. * e)
}

impl Loop {
    pub(crate) fn external(self) -> f64 {
        MU0 * self.radius * ((8. * self.radius / self.wire).ln() - 2.)
    }

    pub(crate) fn field_at(self, b: Loop) -> (f64, f64) {
        let (k, e, _) = elliptic(self, b);
        let r = self.radius;
        let s = b.radius;
        let z = b.z - self.z;
        let d = (r - s).powi(2) + z * z;
        let scale = 1. / (TAU * (r + s).hypot(z));
        (
            scale * z / s * (-k + (r * r + s * s + z * z) / d * e),
            scale * (k + (r * r - s * s - z * z) / d * e),
        )
    }
}

#[doc = "High-frequency external inductance in H from the Neumann integral over coaxial turns."]
pub fn inductance(turns: &[Loop]) -> Result<f64> {
    if turns.is_empty() || turns.len() > 1024 {
        return Err("invalid turn count");
    }
    let mut l = 0.;
    for (i, &a) in turns.iter().enumerate() {
        if !positive(a.radius) || !positive(a.wire) || !a.z.is_finite() || a.radius <= a.wire {
            return Err("invalid loop");
        }
        l += a.external();
        for &b in &turns[..i] {
            if (a.radius - b.radius).hypot(a.z - b.z) <= a.wire + b.wire {
                return Err("overlapping turns");
            }
            l += 2. * mutual(a, b);
        }
    }
    if !positive(l) {
        return Err("invalid inductance");
    }
    Ok(l)
}

pub(crate) fn round_loss(turns: &[Loop], f: f64, temp: f64) -> Result<f64> {
    let mut r = 0.;
    for (i, &a) in turns.iter().enumerate() {
        let (fr, gr) = strand_factors(2. * a.wire, f, temp)?;
        let mut h = [0., 0.];
        for (j, &b) in turns.iter().enumerate() {
            if i != j {
                let (x, z) = b.field_at(a);
                h[0] += x;
                h[1] += z;
            }
        }
        r += TAU * a.radius / sigma(temp)
            * (fr / (PI * a.wire.powi(2)) + 4. * PI * gr * (h[0] * h[0] + h[1] * h[1]));
    }
    Ok(r)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bessel_ratio() {
        let (fr, gr) = strand_factors(2. * skin_depth(1e6, 25.).unwrap(), 1e6, 25.).unwrap();
        assert!((fr - 1.0204923888556225).abs() < 1e-12);
        assert!((gr - 0.2244102659209807).abs() < 1e-12);
    }
    #[test]
    fn neumann_quadrature() {
        let a = Loop {
            radius: 0.01,
            z: 0.,
            wire: 0.0002,
        };
        let b = Loop {
            radius: 0.007,
            z: 0.003,
            ..a
        };
        let integral = (0..4096)
            .map(|i| {
                let cos = (TAU * i as f64 / 4096.).cos();
                cos / (a.radius.powi(2) + b.radius.powi(2) - 2. * a.radius * b.radius * cos
                    + b.z.powi(2))
                .sqrt()
            })
            .sum::<f64>()
            * TAU
            / 4096.;
        let m = MU0 * 0.5 * a.radius * b.radius * integral;
        assert!((mutual(a, b) / m - 1.).abs() < 1e-12);
    }
}
