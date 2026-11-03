//! The range-bearing EKF of [`ekf_nav`](crate::ekf_nav) in fixed point,
//! for the integer Recant-Core (no FPU): the bit-exact golden model. The
//! state is Q16.16, the covariance path Q32.32. Arithmetic is
//! [`q16`](crate::q16) (one rounding rule: exact wide value, rounded once
//! half up; overflow is an error), matrices are [`qmatrix`](crate::qmatrix)
//! (exact accumulation, one rounding per entry), range and bearing are
//! [`cordic`](crate::cordic).
//!
//! # Operation order
//!
//! The same sequence as [`ekf`](crate::ekf), so the two filters can be
//! compared step by step (formats in brackets):
//!
//! ```text
//! predict:  x ← F·x [Q16];  P ← ((F·P)·Fᵀ) ⊕ Q [Q32]
//! update:   (ρ, θ) = cordic::vector(p_x − b_x, p_y − b_y)  [Q16]
//!           H = [ d_x/ρ  d_y/ρ  0  0 ; −d_y/ρ²  d_x/ρ²  0  0 ]  [Q32]
//!           y = [ z_ρ − ρ,  wrap(z_θ − θ) ]  [Q16]
//!           B = H·P;  S = (B·Hᵀ) ⊕ R;  K = solve_spd(S, B)ᵀ  [Q32]
//!           x ← x ⊕ (K·y) [Q16];  A = I ⊖ (K·H) [Q32]
//!           P ← ((A·P)·Aᵀ) ⊕ ((K·R)·Kᵀ)  [Q32]   (Joseph form)
//! ```
//!
//! P is never symmetrized; only the lower triangle of S is read. x ← F·x
//! is one product per entry (p + T·v rounded once). Each H entry is one
//! exact quotient of the Q16.16 inputs rounded once to Q32.32
//! (d_x·2^32/ρ and −d_y·2^48/ρ² in raw units).
//!
//! # Range-only fallback
//!
//! The bearing row is used iff
//!
//! - ρ ≥ [`RHO_MIN`] = 1 m, and
//! - H_θ, B = H·P and S = (B·Hᵀ) ⊕ R (with both rows) are all in range.
//!
//! Otherwise the step is the same update with the range row alone:
//! H = H_ρ (1 × 4), y = (z_ρ − ρ), R = (R_ρρ), so B = H_ρ·P,
//! S = (B·H_ρᵀ) ⊕ R_ρρ and the rest as above; an overflow there is an
//! error. [`UpdateQ16::bearing_used`] says which update ran. At ρ = 0
//! (the estimate exactly on the beacon) neither row is defined: the step
//! is "no measurement update", x and P stay as predicted and
//! [`UpdateQ16::range_used`] is false (the innovation is empty, S is
//! 0 × 0, K is 4 × 0). The next prediction moves the estimate off the
//! beacon unless its velocity is 0, in which case it stays (a filter at
//! rest on the beacon takes no measurement until it is re-initialized).
//! With Q32.32 the bearing
//! part only overflows when P is near its own limit (a correlated P of
//! 1.6·10⁹ m² at 1 m), so in practice the fallback is the 1 m rule. A gate
//! on the prior bearing variance was tried and rejected: starting 4 m from
//! the beacon with σ = 5 m, range-only updates left the Monte Carlo NEES
//! in the thousands for 140 steps, while the full update (as the f64 EKF)
//! is consistent within 20 steps.
//!
//! # Units, scaling and ranges
//!
//! - State x = [p_x, p_y, v_x, v_y] in metres and m/s, Q16.16: positions
//!   and velocities in (−32768, 32768) with resolution 1.5·10⁻⁵.
//! - P, Q, R, S, K, A, H in SI units (m², m²/s, m²/s², rad), Q32.32: each
//!   entry below 2^31 ≈ 2.1·10⁹ in magnitude with resolution 2.3·10⁻¹⁰.
//!   So σ up to 46 km (m/s), and with no measurements P grows as
//!   P_pp ≈ q·t³/3 until it reaches 2^31 m² at t = (3·2^31/q)^⅓: 91 min
//!   at q = 0.04 m²/s³, 2.4 h at q = 0.01 (P_vv = q·t stays small).
//! - Measurement z = [range (m), bearing (rad, in [−π, π))], Q16.16;
//!   offsets d = p − b need |d_x|, |d_y| < 32768 m and ρ < 32768 m.
//! - Model constants are converted once from f64
//!   ([`RangeBearingQ16::from_f64`]); the filter never uses floats.
//!
//! Any result outside these ranges (other than in the bearing part, which
//! falls back) is [`Q16Error::Overflow`], and the filter state, x and P,
//! is left unchanged.
//!
//! # Caller's rules
//!
//! An error leaves the state unchanged, so an error from [`EkfQ16::predict`]
//! repeats on every later call: after the documented outage (P_pp past
//! 2^31 m², 90.6 min at q = 0.04) or once a position (or p + T·v) leaves
//! ±32768 m. The caller must then act before predicting again:
//!
//! - covariance out of range: re-initialize, x from a fix (or the last
//!   estimate) and P from a stated prior that fits (σ ≤ 46 km);
//! - position out of range: re-origin, subtracting the same Q16.16 offset
//!   from p_x, p_y and the beacon (exact), which changes no difference the
//!   filter uses; P is unchanged.
//!
//! An update error leaves the predicted state, and the filter can go on
//! predicting.
//!
//! # Where precision is lost
//!
//! - Model constants: one rounding each, 2.3·10⁻¹⁰ (Q, R) or 1.5·10⁻⁵
//!   (F, beacon).
//! - The state and the innovation are Q16.16: the K·y update rounds to
//!   1.5·10⁻⁵ m (m/s) per step.
//! - Bearing: CORDIC is within about 0.63 LSB (10⁻⁵ rad) of atan2 for
//!   |d| ≥ 1 m, and the wrap's circle is 0.833 LSB short of 2π
//!   ([`q16`](crate::q16)). Range: within 0.51 LSB.
//! - The covariance path rounds each entry to 2.3·10⁻¹⁰ once per product.

use alloc::vec;
use alloc::vec::Vec;

use crate::cordic::vector;
#[cfg(feature = "std")]
use crate::ekf::Model;
#[cfg(feature = "std")]
use crate::ekf_nav::RangeBearingCv;
#[cfg(feature = "std")]
use crate::q16::from_f64;
use crate::q16::{Q16Error, add, narrow, round_div, sub, wrap_angle};
use crate::qmatrix::{Fmt, QMat};

/// The smallest range for a bearing update: 1 m (Q16.16).
pub const RHO_MIN: i32 = 1 << 16;

/// The Q16.16 / Q32.32 range-bearing constant-velocity model (module docs).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RangeBearingQ16 {
    /// The transition matrix F (Q16.16).
    pub f: QMat,
    /// The process noise covariance Q (Q32.32).
    pub q: QMat,
    /// The measurement noise covariance R (Q32.32, m² and rad²).
    pub r: QMat,
    /// The beacon position (m, Q16.16).
    pub beacon: [i32; 2],
}

/// The predicted measurement [ρ, θ], H_ρ and H_θ if it is used.
pub type Predicted = ([i32; 2], QMat, Option<QMat>);

/// The measurement rows of one update: H, y, R, B = H·P and S.
struct Rows {
    h: QMat,
    y: Vec<i32>,
    r: QMat,
    b: QMat,
    s: QMat,
}

impl RangeBearingQ16 {
    #[cfg(feature = "std")]
    /// The model with the constants of `m` rounded to their formats.
    pub fn from_f64(m: &RangeBearingCv) -> Result<Self, Q16Error> {
        Ok(Self {
            f: QMat::from_f64(&m.jac_f(&[], &[]), Fmt::Q16)?,
            q: QMat::from_f64(&m.q(), Fmt::Q32)?,
            r: QMat::from_f64(&m.r(), Fmt::Q32)?,
            beacon: [from_f64(m.beacon[0])?, from_f64(m.beacon[1])?],
        })
    }

    /// The predicted measurement [ρ, θ] (Q16.16 m, rad) and the Jacobian
    /// rows H_ρ and, if ρ ≥ RHO_MIN and it fits, H_θ (Q32.32); `None` at
    /// ρ = 0, where neither row is defined.
    pub fn h(&self, x: &[i32]) -> Result<Option<Predicted>, Q16Error> {
        let dx = sub(x[0], self.beacon[0])?;
        let dy = sub(x[1], self.beacon[1])?;
        let polar = vector(dx, dy);
        let rho = narrow(i128::from(polar.magnitude))?;
        if rho == 0 {
            return Ok(None);
        }
        let (dx, dy, r) = (i128::from(dx), i128::from(dy), i128::from(rho));
        let q32 = |n: i128, d: i128| Fmt::Q32.fit(round_div(n, d)?);
        let h_rho = QMat::from_rows(Fmt::Q32, &[&[q32(dx << 32, r)?, q32(dy << 32, r)?, 0, 0]])?;
        let h_theta = if rho >= RHO_MIN {
            let row = [q32(-(dy << 48), r * r), q32(dx << 48, r * r)];
            match row {
                [Ok(a), Ok(b)] => Some(QMat::from_rows(Fmt::Q32, &[&[a, b, 0, 0]])?),
                _ => None,
            }
        } else {
            None
        };
        Ok(Some(([rho, polar.angle], h_rho, h_theta)))
    }

    /// The innovation [z_ρ − ρ, wrap(z_θ − θ)] (Q16.16 m, rad).
    pub fn innovation(&self, z: &[i32; 2], zhat: &[i32; 2]) -> Result<[i32; 2], Q16Error> {
        Ok([sub(z[0], zhat[0])?, wrap_angle(sub(z[1], zhat[1])?)])
    }

    /// The rows of the update at x with prior P (module docs: the bearing
    /// row only if ρ ≥ RHO_MIN and it fits).
    fn rows(&self, x: &[i32], p: &QMat, z: &[i32; 2]) -> Result<Option<Rows>, Q16Error> {
        let Some((zhat, h_rho, h_theta)) = self.h(x)? else {
            return Ok(None);
        };
        let y = self.innovation(z, &zhat)?;
        if let Some(h_theta) = h_theta {
            let h = QMat::from_rows(Fmt::Q32, &[h_rho.as_slice(), h_theta.as_slice()])?;
            if let Ok(b) = h.mul(p, Fmt::Q32)
                && let Ok(s) = b.mul(&h.t(), Fmt::Q32).and_then(|v| v.add(&self.r))
            {
                let (y, r) = (y.to_vec(), self.r.clone());
                return Ok(Some(Rows { h, y, r, b, s }));
            }
        }
        let r = QMat::from_rows(Fmt::Q32, &[&[self.r[(0, 0)]]])?;
        let b = h_rho.mul(p, Fmt::Q32)?;
        let s = b.mul(&h_rho.t(), Fmt::Q32)?.add(&r)?;
        Ok(Some(Rows {
            h: h_rho,
            y: vec![y[0]],
            r,
            b,
            s,
        }))
    }
}

/// The quantities of one update, for consistency checks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateQ16 {
    /// The innovation y (Q16.16 m and rad; the range alone if the bearing
    /// was not used).
    pub innovation: Vec<i32>,
    /// The innovation covariance S (Q32.32).
    pub s: QMat,
    /// The gain K (Q32.32).
    pub gain: QMat,
    /// Whether the range was used: false only at ρ = 0, where there was
    /// no measurement update (module docs).
    pub range_used: bool,
    /// Whether the bearing was used (module docs).
    pub bearing_used: bool,
}

/// The filter state: estimate x (Q16.16) and covariance P (Q32.32).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EkfQ16 {
    /// The state estimate [p_x, p_y, v_x, v_y].
    pub x: Vec<i32>,
    /// The estimate covariance.
    pub p: QMat,
}

impl EkfQ16 {
    /// A filter with prior mean `x` and Q32.32 covariance `p` (4 states).
    pub fn new(x: Vec<i32>, p: QMat) -> Self {
        assert_eq!(x.len(), 4, "4 states");
        assert_eq!((p.rows(), p.cols(), p.fmt()), (4, 4, Fmt::Q32), "P shape");
        Self { x, p }
    }

    /// The prediction step (module docs); on error the state is unchanged.
    pub fn predict(&mut self, m: &RangeBearingQ16) -> Result<(), Q16Error> {
        let x = column(&m.f.mul(&QMat::col(&self.x), Fmt::Q16)?);
        let fp = m.f.mul(&self.p, Fmt::Q32)?;
        let p = fp.mul(&m.f.t(), Fmt::Q32)?.add(&m.q)?;
        (self.x, self.p) = (x, p);
        Ok(())
    }

    /// The update step with measurement `z` = [range, bearing] (module
    /// docs); on error the state is unchanged. At ρ = 0 there is no
    /// measurement update.
    pub fn update(&mut self, m: &RangeBearingQ16, z: &[i32; 2]) -> Result<UpdateQ16, Q16Error> {
        let Some(Rows { h, y, r, b, s }) = m.rows(&self.x, &self.p, z)? else {
            return Ok(UpdateQ16 {
                innovation: Vec::new(),
                s: QMat::zeros(0, 0, Fmt::Q32),
                gain: QMat::zeros(4, 0, Fmt::Q32),
                range_used: false,
                bearing_used: false,
            });
        };
        let gain = s.solve_spd(&b)?.t();
        let dx = column(&gain.mul(&QMat::col(&y), Fmt::Q16)?);
        let x = self
            .x
            .iter()
            .zip(dx)
            .map(|(&a, d)| add(a, d))
            .collect::<Result<Vec<_>, _>>()?;
        let a = QMat::identity(4, Fmt::Q32).sub(&gain.mul(&h, Fmt::Q32)?)?;
        let joseph = a.mul(&self.p, Fmt::Q32)?.mul(&a.t(), Fmt::Q32)?;
        let krk = gain.mul(&r, Fmt::Q32)?.mul(&gain.t(), Fmt::Q32)?;
        let p = joseph.add(&krk)?;
        (self.x, self.p) = (x, p);
        Ok(UpdateQ16 {
            range_used: true,
            bearing_used: y.len() == 2,
            innovation: y,
            s,
            gain,
        })
    }
}

/// The entries of a Q16.16 column vector.
fn column(v: &QMat) -> Vec<i32> {
    v.as_slice().iter().map(|&a| a as i32).collect()
}
