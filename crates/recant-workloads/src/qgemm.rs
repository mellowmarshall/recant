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
    #[cfg(all(feature = "xcv", target_arch = "riscv32"))]
    if let Some(out) = crate::xcv::accumulate(a, w, bias) {
        return out;
    }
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

/// The Numerical Recipes LCG, s ← 1664525·s + 1013904223 (mod 2³²): the
/// inputs of the GEMM tile and of other kernel instances.
#[derive(Clone, Debug)]
pub struct Lcg(pub u32);

impl Lcg {
    /// The next state.
    pub fn next_u32(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        self.0
    }

    /// The top 16 bits as an `i16`.
    pub fn next_i16(&mut self) -> i16 {
        (self.next_u32() >> 16) as u16 as i16
    }

    /// The top 8 bits as an `i8`.
    pub fn next_i8(&mut self) -> i8 {
        (self.next_u32() >> 24) as u8 as i8
    }

    /// `n` bytes.
    pub fn bytes(&mut self, n: usize) -> Vec<u8> {
        (0..n).map(|_| (self.next_u32() >> 24) as u8).collect()
    }
}

/// A GEMM instance: A 4 × K, W 4 × K, bias, per-channel multipliers. The
/// engine's GEMM tile (recant-engine) and the baselines' `qgemm`
/// workload are [`GemmInput::tile`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GemmInput {
    /// A's elements.
    pub a: Vec<i8>,
    /// W's elements.
    pub w: Vec<i8>,
    /// Inner dimension.
    pub k: usize,
    /// A's zero point.
    pub za: i8,
    /// W's zero point.
    pub zw: i8,
    /// One bias per channel.
    pub bias: Vec<i32>,
    /// One multiplier per channel.
    pub requant: Vec<Requant>,
    /// Output zero point.
    pub zout: i8,
    /// The activation clamp.
    pub act: Activation,
}

/// The tile's seed, inner dimension, W zero point and ReLU.
pub const TILE: (u32, usize, i8, bool) = (84, 16, 0, true);

/// The tile's multipliers: [`Requant::per_channel`] of its drawn weight
/// scales, as integers, so a core without an FPU need not compute them
/// (`GemmInput::tile() == GemmInput::random(TILE)`, a test).
pub const TILE_REQUANT: [Requant; 4] = [
    Requant {
        multiplier: 2_144_047_616,
        shift: -9,
    },
    Requant {
        multiplier: 1_209_462_784,
        shift: -9,
    },
    Requant {
        multiplier: 1_676_755_200,
        shift: -8,
    },
    Requant {
        multiplier: 1_209_462_784,
        shift: -8,
    },
];

impl GemmInput {
    /// A pseudo-random instance (seed `seed`): its multipliers are
    /// [`Requant::per_channel`]`(0.05, scales, 0.1)` of drawn weight scales
    /// 0.002 + d·10⁻⁴, d < 100.
    pub fn random(seed: u32, k: usize, zw: i8, relu: bool) -> GemmInput {
        Self::draw(seed, k, zw, relu, |d| {
            let scales = d.map(|d| 0.002 + d as f32 * 1e-4);
            Requant::per_channel(0.05, &scales, 0.1)
        })
    }

    /// The tile, `random` with [`TILE`], its multipliers [`TILE_REQUANT`].
    pub fn tile() -> GemmInput {
        let (seed, k, zw, relu) = TILE;
        Self::draw(seed, k, zw, relu, |_| TILE_REQUANT.to_vec())
    }

    /// The instance of `seed`, with the multipliers `requant` makes of the
    /// four scale draws.
    fn draw(
        seed: u32,
        k: usize,
        zw: i8,
        relu: bool,
        requant: impl FnOnce([u32; 4]) -> Vec<Requant>,
    ) -> GemmInput {
        let mut g = Lcg(seed);
        let a = (0..4 * k).map(|_| g.next_i8()).collect();
        let w = (0..4 * k).map(|_| g.next_i8()).collect();
        let bias = (0..4)
            .map(|_| (g.next_u32() % 4001) as i32 - 2000)
            .collect();
        let requant = requant(core::array::from_fn(|_| g.next_u32() % 100));
        let zout = g.next_i8() / 4;
        GemmInput {
            a,
            w,
            k,
            za: g.next_i8() / 2,
            zw,
            bias,
            requant,
            zout,
            act: if relu {
                Activation::relu(zout)
            } else {
                Activation::NONE
            },
        }
    }

    /// A, W and the output quantization, as [`qgemm`] takes them.
    pub fn operands(&self) -> (QMatrix<'_>, QMatrix<'_>, OutputQuant<'_>) {
        let a = QMatrix {
            data: &self.a,
            rows: 4,
            cols: self.k,
            zero_point: self.za,
        };
        let w = QMatrix {
            data: &self.w,
            rows: 4,
            cols: self.k,
            zero_point: self.zw,
        };
        let out = OutputQuant {
            requant: &self.requant,
            zero_point: self.zout,
            act: self.act,
        };
        (a, w, out)
    }

    /// The golden product C = [`qgemm`] of the instance, 4 × 4 row-major.
    pub fn qgemm(&self) -> Vec<i8> {
        let (a, w, out) = self.operands();
        qgemm(&a, &w, &self.bias, &out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tile_requant_is_per_channel_of_the_drawn_scales() {
        let (seed, k, zw, relu) = TILE;
        assert_eq!(GemmInput::tile(), GemmInput::random(seed, k, zw, relu));
    }
}
