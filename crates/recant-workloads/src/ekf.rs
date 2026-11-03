//! A generic extended Kalman filter (EKF) step in f64, on small dense
//! matrices (n ≤ 16 states, a few measurements), with the Joseph-form
//! covariance update. The concrete navigation model is in
//! [`ekf_nav`](crate::ekf_nav).
//!
//! # The filter
//!
//! A [`Model`] gives the state transition x' = f(x, u) with Jacobian
//! F = ∂f/∂x, the process noise covariance Q, the measurement z = h(x) + v
//! with Jacobian H = ∂h/∂x, the measurement noise covariance R, and the
//! innovation z ⊖ ẑ (plain subtraction unless the model wraps angles).
//! The textbook EKF (Bar-Shalom, Li and Kirubarajan, *Estimation with
//! Applications to Tracking and Navigation*, 2001, ch. 5 and ch. 10) is:
//!
//! ```text
//! predict:  x ← f(x, u)                 (F taken at the old x)
//!           P ← F·P·Fᵀ + Q
//! update:   y = z ⊖ h(x)                (H taken at the predicted x)
//!           S = H·P·Hᵀ + R
//!           K = P·Hᵀ·S⁻¹                (computed as Pᵀ·Hᵀ·S⁻¹, below)
//!           x ← x + K·y
//!           P ← (I − K·H)·P·(I − K·H)ᵀ + K·R·Kᵀ      (Joseph form)
//! ```
//!
//! # Numerical policy
//!
//! The model is the exact sequence of matrix operations below, so a
//! hardware build can reproduce it bit for bit given the same `f`, `h`,
//! Jacobians and noise matrices (products are [`Mat::mul`], summing in
//! index order; ⊕ and ⊖ are elementwise f64 addition and subtraction):
//!
//! ```text
//! predict:  F  = jac_f(x, u);  x ← f(x, u)
//!           P  ← ((F·P)·Fᵀ) ⊕ Q
//! update:   H  = jac_h(x);  y = innovation(z, h(x))
//!           B  = H·P                       (m × n)
//!           S  = (B·Hᵀ) ⊕ R
//!           X  = solve_spd(S, B)           (Cholesky of the lower triangle
//!                                           of S, then forward and back
//!                                           substitution per column of B)
//!           K  = Xᵀ                        (= Pᵀ·Hᵀ·S⁻¹, in exact arithmetic)
//!           x ← x ⊕ (K·y)
//!           A  = I ⊖ (K·H)
//!           P  ← ((A·P)·Aᵀ) ⊕ ((K·R)·Kᵀ)   (Joseph form)
//! ```
//!
//! - K is never formed from an explicit S⁻¹. The solve gives
//!   K = (S⁻¹·H·P)ᵀ = Pᵀ·Hᵀ·S⁻¹, which is the textbook P·Hᵀ·S⁻¹ only
//!   because P is symmetric in exact arithmetic. In floating point the
//!   computed P is not exactly symmetric (its two triangles can differ in
//!   the last bits), and it is **not symmetrized**: P is used exactly as
//!   computed, so the gain is the Pᵀ form above. Only the lower triangle
//!   of S is read.
//! - The covariance update is the Joseph form, which is a sum of two
//!   symmetric positive semidefinite terms for *any* gain, so rounding in K
//!   cannot make P indefinite, unlike the short form (I − K·H)·P.
//! - [`Ekf::update`] returns `None` and leaves the state unchanged when the
//!   Cholesky factorization of S fails (S not positive definite in f64).

use alloc::vec::Vec;

use crate::matrix::Mat;

/// A process and measurement model for the [`Ekf`].
pub trait Model {
    /// State dimension n.
    fn n(&self) -> usize;
    /// The transition f(x, u).
    fn f(&self, x: &[f64], u: &[f64]) -> Vec<f64>;
    /// The transition Jacobian ∂f/∂x at (x, u), n × n.
    fn jac_f(&self, x: &[f64], u: &[f64]) -> Mat;
    /// The process noise covariance Q, n × n.
    fn q(&self) -> Mat;
    /// The predicted measurement h(x), length m.
    fn h(&self, x: &[f64]) -> Vec<f64>;
    /// The measurement Jacobian ∂h/∂x at x, m × n.
    fn jac_h(&self, x: &[f64]) -> Mat;
    /// The measurement noise covariance R, m × m.
    fn r(&self) -> Mat;
    /// The innovation z ⊖ ẑ; plain subtraction unless overridden.
    fn innovation(&self, z: &[f64], zhat: &[f64]) -> Vec<f64> {
        z.iter().zip(zhat).map(|(a, b)| a - b).collect()
    }
}

/// The quantities of one update, for consistency checks.
#[derive(Clone, Debug, PartialEq)]
pub struct Update {
    /// The innovation y = z ⊖ h(x⁻).
    pub innovation: Vec<f64>,
    /// The innovation covariance S = H·P⁻·Hᵀ + R.
    pub s: Mat,
    /// The gain K = P⁻·Hᵀ·S⁻¹.
    pub gain: Mat,
}

/// The filter state: estimate x and covariance P.
#[derive(Clone, Debug, PartialEq)]
pub struct Ekf {
    /// The state estimate.
    pub x: Vec<f64>,
    /// The estimate covariance.
    pub p: Mat,
}

impl Ekf {
    /// A filter with prior mean `x` and covariance `p`.
    pub fn new(x: Vec<f64>, p: Mat) -> Self {
        assert!(x.len() <= 16, "at most 16 states");
        assert_eq!((p.rows(), p.cols()), (x.len(), x.len()), "P shape");
        Self { x, p }
    }

    /// The prediction step (module docs).
    pub fn predict<M: Model>(&mut self, model: &M, u: &[f64]) {
        assert_eq!(model.n(), self.x.len(), "model size");
        let f = model.jac_f(&self.x, u);
        self.x = model.f(&self.x, u);
        self.p = f.mul(&self.p).mul(&f.t()).add(&model.q());
    }

    /// The update step with measurement `z` (module docs); `None`, with the
    /// state unchanged, if S is not positive definite.
    pub fn update<M: Model>(&mut self, model: &M, z: &[f64]) -> Option<Update> {
        assert_eq!(model.n(), self.x.len(), "model size");
        let h = model.jac_h(&self.x);
        let innovation = model.innovation(z, &model.h(&self.x));
        let r = model.r();
        let hp = h.mul(&self.p);
        let s = hp.mul(&h.t()).add(&r);
        let gain = s.solve_spd(&hp)?.t();
        let dx = gain.mul_vec(&innovation);
        for (xi, d) in self.x.iter_mut().zip(dx) {
            *xi += d;
        }
        let a = Mat::identity(self.x.len()).sub(&gain.mul(&h));
        self.p = a.mul(&self.p).mul(&a.t()).add(&gain.mul(&r).mul(&gain.t()));
        Some(Update {
            innovation,
            s,
            gain,
        })
    }
}

/// A linear-Gaussian [`Model`]: f(x, u) = F·x, h(x) = H·x, constant Q and
/// R, no input. With it the EKF is exactly the Kalman filter.
#[derive(Clone, Debug, PartialEq)]
pub struct LinearModel {
    /// The transition matrix F.
    pub f: Mat,
    /// The process noise covariance Q.
    pub q: Mat,
    /// The measurement matrix H.
    pub h: Mat,
    /// The measurement noise covariance R.
    pub r: Mat,
}

impl Model for LinearModel {
    fn n(&self) -> usize {
        self.f.rows()
    }
    fn f(&self, x: &[f64], _u: &[f64]) -> Vec<f64> {
        self.f.mul_vec(x)
    }
    fn jac_f(&self, _x: &[f64], _u: &[f64]) -> Mat {
        self.f.clone()
    }
    fn q(&self) -> Mat {
        self.q.clone()
    }
    fn h(&self, x: &[f64]) -> Vec<f64> {
        self.h.mul_vec(x)
    }
    fn jac_h(&self, _x: &[f64]) -> Mat {
        self.h.clone()
    }
    fn r(&self) -> Mat {
        self.r.clone()
    }
}
