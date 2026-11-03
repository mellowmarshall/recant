//! Quantized INT8 matrix multiply (GEMM) with int32 accumulation, zero
//! points, int32 bias and fixed-point requantization to int8, in the
//! TFLite affine scheme of [`quant`](crate::quant).
//!
//! # The kernel
//!
//! A is M × K (activations, zero point Z_a), W is N × K (one row per output
//! channel, as TFLite's fully connected weights `[out, in]`, zero point
//! Z_w), bias has N entries. The output C is M × N:
//!
//! ```text
//! acc[i][j] = bias[j] + Σ_{k<K} (A[i][k] − Z_a)·(W[j][k] − Z_w)
//! C[i][j]   = clamp( MBQM(acc[i][j], m_j, shift_j) + Z_out, act_min, act_max )
//! ```
//!
//! with MBQM = [`multiply_by_quantized_multiplier`] and `clamp` through
//! [`requantize`]. The requantization is per channel when one [`Requant`]
//! is given per output column j, per tensor when exactly one is given.
//! ReLU is the clamp [Z_out, 127] ([`Activation::relu`]).
//!
//! # Accumulator range
//!
//! Each product has magnitude at most 255² = 65 025. The sum is computed
//! exactly in i64 and must fit in an int32 at the end; an out-of-range
//! accumulator panics (TFLite leaves it undefined). With |bias| ≤ 2^30 any
//! K ≤ 16 512 is safe (16 512 · 65 025 < 2^30). Because the int32 sum is
//! exact whenever the final value fits, the result does not depend on the
//! summation order: a wrapping int32 accumulator in any order gives the
//! same value.
//!
//! [`multiply_by_quantized_multiplier`]: crate::quant::multiply_by_quantized_multiplier

use alloc::vec::Vec;

use crate::quant::{Activation, Requant, requantize};

/// A row-major int8 matrix with a zero point.
#[derive(Clone, Copy, Debug)]
pub struct QMatrix<'a> {
    /// The elements, `rows · cols` of them, row-major.
    pub data: &'a [i8],
    /// Number of rows.
    pub rows: usize,
    /// Number of columns.
    pub cols: usize,
    /// The zero point Z.
    pub zero_point: i8,
}

impl QMatrix<'_> {
    fn at(&self, i: usize, j: usize) -> i64 {
        i64::from(self.data[i * self.cols + j]) - i64::from(self.zero_point)
    }

    fn check(&self) {
        assert_eq!(self.data.len(), self.rows * self.cols, "matrix size");
    }
}

/// The output quantization of a layer: per-channel (one per column) or
/// per-tensor (one) multipliers, output zero point and activation clamp.
#[derive(Clone, Copy, Debug)]
pub struct OutputQuant<'a> {
    /// One multiplier per output channel, or one for all.
    pub requant: &'a [Requant],
    /// The output zero point Z_out.
    pub zero_point: i8,
    /// The activation clamp.
    pub act: Activation,
}

impl OutputQuant<'_> {
    /// The multiplier for output channel `j`.
    pub fn channel(&self, j: usize) -> Requant {
        match self.requant {
            [one] => *one,
            many => many[j],
        }
    }

    /// The int8 output of channel `j` for accumulator `acc`.
    pub fn apply(&self, acc: i32, j: usize) -> i8 {
        requantize(acc, self.channel(j), self.zero_point, self.act)
    }

    /// Panics unless there are 1 or `n` multipliers.
    pub fn check(&self, n: usize) {
        let k = self.requant.len();
        assert!(k == 1 || k == n, "need 1 or {n} multipliers, got {k}");
    }
}

/// The exact int32 accumulators acc[i][j] = bias[j] + Σ_k (A[i][k] −
/// Z_a)·(W[j][k] − Z_w), M × N row-major (module docs).
pub fn accumulate(a: &QMatrix, w: &QMatrix, bias: &[i32]) -> Vec<i32> {
    a.check();
    w.check();
    assert_eq!(a.cols, w.cols, "inner dimensions differ");
    assert_eq!(bias.len(), w.rows, "one bias per output channel");
    let mut out = Vec::with_capacity(a.rows * w.rows);
    for i in 0..a.rows {
        for (j, &b) in bias.iter().enumerate() {
            let mut acc = i64::from(b);
            for k in 0..a.cols {
                acc += a.at(i, k) * w.at(j, k);
            }
            out.push(i32::try_from(acc).expect("accumulator overflows int32"));
        }
    }
    out
}

/// The quantized product C = requant(A·Wᵀ + bias), M × N row-major
/// (module docs).
pub fn qgemm(a: &QMatrix, w: &QMatrix, bias: &[i32], out: &OutputQuant) -> Vec<i8> {
    out.check(w.rows);
    accumulate(a, w, bias)
        .iter()
        .enumerate()
        .map(|(idx, &acc)| out.apply(acc, idx % w.rows))
        .collect()
}
