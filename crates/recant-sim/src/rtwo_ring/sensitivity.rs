use super::matrix::{Matrix, div};
use super::{Complex, RtwoConfig, RtwoMetrics};
use std::f64::consts::{PI, TAU};
use std::ops::{Add, Div, Mul, Sub};

/// Complex value and directional derivative along the uniform line's
/// temperature-dependent resonance. Real quantities have zero imaginary part.
#[derive(Clone, Copy)]
struct Jet(Complex, Complex);

impl Add for Jet {
    type Output = Self;
    fn add(self, b: Self) -> Self {
        Self(self.0 + b.0, self.1 + b.1)
    }
}

impl Sub for Jet {
    type Output = Self;
    fn sub(self, b: Self) -> Self {
        Self(self.0 - b.0, self.1 - b.1)
    }
}

impl Mul for Jet {
    type Output = Self;
    fn mul(self, b: Self) -> Self {
        Self(self.0 * b.0, self.1 * b.0 + self.0 * b.1)
    }
}

impl Div for Jet {
    type Output = Self;
    fn div(self, b: Self) -> Self {
        let value = div(self.0, b.0);
        Self(value, div(self.1 - value * b.1, b.0))
    }
}

impl Jet {
    fn real(v: f64, d: f64) -> Self {
        Self(Complex::new(v, 0.0), Complex::new(d, 0.0))
    }

    fn re(self) -> Self {
        Self::real(self.0.re, self.1.re)
    }

    fn conj(self) -> Self {
        Self(self.0.conj(), self.1.conj())
    }

    fn square_norm(self) -> Self {
        (self * self.conj()).re()
    }

    fn scale(self, a: f64) -> Self {
        Self(self.0.scale(a), self.1.scale(a))
    }

    fn hyperbolic(self) -> (Self, Self) {
        let (s, c) = self.0.im.sin_cos();
        let (sh, ch) = (self.0.re.sinh(), self.0.re.cosh());
        let sinh = Complex::new(sh * c, ch * s);
        let cosh = Complex::new(ch * c, sh * s);
        (Self(sinh, cosh * self.1), Self(cosh, sinh * self.1))
    }

    fn sinhc(self) -> Self {
        if self.0.norm() < 1e-3 {
            let x2 = self * self;
            Self::real(1.0, 0.0) + x2.scale(1.0 / 6.0) + (x2 * x2).scale(1.0 / 120.0)
        } else {
            self.hyperbolic().0 / self
        }
    }
}

/// Differentiate the same uniform Ohmic mode used by the spatial clock.
/// With one cell per period, cosh(u) = trace(cell)/2 and Im(u) = π/n.
/// Implicit differentiation fixes the phase while R and frequency vary.
pub(crate) fn inverse_q_slope(
    cfg: &RtwoConfig,
    mode: &RtwoMetrics,
    dr_dt: f64,
) -> Result<f64, &'static str> {
    let tap = cfg.taps[0];
    if cfg.taps.iter().any(|&t| t != tap) {
        return Err("clock sensitivity requires a uniform RTWO line");
    }
    let n = cfg.taps.len() as f64;
    let u = Complex::new(mode.alpha_half / n, PI / n);
    let sinh_u = Jet(u, Complex::zero()).hyperbolic().0.0;
    let w = TAU * mode.f_osc_hz;
    let (p, z0) = Matrix::line(cfg, w);
    let cell = |dr: f64, dw: f64| {
        let admittance = |g, c: f64| Jet(Complex::new(g, w * c), Complex::new(0.0, dw * c));
        let z = Jet(
            Complex::new(cfg.r_per_m, w * cfg.l_per_m),
            Complex::new(dr, dw * cfg.l_per_m),
        );
        let y = admittance(cfg.g_per_m, cfg.c_per_m);
        let propagation = Jet(p, div((z * y).1.scale(0.5 * cfg.segment_m.powi(2)), p));
        let impedance = Jet(z0, div((z / y).1.scale(0.5), z0));
        let (s, c) = propagation.hyperbolic();
        let trace = c + (s * impedance * admittance(tap.g_s, tap.c_f)).scale(0.5);
        (propagation, impedance, div(trace.1, sinh_u))
    };
    let dw = -cell(dr_dt, 0.0).2.im / cell(0.0, 1.0).2.im;
    let (p, z0, du) = cell(dr_dt, dw);
    let u = Jet(u, Complex::new(du.re, 0.0));
    let (su, cu) = u.scale(0.5).hyperbolic();
    let (sp, cp) = p.scale(0.5).hyperbolic();
    let v = cu / cp;
    let zi = su.scale(-1.0) / sp;
    let plus = (v + zi).scale(0.5);
    let minus = (v - zi).scale(0.5);
    let gain = u.re();
    let waves = (gain + p.re()).sinhc() * plus.square_norm()
        + (gain - p.re()).sinhc() * minus.square_norm();
    let cross = (plus * minus.conj() * (gain + (p - p.re())).sinhc())
        .re()
        .scale(2.0);
    let vv = (waves + cross).scale(cfg.segment_m);
    let ii = (waves - cross).scale(cfg.segment_m) / z0.square_norm();
    let energy =
        (ii.scale(cfg.l_per_m) + vv.scale(cfg.c_per_m) + Jet::real(tap.c_f, 0.0)).scale(0.25);
    let loss =
        (ii * Jet::real(cfg.r_per_m, dr_dt) + vv.scale(cfg.g_per_m) + Jet::real(tap.g_s, 0.0))
            .scale(0.5);
    let inverse = loss / (Jet::real(w, dw) * energy);
    if !inverse.1.is_finite() {
        return Err("unresolved RTWO clock sensitivity");
    }
    Ok(inverse.1.re)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rtwo_ring::solve_rtwo;

    #[test]
    fn derivative_tracks_retuned_uniform_mode() {
        for scale in [0.75, 1.0, 1.5] {
            let mut line = RtwoConfig::default();
            line.r_per_m *= scale;
            let mode = solve_rtwo(&line).unwrap();
            let slope = inverse_q_slope(&line, &mode, 1.0).unwrap();
            let sample = |dr| {
                let mut varied = line.clone();
                varied.r_per_m += dr;
                solve_rtwo(&varied).unwrap().q_ohmic.unwrap().recip()
            };
            let centered = (sample(0.1) - sample(-0.1)) / 0.2;
            assert!((slope - centered).abs() < 1e-13, "{slope} {centered}");
        }
    }
}
