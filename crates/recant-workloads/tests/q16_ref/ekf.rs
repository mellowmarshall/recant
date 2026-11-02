//! The matrix and EKF part of the i128 reference (see `round.rs`):
//! matrices as `Vec<Vec<i128>>` whose formats are implicit (Q16.16 for F,
//! x and y; Q32.32 for everything on the covariance path), every value
//! range-checked where the docs round it, wide sums by checked arithmetic.

use crate::cordic_ref::{polar, quantize};
use crate::round::{rnd, wrap};
use crate::scalar::{fit, sqrt_nearest};
use recant_workloads::ekf::Model;
use recant_workloads::ekf_nav::RangeBearingCv;

/// A dense matrix held in i128.
pub type M = Vec<Vec<i128>>;

/// v if it is an i64 value (Q32.32 range).
fn fit64(v: i128) -> Option<i128> {
    i64::try_from(v).is_ok().then_some(v)
}

/// start − Σ a·b, or `None` if a wide value leaves i128.
fn dot(start: i128, mut terms: impl Iterator<Item = (i128, i128)>) -> Option<i128> {
    terms.try_fold(start, |s, (a, b)| s.checked_sub(a.checked_mul(b)?))
}

/// The product a·b, each exact entry divided by 2^shift, rounded once
/// and range-checked as Q32.32 (`wide`) or Q16.16.
fn mul(a: &M, b: &M, shift: u32, wide: bool) -> Option<M> {
    let mut out = vec![vec![0; b[0].len()]; a.len()];
    for (i, row) in out.iter_mut().enumerate() {
        for (j, v) in row.iter_mut().enumerate() {
            // The running sum in k order, each partial sum checked.
            let sum = (0..b.len())
                .try_fold(0i128, |s, k| s.checked_add(a[i][k].checked_mul(b[k][j])?))?;
            let r = if shift == 0 {
                sum
            } else {
                rnd(sum, 1 << shift)?
            };
            *v = if wide { fit64(r)? } else { fit(r)? };
        }
    }
    Some(out)
}

/// The transpose.
fn tr(a: &M) -> M {
    (0..a[0].len())
        .map(|j| a.iter().map(|r| r[j]).collect())
        .collect()
}

/// a + s·b, exact and range-checked as Q32.32 (`wide`) or Q16.16.
fn axpy(a: &M, s: i128, b: &M, wide: bool) -> Option<M> {
    let f = |v: i128| if wide { fit64(v) } else { fit(v) };
    a.iter()
        .zip(b)
        .map(|(ra, rb)| ra.iter().zip(rb).map(|(x, y)| f(x + s * y)).collect())
        .collect()
}

/// The Q32.32 identity.
fn eye(n: usize) -> M {
    (0..n)
        .map(|i| (0..n).map(|j| if i == j { 1 << 32 } else { 0 }).collect())
        .collect()
}

/// X with S·X = B by Cholesky of the lower triangle, forward and back
/// substitution, each value one exact quantity rounded once.
pub fn solve(s: &M, b: &M) -> Option<M> {
    let w = 1i128 << 32;
    let n = s.len();
    let mut l = vec![vec![0i128; n]; n];
    for j in 0..n {
        let d = dot(s[j][j] * w, (0..j).map(|k| (l[j][k], l[j][k])))?;
        if d <= 0 {
            return None;
        }
        l[j][j] = fit64(sqrt_nearest(d as u128) as i128)?;
        for i in j + 1..n {
            let num = dot(s[i][j] * w, (0..j).map(|k| (l[i][k], l[j][k])))?;
            l[i][j] = fit64(rnd(num, l[j][j])?)?;
        }
    }
    // One right-hand side at a time, as columns of B.
    let mut cols = tr(b);
    for y in cols.iter_mut() {
        for i in 0..n {
            let num = dot(y[i] * w, (0..i).map(|k| (l[i][k], y[k])))?;
            y[i] = fit64(rnd(num, l[i][i])?)?;
        }
        for i in (0..n).rev() {
            let num = dot(y[i] * w, (i + 1..n).map(|k| (l[k][i], y[k])))?;
            y[i] = fit64(rnd(num, l[i][i])?)?;
        }
    }
    Some(tr(&cols))
}

/// The model constants F (Q16.16), Q and R (Q32.32) and the beacon.
pub struct RefModel {
    /// Transition.
    pub f: M,
    /// Process noise.
    pub q: M,
    /// Measurement noise.
    pub r: M,
    /// Beacon.
    pub b: [i128; 2],
}

impl RefModel {
    /// The constants of `m`, each the f64 value rounded half up.
    pub fn new(m: &RangeBearingCv) -> Self {
        let g = |v: &recant_workloads::matrix::Mat, bits| -> M {
            (0..v.rows())
                .map(|i| (0..v.cols()).map(|j| quantize(v[(i, j)], bits)).collect())
                .collect()
        };
        Self {
            f: g(&m.jac_f(&[], &[]), 16),
            q: g(&m.q(), 32),
            r: g(&m.r(), 32),
            b: [quantize(m.beacon[0], 16), quantize(m.beacon[1], 16)],
        }
    }
}

/// The reference filter state.
#[derive(Clone)]
pub struct RefEkf {
    /// Estimate (column, Q16.16).
    pub x: M,
    /// Covariance (Q32.32).
    pub p: M,
}

/// What one reference update used: y, S, K and the number of measurement
/// rows (0 at ρ = 0, 1 range only, 2 range and bearing).
pub type Used = (M, M, M, usize);

impl RefEkf {
    /// x ← F·x; P ← F·P·Fᵀ + Q.
    pub fn predict(&mut self, m: &RefModel) -> Option<()> {
        let x = mul(&m.f, &self.x, 16, false)?;
        let fp = mul(&m.f, &self.p, 16, true)?;
        let p = axpy(&mul(&fp, &tr(&m.f), 16, true)?, 1, &m.q, true)?;
        (self.x, self.p) = (x, p);
        Some(())
    }

    /// The update with z = [range, bearing], with the range-only fallback
    /// (ρ < 1 m, or an overflow in H_θ, B or S with both rows).
    pub fn update(&mut self, m: &RefModel, z: [i128; 2]) -> Option<Used> {
        let dx = fit(self.x[0][0] - m.b[0])?;
        let dy = fit(self.x[1][0] - m.b[1])?;
        let (rho, theta) = polar(dx, dy);
        let rho = fit(rho)?;
        if rho == 0 {
            return Some((vec![], vec![], vec![], 0));
        }
        let h_rho = vec![
            fit64(rnd(dx << 32, rho)?)?,
            fit64(rnd(dy << 32, rho)?)?,
            0,
            0,
        ];
        let y_rho = fit(z[0] - rho)?;
        let y_theta = wrap(fit(z[1] - theta)?);
        let bearing = (rho >= 1 << 16)
            .then(|| {
                let r2 = rho * rho;
                let ht = vec![
                    fit64(rnd(-dy << 48, r2)?)?,
                    fit64(rnd(dx << 48, r2)?)?,
                    0,
                    0,
                ];
                let h = vec![h_rho.clone(), ht];
                let b = mul(&h, &self.p, 32, true)?;
                let s = axpy(&mul(&b, &tr(&h), 32, true)?, 1, &m.r, true)?;
                Some((h, b, s))
            })
            .flatten();
        let used = if bearing.is_some() { 2 } else { 1 };
        let (h, b, s, y, r) = match bearing {
            Some((h, b, s)) => (h, b, s, vec![vec![y_rho], vec![y_theta]], m.r.clone()),
            None => {
                let (h, r) = (vec![h_rho], vec![vec![m.r[0][0]]]);
                let b = mul(&h, &self.p, 32, true)?;
                let s = axpy(&mul(&b, &tr(&h), 32, true)?, 1, &r, true)?;
                (h, b, s, vec![vec![y_rho]], r)
            }
        };
        let k = tr(&solve(&s, &b)?);
        let x = axpy(&self.x, 1, &mul(&k, &y, 32, false)?, false)?;
        let a = axpy(&eye(4), -1, &mul(&k, &h, 32, true)?, true)?;
        let joseph = mul(&mul(&a, &self.p, 32, true)?, &tr(&a), 32, true)?;
        let krk = mul(&mul(&k, &r, 32, true)?, &tr(&k), 32, true)?;
        let p = axpy(&joseph, 1, &krk, true)?;
        (self.x, self.p) = (x, p);
        Some((y, s, k, used))
    }
}
