//! Deterministic pseudo-noise for the EKF tests: the Numerical Recipes LCG
//! s ← 1664525·s + 1013904223 (mod 2^32), uniform u = (⌊s / 2^8⌋ + ½) / 2^24
//! in (0, 1), and the Box–Muller transform z = √(−2 ln u₁)·cos(2π u₂) on
//! two consecutive uniforms (the sine branch is discarded), giving one
//! standard normal per two LCG steps.

use core::f64::consts::PI;

/// The generator state.
pub struct Gauss(pub u32);

impl Gauss {
    fn uniform(&mut self) -> f64 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (f64::from(self.0 >> 8) + 0.5) / 16_777_216.0
    }

    /// One standard normal sample.
    pub fn normal(&mut self) -> f64 {
        let (u1, u2) = (self.uniform(), self.uniform());
        (-2.0 * u1.ln()).sqrt() * (2.0 * PI * u2).cos()
    }
}
