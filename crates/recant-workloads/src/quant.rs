//! INT8 affine quantization with TFLite's fixed-point requantization, the
//! arithmetic shared by [`qgemm`](crate::qgemm), [`qconv`](crate::qconv)
//! and [`qcnn`](crate::qcnn).
//!
//! # Affine quantization
//!
//! Per the TensorFlow Lite 8-bit quantization specification
//! (<https://www.tensorflow.org/lite/performance/quantization_spec>) a real
//! value r is held as an int8 q with r = S·(q − Z): scale S > 0, zero point
//! Z. Activations are per-tensor with Z in [−128, 127]; weights are
//! symmetric (Z = 0), per-tensor or per output channel; biases are int32
//! with scale S_in·S_w and Z = 0. A layer accumulates
//! acc = bias + Σ (q_in − Z_in)·(q_w − Z_w) exactly in int32 and rescales
//! by the real multiplier M = S_in·S_w / S_out. A `.tflite` file stores the
//! scales as float32, and TFLite's `PopulateConvolutionQuantizationParams`
//! (`kernels/kernel_util.cc`) widens each to double and computes
//! `double(S_in)·double(S_w) / double(S_out)` in that order; so here the
//! scales are `f32` and [`Requant::per_channel`] does exactly that.
//!
//! # Fixed-point helpers
//!
//! These are exactly the definitions in gemmlowp's `fixedpoint/fixedpoint.h`
//! and TFLite's `kernels/internal/quantization_util.cc` and
//! `kernels/internal/common.cc` (default build, `TFLITE_SINGLE_ROUNDING`
//! off, the double-rounding path):
//!
//! - [`quantize_multiplier`] (TFLite `QuantizeMultiplier`): M = q·2^e with
//!   q in [0.5, 1) by `frexp`; m = round(q·2^31) with ties away from zero
//!   (`std::round`); if m = 2^31 then m = 2^30 and e += 1; if e < −31 the
//!   result is (0, 0) (flush to zero). M = 0 gives (0, 0). Negative M gives
//!   negative m (q in (−1, −0.5]).
//! - [`saturating_rounding_doubling_high_mul`] (gemmlowp
//!   `SaturatingRoundingDoublingHighMul`): with ab = a·b in i64 and nudge =
//!   2^30 if ab ≥ 0 else 1 − 2^30, the result is (ab + nudge) / 2^31
//!   truncated toward zero, which is ⌊ab/2^31 + ½⌋ (round half up, toward
//!   +∞); the one overflow, a = b = INT32_MIN, saturates to INT32_MAX.
//! - [`rounding_divide_by_pot`] (gemmlowp `RoundingDivideByPOT`): x / 2^e
//!   for 0 ≤ e ≤ 31, rounded to nearest with ties away from zero: with
//!   mask = 2^e − 1, remainder = x & mask, threshold = (mask >> 1) + [x <
//!   0], the result is (x >> e) + [remainder > threshold].
//! - [`multiply_by_quantized_multiplier`] (TFLite
//!   `MultiplyByQuantizedMultiplier`, int32 version):
//!   `RoundingDivideByPOT(SaturatingRoundingDoublingHighMul(x·2^ℓ, m), r)`
//!   with ℓ = max(shift, 0), r = max(−shift, 0). It rounds twice (first to
//!   an integer, then the shift), so it can differ by one from the single
//!   rounding of x·m·2^(shift−31).
//!
//! # Overflow policy
//!
//! TFLite leaves out-of-contract inputs undefined (signed overflow in C++).
//! Here they panic instead, so a disagreement can never hide in undefined
//! behaviour: x·2^ℓ must fit in an i32 and r ≤ 31. The requantized value
//! plus the output zero point is formed in i64 and then clamped to the
//! activation range, which equals TFLite's int32 sum whenever that sum is
//! defined.

use alloc::vec::Vec;

/// m and shift with M ≈ m·2^(shift − 31), per TFLite's `QuantizeMultiplier`
/// (module docs). Panics if `real` is not finite.
pub fn quantize_multiplier(real: f64) -> (i32, i32) {
    assert!(real.is_finite(), "multiplier must be finite");
    if real == 0.0 {
        return (0, 0);
    }
    let (q, mut shift) = frexp(real);
    // q·2^31 rounded half away from zero (TFLite's `std::round`), without
    // `std`: 0.5 ≤ |q| < 1, so |x| is in [2^30, 2^31), where the spacing of
    // f64 values is 2^−22. x ± 0.5 is exact unless it reaches 2^31 in
    // magnitude, where it can round to ±2^31, the correct result there; the
    // cast truncates toward zero, which rounds x half away from zero.
    let x = q * 2_147_483_648.0;
    let mut q_fixed = (x + 0.5f64.copysign(x)) as i64;
    assert!(q_fixed <= 1 << 31);
    if q_fixed == 1 << 31 {
        q_fixed /= 2;
        shift += 1;
    }
    if shift < -31 {
        return (0, 0);
    }
    (q_fixed as i32, shift)
}

/// (q, e) with d = q·2^e and 0.5 ≤ |q| < 1, for finite nonzero d (C's
/// `frexp`), by reading the IEEE 754 fields; subnormals are first scaled
/// by 2^64.
fn frexp(d: f64) -> (f64, i32) {
    const EXP: u64 = 0x7ff << 52;
    let bits = d.to_bits();
    let biased = ((bits & EXP) >> 52) as i32;
    if biased == 0 {
        let (q, e) = frexp(d * 18_446_744_073_709_551_616.0);
        return (q, e - 64);
    }
    (f64::from_bits((bits & !EXP) | (1022 << 52)), biased - 1022)
}

/// gemmlowp's `SaturatingRoundingDoublingHighMul` (module docs).
pub fn saturating_rounding_doubling_high_mul(a: i32, b: i32) -> i32 {
    if a == i32::MIN && b == i32::MIN {
        return i32::MAX;
    }
    let ab = i64::from(a) * i64::from(b);
    let nudge: i64 = if ab >= 0 { 1 << 30 } else { 1 - (1 << 30) };
    ((ab + nudge) / (1 << 31)) as i32
}

/// gemmlowp's `RoundingDivideByPOT`: x / 2^exponent, ties away from zero
/// (module docs). Panics unless 0 ≤ exponent ≤ 31.
pub fn rounding_divide_by_pot(x: i32, exponent: i32) -> i32 {
    assert!((0..=31).contains(&exponent), "exponent out of range");
    let mask = ((1i64 << exponent) - 1) as i32;
    let remainder = x & mask;
    let threshold = (mask >> 1) + i32::from(x < 0);
    (x >> exponent) + i32::from(remainder > threshold)
}

/// TFLite's `MultiplyByQuantizedMultiplier` (double rounding; module
/// docs). Panics if x·2^max(shift, 0) overflows i32 or shift < −31.
pub fn multiply_by_quantized_multiplier(x: i32, multiplier: i32, shift: i32) -> i32 {
    let left = shift.max(0);
    let right = (-shift).max(0);
    assert!(left <= 31, "left shift out of range");
    let scaled = i32::try_from(i64::from(x) << left).expect("x·2^shift overflows i32");
    rounding_divide_by_pot(
        saturating_rounding_doubling_high_mul(scaled, multiplier),
        right,
    )
}

/// A quantized real multiplier M ≈ multiplier·2^(shift − 31).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Requant {
    /// The Q31 significand m.
    pub multiplier: i32,
    /// The power-of-two exponent.
    pub shift: i32,
}

impl Requant {
    /// The quantized form of `real` ([`quantize_multiplier`]).
    pub fn from_real(real: f64) -> Self {
        let (multiplier, shift) = quantize_multiplier(real);
        Self { multiplier, shift }
    }

    /// One multiplier per output channel c, for the float32 scales of a
    /// `.tflite` file: M_c = (f64(S_in)·f64(S_w[c])) / f64(S_out) (module
    /// docs). A single weight scale gives per-tensor requantization.
    pub fn per_channel(input_scale: f32, weight_scales: &[f32], output_scale: f32) -> Vec<Self> {
        let (si, so) = (f64::from(input_scale), f64::from(output_scale));
        weight_scales
            .iter()
            .map(|&sw| Self::from_real(si * f64::from(sw) / so))
            .collect()
    }
}

/// An int8 output clamp [min, max] (the fused activation).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Activation {
    /// Lowest output value.
    pub min: i8,
    /// Highest output value.
    pub max: i8,
}

impl Activation {
    /// No activation: the full int8 range.
    pub const NONE: Self = Self {
        min: i8::MIN,
        max: i8::MAX,
    };

    /// ReLU for an output with zero point `zero_point`: [Z_out, 127]
    /// (TFLite's `CalculateActivationRangeQuantized`, since real 0
    /// quantizes to exactly Z_out).
    pub fn relu(zero_point: i8) -> Self {
        Self {
            min: zero_point,
            max: i8::MAX,
        }
    }
}

/// The int8 output of accumulator `acc`: clamp(MBQM(acc, m, shift) + Z_out)
/// to the activation range (module docs).
pub fn requantize(acc: i32, rq: Requant, output_zero_point: i8, act: Activation) -> i8 {
    let v = multiply_by_quantized_multiplier(acc, rq.multiplier, rq.shift);
    let v = i64::from(v) + i64::from(output_zero_point);
    v.clamp(act.min.into(), act.max.into()) as i8
}
