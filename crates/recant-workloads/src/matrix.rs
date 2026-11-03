//! Small dense f64 matrices for the [`ekf`](crate::ekf) kernel: products,
//! transpose, sums and a symmetric positive definite solve by Cholesky
//! factorization.
//!
//! Storage is row-major in a `Vec<f64>`; element (i, j) of an r × c matrix
//! is `data[i·c + j]`. The sizes are small (n ≤ 16 states), so every
//! operation is the plain textbook loop, summing in index order k = 0, 1, …
//! with no blocking and no fused tricks.
//!
//! # Cholesky solve
//!
//! [`Mat::cholesky`] factors a symmetric positive definite A as A = L·Lᵀ
//! (Golub and Van Loan, *Matrix Computations*, 4th ed., Algorithm 4.2.1,
//! gaxpy Cholesky): for j = 0, 1, …, column j of L is
//!
//! ```text
//! L[j][j] = sqrt( A[j][j] − Σ_{k<j} L[j][k]² )
//! L[i][j] = ( A[i][j] − Σ_{k<j} L[i][k]·L[j][k] ) / L[j][j],  i > j
//! ```
//!
//! reading only the lower triangle of A. It returns `None` when a pivot
//! `A[j][j] − Σ L[j][k]²` is not strictly positive (A is not positive
//! definite in floating point). [`Mat::solve_spd`] solves A·X = B column by
//! column with forward substitution L·Y = B then back substitution Lᵀ·X = Y.
//! No inverse is ever formed.

use alloc::vec;
use alloc::vec::Vec;

/// A dense row-major f64 matrix.
#[derive(Clone, Debug, PartialEq)]
pub struct Mat {
    rows: usize,
    cols: usize,
    data: Vec<f64>,
}

impl Mat {
    /// The r × c zero matrix.
    pub fn zeros(rows: usize, cols: usize) -> Self {
        Self {
            rows,
            cols,
            data: vec![0.0; rows * cols],
        }
    }

    /// The n × n identity.
    pub fn identity(n: usize) -> Self {
        let mut m = Self::zeros(n, n);
        for i in 0..n {
            m[(i, i)] = 1.0;
        }
        m
    }

    /// The n × n diagonal matrix with diagonal `d`.
    pub fn diag(d: &[f64]) -> Self {
        let mut m = Self::zeros(d.len(), d.len());
        for (i, &v) in d.iter().enumerate() {
            m[(i, i)] = v;
        }
        m
    }

    /// The matrix with the given rows (all of the same length).
    pub fn from_rows(rows: &[&[f64]]) -> Self {
        let cols = rows.first().map_or(0, |r| r.len());
        assert!(rows.iter().all(|r| r.len() == cols), "ragged rows");
        Self {
            rows: rows.len(),
            cols,
            data: rows.concat(),
        }
    }

    /// The column vector `v` (len × 1).
    pub fn col(v: &[f64]) -> Self {
        Self {
            rows: v.len(),
            cols: 1,
            data: v.to_vec(),
        }
    }

    /// Number of rows.
    pub fn rows(&self) -> usize {
        self.rows
    }

    /// Number of columns.
    pub fn cols(&self) -> usize {
        self.cols
    }

    /// The elements in row-major order.
    pub fn as_slice(&self) -> &[f64] {
        &self.data
    }

    /// The product self · rhs.
    pub fn mul(&self, rhs: &Mat) -> Mat {
        assert_eq!(self.cols, rhs.rows, "product shape");
        let mut out = Mat::zeros(self.rows, rhs.cols);
        for i in 0..self.rows {
            for j in 0..rhs.cols {
                let mut s = 0.0;
                for k in 0..self.cols {
                    s += self[(i, k)] * rhs[(k, j)];
                }
                out[(i, j)] = s;
            }
        }
        out
    }

    /// The product self · v for a vector v.
    pub fn mul_vec(&self, v: &[f64]) -> Vec<f64> {
        self.mul(&Mat::col(v)).data
    }

    /// The transpose.
    pub fn t(&self) -> Mat {
        let mut out = Mat::zeros(self.cols, self.rows);
        for i in 0..self.rows {
            for j in 0..self.cols {
                out[(j, i)] = self[(i, j)];
            }
        }
        out
    }

    /// The elementwise sum self + rhs.
    pub fn add(&self, rhs: &Mat) -> Mat {
        self.zip(rhs, |a, b| a + b)
    }

    /// The elementwise difference self − rhs.
    pub fn sub(&self, rhs: &Mat) -> Mat {
        self.zip(rhs, |a, b| a - b)
    }

    fn zip(&self, rhs: &Mat, f: impl Fn(f64, f64) -> f64) -> Mat {
        assert_eq!((self.rows, self.cols), (rhs.rows, rhs.cols), "shape");
        Mat {
            rows: self.rows,
            cols: self.cols,
            data: self
                .data
                .iter()
                .zip(&rhs.data)
                .map(|(&a, &b)| f(a, b))
                .collect(),
        }
    }

    /// The lower-triangular Cholesky factor L with self = L·Lᵀ (module
    /// docs), or `None` if a pivot is not strictly positive. Reads only the
    /// lower triangle.
    pub fn cholesky(&self) -> Option<Mat> {
        assert_eq!(self.rows, self.cols, "Cholesky needs a square matrix");
        let n = self.rows;
        let mut l = Mat::zeros(n, n);
        for j in 0..n {
            let mut d = self[(j, j)];
            for k in 0..j {
                d -= l[(j, k)] * l[(j, k)];
            }
            if d.is_nan() || d <= 0.0 {
                return None;
            }
            let d = d.sqrt();
            l[(j, j)] = d;
            for i in j + 1..n {
                let mut s = self[(i, j)];
                for k in 0..j {
                    s -= l[(i, k)] * l[(j, k)];
                }
                l[(i, j)] = s / d;
            }
        }
        Some(l)
    }

    /// X with self·X = b, for symmetric positive definite self, by Cholesky
    /// (module docs); `None` if the factorization fails.
    pub fn solve_spd(&self, b: &Mat) -> Option<Mat> {
        assert_eq!(self.rows, b.rows, "solve shape");
        let l = self.cholesky()?;
        let n = self.rows;
        let mut x = b.clone();
        for c in 0..b.cols {
            for i in 0..n {
                let mut s = x[(i, c)];
                for k in 0..i {
                    s -= l[(i, k)] * x[(k, c)];
                }
                x[(i, c)] = s / l[(i, i)];
            }
            for i in (0..n).rev() {
                let mut s = x[(i, c)];
                for k in i + 1..n {
                    s -= l[(k, i)] * x[(k, c)];
                }
                x[(i, c)] = s / l[(i, i)];
            }
        }
        Some(x)
    }
}

impl core::ops::Index<(usize, usize)> for Mat {
    type Output = f64;
    fn index(&self, (i, j): (usize, usize)) -> &f64 {
        assert!(i < self.rows && j < self.cols, "index out of range");
        &self.data[i * self.cols + j]
    }
}

impl core::ops::IndexMut<(usize, usize)> for Mat {
    fn index_mut(&mut self, (i, j): (usize, usize)) -> &mut f64 {
        assert!(i < self.rows && j < self.cols, "index out of range");
        &mut self.data[i * self.cols + j]
    }
}
