//! Complex ABCD chain with current referenced against the direction of travel.
//! A state just after tap k advances by T(k+1) S to the next loaded node.
//! Thus M_half = T(0) S T(n-1) S ... T(1) S acts on column vectors.

use super::{RtwoConfig, TapLoad};
use crate::photonic::Complex;

pub(super) fn div(x: Complex, y: Complex) -> Complex {
    crate::delivery::div(x.into(), y.into()).into()
}

/// Principal square root. Compute the smaller component by division to
/// retain small line losses when the argument approaches the negative axis.
fn sqrt(z: Complex) -> Complex {
    let big = (0.5 * z.norm() + 0.5 * z.re.abs()).sqrt();
    if big == 0.0 {
        Complex::zero()
    } else if z.re >= 0.0 {
        Complex::new(big, z.im / (2.0 * big))
    } else {
        Complex::new(z.im.abs() / (2.0 * big), big.copysign(z.im))
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Matrix {
    pub a: Complex,
    pub b: Complex,
    pub c: Complex,
    pub d: Complex,
}

impl Matrix {
    pub fn line(cfg: &RtwoConfig, omega: f64) -> (Complex, Complex) {
        let z = Complex::new(cfg.r_per_m, omega * cfg.l_per_m);
        let y = Complex::new(cfg.g_per_m, omega * cfg.c_per_m);
        let p = sqrt(z * y).scale(cfg.segment_m);
        let z0 = sqrt(div(z, y));
        (p, z0)
    }

    pub fn segment(cfg: &RtwoConfig, omega: f64) -> Result<Self, &'static str> {
        let (p, z0) = Self::line(cfg, omega);
        Self::propagate(p, z0)
    }

    pub fn propagate(p: Complex, z0: Complex) -> Result<Self, &'static str> {
        let (sin, cos) = p.im.sin_cos();
        let (sh, ch) = (p.re.sinh(), p.re.cosh());
        let a = Complex::new(ch * cos, sh * sin);
        let s = Complex::new(sh * cos, ch * sin);
        Self {
            a,
            b: z0 * s,
            c: div(s, z0),
            d: a,
        }
        .checked()
    }

    fn shunt(tap: TapLoad, omega: f64) -> Self {
        Self {
            a: Complex::one(),
            b: Complex::zero(),
            c: Complex::new(tap.g_s, omega * tap.c_f),
            d: Complex::one(),
        }
    }

    fn product(self, rhs: Self) -> Self {
        Self {
            a: self.a * rhs.a + self.b * rhs.c,
            b: self.a * rhs.b + self.b * rhs.d,
            c: self.c * rhs.a + self.d * rhs.c,
            d: self.c * rhs.b + self.d * rhs.d,
        }
    }

    fn checked(self) -> Result<Self, &'static str> {
        let det = self.a * self.d - self.b * self.c;
        if (det - Complex::one()).norm() <= 1e-12 {
            Ok(self)
        } else {
            Err("ill-conditioned RTWO transfer matrix")
        }
    }

    pub fn advance(self, v: Complex, i: Complex) -> (Complex, Complex) {
        (self.a * v + self.b * i, self.c * v + self.d * i)
    }

    /// h ± sqrt(h² − 1). Use the equivalent discriminant (a−d)²/4 + bc
    /// near −I, where subtracting 1 would discard the relative phase.
    fn roots(self) -> (Complex, Complex) {
        let h = (self.a + self.d).scale(0.5);
        let diff = (self.a - self.d).scale(0.5);
        let delta = sqrt(diff * diff + self.b * self.c);
        (h + delta, h - delta)
    }

    pub fn forward(self) -> Result<Complex, &'static str> {
        let (x, y) = self.roots();
        let root = match x.norm().total_cmp(&y.norm()) {
            std::cmp::Ordering::Less => x,
            std::cmp::Ordering::Greater => y,
            std::cmp::Ordering::Equal if x.im < y.im => x,
            _ => y,
        };
        if (x * y - Complex::one()).norm() <= 1e-12 && root.norm() <= 1.0 + 1e-12 {
            Ok(root)
        } else {
            Err("unresolved passive Floquet root")
        }
    }

    /// Pick the less cancellation-prone equation for the current at V = 1.
    pub fn current(self, lambda: Complex) -> Complex {
        if (lambda - self.a).norm() >= (lambda - self.d).norm() {
            div(lambda - self.a, self.b)
        } else {
            div(self.c, lambda - self.d)
        }
    }
}

pub(super) fn steps(cfg: &RtwoConfig, omega: f64) -> Result<Vec<Matrix>, &'static str> {
    let segment = Matrix::segment(cfg, omega)?;
    cfg.taps
        .iter()
        .cycle()
        .skip(1)
        .take(cfg.taps.len())
        .map(|&tap| Matrix::shunt(tap, omega).product(segment).checked())
        .collect()
}

pub(super) fn chain(steps: &[Matrix]) -> Result<Matrix, &'static str> {
    steps[1..]
        .iter()
        .fold(steps[0], |acc, m| m.product(acc))
        .checked()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::TAU;

    #[test]
    fn reciprocal_segments_shunts_and_half_lap() {
        let mut cfg = RtwoConfig::default();
        cfg.taps[2].c_f *= 1.28;
        cfg.taps[3].g_s *= 2.0;
        for f in [1e6, 5e9, 12.3e9, 20e9] {
            let w = TAU * f;
            let cells = steps(&cfg, w).unwrap();
            let half = chain(&cells).unwrap();
            for m in [
                Matrix::segment(&cfg, w).unwrap(),
                Matrix::shunt(cfg.taps[0], w),
                half,
            ] {
                assert!((m.a * m.d - m.b * m.c - Complex::one()).norm() < 1e-12);
                let (x, y) = m.roots();
                assert!((x * y - Complex::one()).norm() < 1e-12);
            }
            let lambda = half.forward().unwrap();
            let i = half.current(lambda);
            let (v_end, i_end) = cells
                .iter()
                .fold((Complex::one(), i), |(v, i), m| m.advance(v, i));
            assert!((v_end - lambda).norm() < 1e-12);
            assert!((i_end - i * lambda).norm() < 1e-12);
        }
    }
}
