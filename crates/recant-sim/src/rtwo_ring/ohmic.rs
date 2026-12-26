use super::matrix::{Matrix, div};
use super::{Complex, RtwoConfig};

fn sinhc(x: f64) -> f64 {
    if x == 0.0 { 1.0 } else { x.sinh() / x }
}

fn complex_sinhc(z: Complex) -> Complex {
    if z.norm() < 1e-3 {
        let square = z * z;
        return Complex::one() + square.scale(1.0 / 6.0) + (square * square).scale(1.0 / 120.0);
    }
    let (sin, cos) = z.im.sin_cos();
    div(Complex::new(z.re.sinh() * cos, z.re.cosh() * sin), z)
}

pub(super) struct Integrals {
    midpoint: Matrix,
    z0: Complex,
    gain: f64,
    plus: f64,
    minus: f64,
    interference: Complex,
}

impl Integrals {
    pub fn new(cfg: &RtwoConfig, omega: f64, alpha_half: f64) -> Result<Self, &'static str> {
        let (p, z0) = Matrix::line(cfg, omega);
        let gain = alpha_half / cfg.taps.len() as f64;
        Ok(Self {
            midpoint: Matrix::propagate(p.scale(0.5), z0)?,
            z0,
            gain,
            plus: sinhc(gain + p.re),
            minus: sinhc(gain - p.re),
            interference: complex_sinhc(Complex::new(gain, p.im)),
        })
    }

    pub fn cell(
        &self,
        cfg: &RtwoConfig,
        k: usize,
        v: Complex,
        i: Complex,
        end_v: Complex,
    ) -> (f64, f64) {
        let (vm, im) = self.midpoint.advance(v, i);
        let plus = (vm + self.z0 * im).scale(0.5);
        let minus = (vm - self.z0 * im).scale(0.5);
        let waves = self.plus * plus.norm_sq() + self.minus * minus.norm_sq();
        let cross = 2.0 * (plus * minus.conj() * self.interference).re;
        let length = cfg.segment_m * ((2 * k + 1) as f64 * self.gain).exp();
        let vv = length * (waves + cross);
        let ii = length * (waves - cross) / self.z0.norm_sq();
        let tap = cfg.taps[(k + 1) % cfg.taps.len()];
        let end_sq = end_v.norm_sq() * (2.0 * (k + 1) as f64 * self.gain).exp();
        let stored = cfg.l_per_m * ii + cfg.c_per_m * vv + tap.c_f * end_sq;
        let dissipated = cfg.r_per_m * ii + cfg.g_per_m * vv + tap.g_s * end_sq;
        (stored / 4.0, dissipated / 2.0)
    }
}
