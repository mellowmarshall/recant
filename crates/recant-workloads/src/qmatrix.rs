//! Small dense fixed-point matrices for the integer EKF
//! ([`ekf_q16`](crate::ekf_q16)): the counterparts of
//! [`matrix`](crate::matrix), with the same loops in the same order and
//! the rounding rule and overflow policy of [`q16`](crate::q16).
//!
//! Every matrix has one [`Fmt`]: Q16.16 (entries in the `i32` range) or
//! Q32.32 (entries in the `i64` range). Storage is row-major in a
//! `Vec<i64>` for both.
//!
//! # Accumulation rule
//!
//! A product entry Σ_k a_ik·b_kj of an a with f_a fraction bits and a b
//! with f_b is accumulated **exactly** in an `i128` in units of
//! 2^−(f_a+f_b) and rounded once at the end, half up, to the output format
//! with f_o bits ([`round_shift`] by f_a + f_b − f_o; exact when that is
//! 0; an output format finer than the product, f_o > f_a + f_b, is a
//! programming error and panics). The accumulator is the running sum
//! s_0 = 0, s_k = s_(k−1) + a_ik·b_kj in k order (a Q32.32 × Q32.32 term
//! can reach 2^126): any partial sum outside the `i128` range is
//! [`Q16Error::Overflow`]. When no partial sum overflows, the result does
//! not depend on the summation order. The Cholesky and substitution sums
//! below are running differences in k order under the same rule. Sums and differences are exact and need
//! equal formats. Any value outside its format's range, or an accumulator
//! outside `i128`, is [`Q16Error::Overflow`].
//!
//! # Cholesky solve
//!
//! [`QMat::cholesky`] is the gaxpy Cholesky of [`Mat::cholesky`] (reading
//! only the lower triangle) in the format of A, with f its fraction bits.
//! Each entry is one exact wide value rounded once:
//!
//! ```text
//! d_j     = A[j][j]·2^f − Σ_{k<j} L[j][k]²         (exact, units 2^−2f)
//! L[j][j] = sqrt_round(d_j)                         (d_j ≤ 0 is an error)
//! L[i][j] = round_div( A[i][j]·2^f − Σ_{k<j} L[i][k]·L[j][k],  L[j][j] ),  i > j
//! ```
//!
//! (√(d/2^2f)·2^f = √d and (s/2^2f)/(L/2^f)·2^f = s/L, so these are the
//! fixed-point values of the f64 formulas, each rounded once.) A pivot
//! d_j ≤ 0 is [`Q16Error::NotPositiveDefinite`]; d_j ≥ 1 gives
//! L\[j\]\[j\] ≥ 1, so the divisions are defined. [`QMat::solve_spd`] solves
//! A·X = B column by column, forward then back substitution, X in the
//! format of B:
//!
//! ```text
//! y_i = round_div( b_i·2^f − Σ_{k<i} L[i][k]·y_k,  L[i][i] )
//! x_i = round_div( y_i·2^f − Σ_{k>i} L[k][i]·x_k,  L[i][i] )
//! ```
//!
//! [`round_shift`]: crate::q16::round_shift
//! [`Mat::cholesky`]: crate::matrix::Mat::cholesky

use alloc::vec;
use alloc::vec::Vec;

#[cfg(feature = "std")]
use crate::matrix::Mat;
use crate::q16::{Q16Error, round_div, round_shift, sqrt_round};
#[cfg(feature = "std")]
use crate::q16::{from_f64, from_f64_q32};

/// A fixed-point format.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fmt {
    /// Q16.16: 16 fraction bits, `i32` range.
    Q16,
    /// Q32.32: 32 fraction bits, `i64` range.
    Q32,
}

impl Fmt {
    /// Number of fraction bits.
    pub fn frac(self) -> u32 {
        match self {
            Fmt::Q16 => 16,
            Fmt::Q32 => 32,
        }
    }

    /// v if it is in the range of the format, else overflow.
    pub fn fit(self, v: i128) -> Result<i64, Q16Error> {
        let ok = match self {
            Fmt::Q16 => i32::try_from(v).is_ok(),
            Fmt::Q32 => i64::try_from(v).is_ok(),
        };
        if ok {
            Ok(v as i64)
        } else {
            Err(Q16Error::Overflow)
        }
    }
}

/// A dense row-major fixed-point matrix.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QMat {
    rows: usize,
    cols: usize,
    fmt: Fmt,
    data: Vec<i64>,
}

fn acc(s: i128, a: i64, b: i64) -> Result<i128, Q16Error> {
    i128::from(a)
        .checked_mul(i128::from(b))
        .and_then(|p| s.checked_add(p))
        .ok_or(Q16Error::Overflow)
}

fn dec(s: i128, a: i64, b: i64) -> Result<i128, Q16Error> {
    i128::from(a)
        .checked_mul(i128::from(b))
        .and_then(|p| s.checked_sub(p))
        .ok_or(Q16Error::Overflow)
}

impl QMat {
    /// The r × c zero matrix.
    pub fn zeros(rows: usize, cols: usize, fmt: Fmt) -> Self {
        Self {
            rows,
            cols,
            fmt,
            data: vec![0; rows * cols],
        }
    }

    /// The n × n identity.
    pub fn identity(n: usize, fmt: Fmt) -> Self {
        let mut m = Self::zeros(n, n, fmt);
        for i in 0..n {
            m.data[i * n + i] = 1 << fmt.frac();
        }
        m
    }

    /// The matrix with the given rows of raw values, range-checked.
    pub fn from_rows(fmt: Fmt, rows: &[&[i64]]) -> Result<Self, Q16Error> {
        let cols = rows.first().map_or(0, |r| r.len());
        assert!(rows.iter().all(|r| r.len() == cols), "ragged rows");
        let data = rows.concat();
        for &v in &data {
            fmt.fit(i128::from(v))?;
        }
        Ok(Self {
            rows: rows.len(),
            cols,
            fmt,
            data,
        })
    }

    /// The Q16.16 column vector `v`.
    pub fn col(v: &[i32]) -> Self {
        Self {
            rows: v.len(),
            cols: 1,
            fmt: Fmt::Q16,
            data: v.iter().map(|&a| i64::from(a)).collect(),
        }
    }

    #[cfg(feature = "std")]
    /// The nearest matrix to `m` in `fmt` (per entry, ties up).
    pub fn from_f64(m: &Mat, fmt: Fmt) -> Result<Self, Q16Error> {
        let conv = |v: f64| match fmt {
            Fmt::Q16 => from_f64(v).map(i64::from),
            Fmt::Q32 => from_f64_q32(v),
        };
        Ok(Self {
            rows: m.rows(),
            cols: m.cols(),
            fmt,
            data: m
                .as_slice()
                .iter()
                .map(|&v| conv(v))
                .collect::<Result<_, _>>()?,
        })
    }

    #[cfg(feature = "std")]
    /// The f64 value of the matrix (exact for Q16.16, nearest for Q32.32).
    pub fn to_f64(&self) -> Mat {
        let scale = 2f64.powi(self.fmt.frac() as i32);
        let mut m = Mat::zeros(self.rows, self.cols);
        for i in 0..self.rows {
            for j in 0..self.cols {
                m[(i, j)] = self[(i, j)] as f64 / scale;
            }
        }
        m
    }

    /// Number of rows.
    pub fn rows(&self) -> usize {
        self.rows
    }

    /// Number of columns.
    pub fn cols(&self) -> usize {
        self.cols
    }

    /// The format.
    pub fn fmt(&self) -> Fmt {
        self.fmt
    }

    /// The raw entries in row-major order.
    pub fn as_slice(&self) -> &[i64] {
        &self.data
    }

    /// Row `i` as a 1 × c matrix.
    pub fn row(&self, i: usize) -> QMat {
        QMat {
            rows: 1,
            cols: self.cols,
            fmt: self.fmt,
            data: self.data[i * self.cols..(i + 1) * self.cols].to_vec(),
        }
    }

    /// The product self · rhs in format `out` (accumulation rule in the
    /// module docs).
    pub fn mul(&self, rhs: &QMat, out: Fmt) -> Result<QMat, Q16Error> {
        assert_eq!(self.cols, rhs.rows, "product shape");
        let shift = (self.fmt.frac() + rhs.fmt.frac())
            .checked_sub(out.frac())
            .expect("output format finer than the exact product");
        let mut m = QMat::zeros(self.rows, rhs.cols, out);
        for i in 0..self.rows {
            for j in 0..rhs.cols {
                let mut s = 0i128;
                for k in 0..self.cols {
                    s = acc(s, self[(i, k)], rhs[(k, j)])?;
                }
                m.data[i * rhs.cols + j] = out.fit(round_shift(s, shift))?;
            }
        }
        Ok(m)
    }

    /// The transpose.
    pub fn t(&self) -> QMat {
        let mut out = QMat::zeros(self.cols, self.rows, self.fmt);
        for i in 0..self.rows {
            for j in 0..self.cols {
                out.data[j * self.rows + i] = self[(i, j)];
            }
        }
        out
    }

    /// The exact elementwise sum self + rhs, or overflow.
    pub fn add(&self, rhs: &QMat) -> Result<QMat, Q16Error> {
        self.zip(rhs, |a, b| a + b)
    }

    /// The exact elementwise difference self − rhs, or overflow.
    pub fn sub(&self, rhs: &QMat) -> Result<QMat, Q16Error> {
        self.zip(rhs, |a, b| a - b)
    }

    fn zip(&self, rhs: &QMat, f: impl Fn(i128, i128) -> i128) -> Result<QMat, Q16Error> {
        assert_eq!((self.rows, self.cols), (rhs.rows, rhs.cols), "shape");
        assert_eq!(self.fmt, rhs.fmt, "format");
        let data = self
            .data
            .iter()
            .zip(&rhs.data)
            .map(|(&a, &b)| self.fmt.fit(f(a.into(), b.into())))
            .collect::<Result<_, _>>()?;
        Ok(QMat { data, ..*self })
    }

    /// The lower-triangular Cholesky factor L with self ≈ L·Lᵀ, in the
    /// format of self (module docs). Reads only the lower triangle.
    pub fn cholesky(&self) -> Result<QMat, Q16Error> {
        assert_eq!(self.rows, self.cols, "Cholesky needs a square matrix");
        let (n, f) = (self.rows, self.fmt.frac());
        let wide = |v: i64| i128::from(v) << f;
        let mut l = QMat::zeros(n, n, self.fmt);
        for j in 0..n {
            let mut d = wide(self[(j, j)]);
            for k in 0..j {
                d = dec(d, l[(j, k)], l[(j, k)])?;
            }
            if d <= 0 {
                return Err(Q16Error::NotPositiveDefinite);
            }
            let ljj = self.fmt.fit(sqrt_round(d as u128) as i128)?;
            l.data[j * n + j] = ljj;
            for i in j + 1..n {
                let mut s = wide(self[(i, j)]);
                for k in 0..j {
                    s = dec(s, l[(i, k)], l[(j, k)])?;
                }
                l.data[i * n + j] = self.fmt.fit(round_div(s, i128::from(ljj))?)?;
            }
        }
        Ok(l)
    }

    /// X with self·X = b, for symmetric positive definite self, by Cholesky
    /// and substitution; X in the format of b (module docs).
    pub fn solve_spd(&self, b: &QMat) -> Result<QMat, Q16Error> {
        assert_eq!(self.rows, b.rows, "solve shape");
        let l = self.cholesky()?;
        let (n, f) = (self.rows, self.fmt.frac());
        let wide = |v: i64| i128::from(v) << f;
        let mut x = b.clone();
        for c in 0..b.cols {
            for i in 0..n {
                let mut s = wide(x[(i, c)]);
                for k in 0..i {
                    s = dec(s, l[(i, k)], x[(k, c)])?;
                }
                x.data[i * b.cols + c] = b.fmt.fit(round_div(s, i128::from(l[(i, i)]))?)?;
            }
            for i in (0..n).rev() {
                let mut s = wide(x[(i, c)]);
                for k in i + 1..n {
                    s = dec(s, l[(k, i)], x[(k, c)])?;
                }
                x.data[i * b.cols + c] = b.fmt.fit(round_div(s, i128::from(l[(i, i)]))?)?;
            }
        }
        Ok(x)
    }
}

impl core::ops::Index<(usize, usize)> for QMat {
    type Output = i64;
    fn index(&self, (i, j): (usize, usize)) -> &i64 {
        assert!(i < self.rows && j < self.cols, "index out of range");
        &self.data[i * self.cols + j]
    }
}
