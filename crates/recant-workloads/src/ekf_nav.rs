//! The navigation model for the [`ekf`](crate::ekf) kernel: a 2-D
//! constant-velocity target tracked by range and bearing from a known
//! beacon (the glider/AUV acoustic-fix case).
//!
//! # Process model
//!
//! State x = [p_x, p_y, v_x, v_y] (metres, metres per second), sample
//! period T. Each axis is the continuous white-noise acceleration model
//! with power spectral density q (Bar-Shalom, Li and Kirubarajan,
//! *Estimation with Applications to Tracking and Navigation*, 2001,
//! §6.2.2), discretized exactly:
//!
//! ```text
//! p' = p + T·v,  v' = v                F = [ I  T·I ; 0  I ]
//! Q (per axis, on [p, v]) = q · [ T³/3  T²/2 ; T²/2  T ]
//! ```
//!
//! There is no control input.
//!
//! # Measurement model
//!
//! With the beacon at b = (b_x, b_y), d_x = p_x − b_x, d_y = p_y − b_y and
//! ρ = √(d_x² + d_y²) (computed as `d_x.hypot(d_y)`):
//!
//! ```text
//! h(x) = [ ρ, atan2(d_y, d_x) ]          (range, bearing in (−π, π])
//! H    = [ d_x/ρ    d_y/ρ    0  0 ]
//!        [ −d_y/ρ²  d_x/ρ²   0  0 ]
//! R    = diag(σ_ρ², σ_θ²)
//! ```
//!
//! The model is undefined at the beacon (ρ = 0).
//!
//! # Angle-wrapped innovation
//!
//! The bearing innovation is wrapped into [−π, π) (π here is the f64
//! constant `PI`): first r = a − 2π·⌊(a + π) / 2π⌋; then, because rounding
//! can leave r just below the interval (for a = the f64 just below π,
//! a + π rounds to 2π and r ≈ −π − 4.4e−16), r += 2π if r < −π. Rounding
//! never left r at or above π in a search of 1.3·10⁸ inputs next to odd
//! multiples of π with |a| up to 10⁸, so there is no upper correction.
//! So a measured bearing of −π + ε against a predicted π − ε gives the
//! small innovation 2ε, not 2ε − 2π. The range innovation is plain
//! subtraction.

use alloc::vec;
use alloc::vec::Vec;

use crate::ekf::Model;
use crate::matrix::Mat;
use core::f64::consts::PI;

/// a wrapped into [−π, π): a − 2π·⌊(a + π)/2π⌋, plus 2π if rounding
/// left it below −π (module docs).
pub fn wrap_angle(a: f64) -> f64 {
    let mut r = a - 2.0 * PI * ((a + PI) / (2.0 * PI)).floor();
    if r < -PI {
        r += 2.0 * PI;
    }
    r
}

/// The constant-velocity, range-bearing model (module docs).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RangeBearingCv {
    /// Sample period T (s).
    pub dt: f64,
    /// Acceleration noise power spectral density q (m²/s³).
    pub q: f64,
    /// Beacon position (b_x, b_y) (m).
    pub beacon: [f64; 2],
    /// Range noise standard deviation σ_ρ (m).
    pub sigma_range: f64,
    /// Bearing noise standard deviation σ_θ (rad).
    pub sigma_bearing: f64,
}

impl RangeBearingCv {
    fn offsets(&self, x: &[f64]) -> (f64, f64) {
        (x[0] - self.beacon[0], x[1] - self.beacon[1])
    }
}

impl Model for RangeBearingCv {
    fn n(&self) -> usize {
        4
    }

    fn f(&self, x: &[f64], _u: &[f64]) -> Vec<f64> {
        let t = self.dt;
        vec![x[0] + t * x[2], x[1] + t * x[3], x[2], x[3]]
    }

    fn jac_f(&self, _x: &[f64], _u: &[f64]) -> Mat {
        let t = self.dt;
        Mat::from_rows(&[
            &[1.0, 0.0, t, 0.0],
            &[0.0, 1.0, 0.0, t],
            &[0.0, 0.0, 1.0, 0.0],
            &[0.0, 0.0, 0.0, 1.0],
        ])
    }

    fn q(&self) -> Mat {
        let t = self.dt;
        let (a, b, c) = (self.q * t * t * t / 3.0, self.q * t * t / 2.0, self.q * t);
        Mat::from_rows(&[
            &[a, 0.0, b, 0.0],
            &[0.0, a, 0.0, b],
            &[b, 0.0, c, 0.0],
            &[0.0, b, 0.0, c],
        ])
    }

    fn h(&self, x: &[f64]) -> Vec<f64> {
        let (dx, dy) = self.offsets(x);
        vec![dx.hypot(dy), dy.atan2(dx)]
    }

    fn jac_h(&self, x: &[f64]) -> Mat {
        let (dx, dy) = self.offsets(x);
        let rho = dx.hypot(dy);
        let rho2 = rho * rho;
        Mat::from_rows(&[
            &[dx / rho, dy / rho, 0.0, 0.0],
            &[-dy / rho2, dx / rho2, 0.0, 0.0],
        ])
    }

    fn r(&self) -> Mat {
        Mat::diag(&[
            self.sigma_range * self.sigma_range,
            self.sigma_bearing * self.sigma_bearing,
        ])
    }

    fn innovation(&self, z: &[f64], zhat: &[f64]) -> Vec<f64> {
        vec![z[0] - zhat[0], wrap_angle(z[1] - zhat[1])]
    }
}
