//! The arithmetic of a matched layer: ONNX Runtime 1.32.0's integer
//! kernels as a Rust golden, and the step tables that the emitted program
//! requantizes with.
//!
//! **The golden.** ORT runs the QDQ chain as `QGemm` (or `QLinearMatMul`):
//! an exact int32 accumulation `acc = bias + sum (x - za) * (w - zw)`, then
//! MLAS's requantization, `f32(acc) * s` with `s = (s_a * s_w) / s_y` in
//! `f32`, rounded to nearest with ties to even (`cvtps2dq` under the default
//! rounding mode), plus `zy`, clamped to int8 ([`requant`]). Its host-side
//! `QuantizeLinear` divides by the scale and rounds the same way
//! ([`quantize`]); `DequantizeLinear` is `f32(q - z) * scale`
//! ([`dequantize`]). The committed ORT records check each of these bit for
//! bit, ties included (`data/*_ort.tsv`).
//!
//! **The step table.** [`requant`] is monotone in `acc`: `f32(acc)`, the
//! product by `s > 0`, the rounding and the clamp each keep order. So for
//! each of the 255 output steps there is a least accumulator that reaches
//! it, and `requant(acc) = -128 + #{k : T_k <= acc}` for the 255 thresholds
//! `T_k` that [`thresholds`] finds by binary search over the golden itself.
//! Every scale, the clamp, a `Relu` and every exact half-way case (where
//! TFLite's fixed-point double rounding goes the other way) come out exact
//! by construction, over the layer's whole reachable accumulator range
//! ([`acc_range`]); a threshold no reachable accumulator meets is one past
//! the range's top. The emitted program searches the table in 8 steps.

use crate::ImportError;
use crate::conv::max_pool;
use crate::graph::{QLayer, Stage};

/// The least int8 value.
pub const QMIN: i32 = -128;
/// The greatest int8 value.
pub const QMAX: i32 = 127;
/// The thresholds of one table: one per output step above [`QMIN`].
pub const STEPS: usize = 255;

/// `QuantizeLinear` of `x` (ORT 1.32.0, MLAS): `x / scale`, clamped to
/// `[QMIN - zero, QMAX - zero]` (a NaN gives the low end), rounded half to
/// even, plus `zero`. `zero` is an int8 zero point (it is clamped to int8).
pub fn quantize(x: f32, scale: f32, zero: i32) -> i32 {
    let zero = zero.clamp(QMIN, QMAX);
    let v = (x / scale)
        .max((QMIN - zero) as f32)
        .min((QMAX - zero) as f32);
    v.round_ties_even() as i32 + zero
}

/// `DequantizeLinear` of `q`: `f32(q - zero) * scale`.
pub fn dequantize(q: i32, scale: f32, zero: i32) -> f32 {
    (i64::from(q) - i64::from(zero)) as f32 * scale
}

/// The requantization golden: `round_half_even(f32(acc) * s) + zy`,
/// clamped to int8, and to at least `zy` under a `Relu`. As MLAS does, the
/// product is clamped to `[lo - zy, QMAX - zy]` in `f32` before it is
/// rounded (the same result, as the bounds are integers), so every `acc`
/// and every scale, an infinite product included, gives an int8 value
/// with no overflow. `zy` is an int8 zero point (it is clamped to int8).
pub fn requant(acc: i32, s: f32, zy: i32, relu: bool) -> i32 {
    let zy = zy.clamp(QMIN, QMAX);
    let lo = if relu { zy } else { QMIN };
    let v = (acc as f32 * s)
        .max((lo - zy) as f32)
        .min((QMAX - zy) as f32);
    v.round_ties_even() as i32 + zy
}

/// The exact accumulators of `l` on the int8 input `x`: `bias_j + sum
/// (x_i - za) * (w_t - zw)` over output `j`'s taps `(i, t)`
/// ([`QLayer::taps`]; a convolution's padded taps add 0), in i64.
pub fn accumulate(l: &QLayer, x: &[i32]) -> Vec<i64> {
    (0..l.n)
        .map(|j| {
            let dot: i64 = l
                .taps(j)
                .into_iter()
                .map(|(i, t)| {
                    (i64::from(x[i]) - i64::from(l.za)) * (i64::from(l.w[t]) - i64::from(l.zw))
                })
                .sum();
            i64::from(l.bias[j]) + dot
        })
        .collect()
}

/// The golden layer: [`requant`] of each accumulator. Inputs must be int8
/// (so each accumulator lies in [`acc_range`], which fits in i32).
pub fn forward(l: &QLayer, x: &[i32]) -> Vec<i32> {
    accumulate(l, x)
        .into_iter()
        .map(|a| requant(a as i32, l.s_f32, l.zy, l.relu))
        .collect()
}

/// The golden stage: [`forward`] of a layer, [`max_pool`] of a MaxPool.
pub fn stage(s: &Stage, x: &[i32]) -> Vec<i32> {
    match s {
        Stage::Layer(l) => forward(l, x),
        Stage::MaxPool(w) => max_pool(w, x),
    }
}

/// The ROM form of `l`'s weights, `w - zw`, and of its biases, with the
/// input zero point folded in over each output's taps: `bias_j - za * sum
/// (w_t - zw)`. Then `acc_j = bias'_j + sum x_i * (w_t - zw)` in wrapping
/// 32-bit words (exact, since [`acc_range`] fits in i32).
pub fn folded(l: &QLayer) -> (Vec<i32>, Vec<i32>) {
    let w: Vec<i32> = l.w.iter().map(|w| w - l.zw).collect();
    let b = (0..l.n)
        .map(|j| {
            let sum: i64 = l.taps(j).iter().map(|(_, t)| i64::from(w[*t])).sum();
            (i64::from(l.bias[j]) - i64::from(l.za) * sum) as i32
        })
        .collect();
    (w, b)
}

/// The least and greatest accumulator any int8 input reaches, over every
/// output of `layer` (index `index`, for the refusal), each output's
/// bound found exactly in i64 over its own taps; refused when the range or
/// a folded bias passes i32 (ORT's accumulator would overflow) or its top
/// is `i32::MAX` (no room for the never-met threshold).
pub fn acc_range(l: &QLayer, index: usize) -> Result<(i32, i32), ImportError> {
    let (mut lo, mut hi) = (i64::MAX, i64::MIN);
    for j in 0..l.n {
        let (mut a, mut b) = (i64::from(l.bias[j]), i64::from(l.bias[j]));
        let mut fold = i64::from(l.bias[j]);
        for (_, t) in l.taps(j) {
            let w = i64::from(l.w[t] - l.zw);
            let (p, q) = (i64::from(QMIN - l.za) * w, i64::from(QMAX - l.za) * w);
            a += p.min(q);
            b += p.max(q);
            fold -= i64::from(l.za) * w;
        }
        if i32::try_from(fold).is_err() {
            return Err(ImportError::Range {
                layer: index,
                lo: fold,
                hi: fold,
            });
        }
        lo = lo.min(a);
        hi = hi.max(b);
    }
    match (i32::try_from(lo), i32::try_from(hi)) {
        (Ok(lo), Ok(hi)) if hi < i32::MAX => Ok((lo, hi)),
        _ => Err(ImportError::Range {
            layer: index,
            lo,
            hi,
        }),
    }
}

/// The 255 thresholds of `l` over `[lo, hi]`: `T_k` is the least
/// accumulator in the range whose [`requant`] is at least `QMIN + k + 1`;
/// `i32::MIN` when `lo` already reaches it, `hi + 1` when no accumulator in
/// the range does. Ascending.
pub fn thresholds(l: &QLayer, (lo, hi): (i32, i32)) -> Vec<i32> {
    let g = |a: i32| requant(a, l.s_f32, l.zy, l.relu);
    (0..STEPS as i32)
        .map(|k| {
            let want = QMIN + k + 1;
            if g(lo) >= want {
                return i32::MIN;
            }
            if g(hi) < want {
                return hi + 1;
            }
            // g(lo) < want <= g(hi): the least a in (lo, hi] with g(a) >= want
            let (mut a, mut b) = (i64::from(lo), i64::from(hi));
            while b - a > 1 {
                let mid = (a + b) / 2;
                match g(mid as i32) >= want {
                    true => b = mid,
                    false => a = mid,
                }
            }
            b as i32
        })
        .collect()
}

/// The table's output for `acc`: `QMIN + #{k : T_k <= acc}`, by the same
/// 8-step search the emitted program runs (each step `2^s` takes it when
/// `T[c + 2^s - 1] <= acc`).
pub fn step(table: &[i32], acc: i32) -> i32 {
    let mut c = 0usize;
    for s in (0..8).rev() {
        let step = 1usize << s;
        if table[c + step - 1] <= acc {
            c += step;
        }
    }
    QMIN + c as i32
}
