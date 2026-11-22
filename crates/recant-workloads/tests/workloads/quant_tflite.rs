//! The TFLite / gemmlowp fixed-point helpers of `quant` against the values
//! and reference functions of their own unit tests, read from the source
//! files (fetched from GitHub master on 2026-11-02):
//!
//! - TFLite `tensorflow/lite/kernels/internal/quantization_util_test.cc`
//!   (cited below as `quantization_util_test.cc`, by `TEST` name);
//! - gemmlowp `test/test_fixedpoint.cc` (the `RoundingDivideByPOTOp`
//!   reference, the `test_mul` tolerance and `MakeTestVals`);
//! - gemmlowp `fixedpoint/fixedpoint.h` (the saturating case of
//!   `SaturatingRoundingDoublingHighMul`, a definition rather than a test).
//!
//! Then `multiply_by_quantized_multiplier` against an `i128` reference
//! written from the formula round₂(round₁(x·2^ℓ·m / 2^31) / 2^r), with
//! round₁ = round half up and round₂ = round half away from zero (the
//! documented tie rules), over many values including the extremes, and
//! within one of the single exact rounding of x·m·2^(shift−31).
//!
//! Pseudo-random values come from the Numerical Recipes LCG in
//! `quant_ref` (value = state as `i32`); the `i128` reference is there too.

use crate::quant_ref;

use quant_ref::{Lcg, mbqm_reference, requant_reference};
use recant_workloads::quant::{
    Activation, Requant, multiply_by_quantized_multiplier as mbqm, quantize_multiplier, requantize,
    rounding_divide_by_pot as rdbp, saturating_rounding_doubling_high_mul as srdhm,
};

/// gemmlowp `test_fixedpoint.cc` `MakeTestVals`, without its 1000
/// `std::mt19937` values (their distribution is implementation-defined):
/// ±2^i + {−2, −1, 0, 1, 2} for i < 31 and the six int32 extremes.
fn gemmlowp_testvals() -> Vec<i32> {
    let mut v = Vec::new();
    for i in 0..31 {
        let p = 1i32 << i;
        for d in -2..=2 {
            v.push(p + d);
            v.push(-p + d);
        }
    }
    v.extend([i32::MIN, i32::MIN + 1, i32::MIN + 2]);
    v.extend([i32::MAX - 2, i32::MAX - 1, i32::MAX]);
    v
}

/// `quantization_util_test.cc`: `QuantizeMultiplierSmallerThanOneExp`,
/// `QuantizeMultiplierGreaterThanOne`, `QuantizeMultiplierUnderflow` and
/// `QuantizeMultiplierArray` (all four call `QuantizeMultiplier`).
#[test]
fn quantize_multiplier_matches_tflite_tests() {
    let cases: &[(&str, f64, i32, i32)] = &[
        ("SmallerThanOneExp", 0.25, 1_073_741_824, -1),
        ("SmallerThanOneExp", 0.50 - 5e-9, 2_147_483_627, -1),
        ("SmallerThanOneExp", 0.50 - 1e-10, 1_073_741_824, 0),
        ("SmallerThanOneExp", 0.50, 1_073_741_824, 0),
        ("SmallerThanOneExp", 0.75, 1_610_612_736, 0),
        ("SmallerThanOneExp", 1.0 - 1e-9, 2_147_483_646, 0),
        ("GreaterThanOne", 1.0 + 1e-11, 1_073_741_824, 1),
        ("GreaterThanOne", 1.25, 1_342_177_280, 1),
        ("GreaterThanOne", 1.50, 1_610_612_736, 1),
        ("GreaterThanOne", 1.75, 1_879_048_192, 1),
        ("GreaterThanOne", 2.0 - 1e-9, 2_147_483_647, 1),
        ("GreaterThanOne", 2.0 - 1e-11, 1_073_741_824, 2),
        ("GreaterThanOne", 2.0, 1_073_741_824, 2),
        // std::ldexp(1.0f, -31), (1.0f, -32), (0.99f, -32), (1.0f, -33).
        ("Underflow", 2f64.powi(-31), 1_073_741_824, -30),
        ("Underflow", 2f64.powi(-32), 1_073_741_824, -31),
        ("Underflow", f64::from(0.99f32) * 2f64.powi(-32), 0, 0),
        ("Underflow", 2f64.powi(-33), 0, 0),
    ];
    for &(test, d, m, s) in cases {
        assert_eq!(quantize_multiplier(d), (m, s), "{test}({d:e})");
    }
    // QuantizeMultiplierArray: weights and expected significands / shifts.
    let weights = [
        -4.0, -2.0, -1.0, -0.5, -0.25, -0.125, 0.0, 0.125, 0.25, 0.5, 1.0, 2.0, 4.0,
    ];
    let shifts = [3, 2, 1, 0, -1, -2, 0, -2, -1, 0, 1, 2, 3];
    for (&w, &s) in weights.iter().zip(&shifts) {
        let m = match w {
            w if w < 0.0 => -1_073_741_824,
            0.0 => 0,
            _ => 1_073_741_824,
        };
        assert_eq!(quantize_multiplier(w), (m, s), "Array({w})");
    }
}

/// `QuantizeMultiplierSmallerThanOneExp` dies for 1 − 1e−15 because "the
/// shift becomes" positive: `QuantizeMultiplier` rounds q·2^31 up to 2^31
/// and renormalizes to (2^30, 1). The same happens just below every power
/// of two, and the significand never reaches 2^31.
#[test]
fn quantize_multiplier_renormalizes_just_below_powers_of_two() {
    assert_eq!(quantize_multiplier(1.0 - 1e-15), (1 << 30, 1));
    for e in -30..30 {
        let below = 2f64.powi(e) * (1.0 - 1e-12);
        assert_eq!(
            quantize_multiplier(below),
            (1 << 30, e + 1),
            "2^{e}·(1 − 1e−12)"
        );
        let (m, _) = quantize_multiplier(2f64.powi(e) * (1.0 - 1e-9));
        assert!((1 << 30..i32::MAX).contains(&m));
    }
}

/// Over many reals, m·2^(shift−31) is within half a unit of the last place
/// (2^(shift−32)) of the real, and m is in [2^30, 2^31).
#[test]
fn quantize_multiplier_is_nearest() {
    let mut g = Lcg(84);
    for _ in 0..20_000 {
        let mant = 1.0 + f64::from(g.next_i32() as u32) / 4_294_967_296.0;
        let exp = (g.next_i32() as u32 % 50) as i32 - 30;
        let real = mant * 2f64.powi(exp);
        let (m, s) = quantize_multiplier(real);
        assert!((1 << 30..=i32::MAX).contains(&m), "{real:e}");
        let err = (f64::from(m) * 2f64.powi(s - 31) - real).abs();
        assert!(err <= 2f64.powi(s - 32), "{real:e}: m {m} shift {s}");
    }
}

/// `quantization_util_test.cc`, `MultiplyByQuantizedMultiplierInt32`
/// (double-rounding build, so the negative-multiplier cases apply).
#[test]
fn mbqm_matches_tflite_int32_test() {
    let qm = |x: i32, real: f64| {
        let (m, s) = quantize_multiplier(real);
        mbqm(x, m, s)
    };
    assert_eq!(qm(0, 0.1), 0);
    assert_eq!(qm(1, 0.0), 0);
    assert_eq!(qm(10000, 0.00097656), 10);
    assert_eq!(qm(-10000, 0.00097656), -10);
    assert_eq!(qm(i32::MIN, 0.00001), -21475);
    assert_eq!(qm(i32::MAX, 0.00001), 21475);
    assert_eq!(qm(10000, -0.00097656), -10);
    assert_eq!(qm(-10000, -0.00097656), 10);
    assert_eq!(qm(i32::MIN, -0.00001), 21475);
    assert_eq!(qm(i32::MAX, -0.00001), -21475);
    // "maximum possible x and quantized_multiplier", shift −3: expected is
    // TfLiteRound(x·m / 2^34) in double.
    let (x, m) = (i32::MAX, i32::MAX);
    let expected = ((i64::from(x) * i64::from(m)) as f64 / 2f64.powi(34)).round() as i32;
    assert_eq!(expected, 268_435_456);
    assert_eq!(mbqm(x, m, -3), expected);
    assert_eq!(mbqm(-x, m, -3), -expected);
}

/// gemmlowp `test_fixedpoint.cc` `RunTests`: `TestUnaryOp(
/// RoundingDivideByPOTOp(s), testvals)` for every s in [0, 32), whose
/// reference is `std::round(double(x) / 2^s)` with tolerance 0 (ties away
/// from zero; the division is exact in f64). Plus hand-worked ties.
#[test]
fn rounding_divide_by_pot_matches_gemmlowp() {
    let vals = gemmlowp_testvals();
    for s in 0..32 {
        for &x in &vals {
            let reference = (f64::from(x) / 2f64.powi(s)).round() as i32;
            assert_eq!(rdbp(x, s), reference, "RoundingDivideByPOT({x}, {s})");
        }
    }
    let ties = [
        (3, 1, 2),
        (-3, 1, -2),
        (1, 1, 1),
        (-1, 1, -1),
        (-5, 1, -3),
        (6, 2, 2),
        (-6, 2, -2),
        (-10, 2, -3),
        (-(1 << 30), 31, -1),
        (1 << 30, 31, 1),
        (i32::MIN, 31, -1),
        (i32::MIN, 1, -(1 << 30)),
    ];
    for (x, s, want) in ties {
        assert_eq!(rdbp(x, s), want, "tie {x} / 2^{s}");
    }
}

/// gemmlowp `test_fixedpoint.cc` `test_mul`: the FixedPoint product (raw
/// `SaturatingRoundingDoublingHighMul`) is within 1 of
/// `FromDouble(a·b)` = clamp(round(a·b / 2^31)) for all test-value pairs;
/// and `fixedpoint.h`: the one overflow, (INT32_MIN, INT32_MIN), gives
/// INT32_MAX. Then exactly: ⌊(a·b + 2^30) / 2^31⌋ in `i128` (round half
/// up) for every other pair, with the ties worked by hand.
#[test]
fn srdhm_matches_gemmlowp() {
    assert_eq!(srdhm(i32::MIN, i32::MIN), i32::MAX);
    let vals = gemmlowp_testvals();
    for &a in &vals {
        for &b in &vals {
            let r = (f64::from(a) * f64::from(b) / 2f64.powi(31)).round();
            let reference = r.clamp(i32::MIN.into(), i32::MAX.into()) as i64;
            let got = srdhm(a, b);
            assert!(
                (i64::from(got) - reference).abs() <= 1,
                "test_mul({a}, {b})"
            );
            if (a, b) != (i32::MIN, i32::MIN) {
                let exact = (i128::from(a) * i128::from(b) + (1 << 30)).div_euclid(1 << 31);
                assert_eq!(i128::from(got), exact, "SRDHM({a}, {b})");
            }
        }
    }
    assert_eq!(srdhm(1 << 30, 1), 1, "+0.5 rounds up");
    assert_eq!(srdhm(-(1 << 30), 1), 0, "−0.5 rounds up to 0");
    assert_eq!(srdhm(-3 << 29, 2), -1, "−1.5 rounds up to −1");
    assert_eq!(srdhm(3 << 29, 2), 2, "+1.5 rounds up to 2");
    assert_eq!(srdhm(i32::MIN, i32::MAX), -i32::MAX);
    assert_eq!(srdhm(i32::MIN, 1), -1);
    assert_eq!(srdhm(i32::MAX, i32::MAX), i32::MAX - 1);
}

/// The test multipliers: raw extremes and the quantized form of reals of
/// both signs over many magnitudes.
fn multipliers(g: &mut Lcg) -> Vec<i32> {
    let mut v = vec![
        i32::MIN,
        i32::MIN + 1,
        -1,
        0,
        1,
        1 << 30,
        (1 << 30) + 1,
        i32::MAX,
    ];
    for _ in 0..40 {
        v.push(g.next_i32());
        v.push(quantize_multiplier(f64::from(g.next_i32()) / 2f64.powi(40)).0);
    }
    v
}

#[test]
fn mbqm_matches_i128_reference() {
    let mut g = Lcg(2026);
    let mut xs = gemmlowp_testvals();
    xs.extend((0..200).map(|_| g.next_i32()));
    let ms = multipliers(&mut g);
    let mut checked = 0u64;
    for shift in -31..=31 {
        for &m in &ms {
            for &x in &xs {
                if let Some(want) = mbqm_reference(x, m, shift) {
                    assert_eq!(mbqm(x, m, shift), want, "MBQM({x}, {m}, {shift})");
                    checked += 1;
                }
            }
        }
    }
    assert!(checked > 1_000_000, "{checked}");
}

/// Double rounding is within one of the single rounding (half away from
/// zero) of the exact x·m·2^(shift−31), and does differ from it for some
/// inputs, which is why the model pins the double-rounding definition.
#[test]
fn mbqm_double_rounding_is_within_one_of_exact() {
    let mut g = Lcg(31);
    let mut differ = 0;
    for _ in 0..200_000 {
        let x = g.next_i32() >> (g.next_i32() as u32 % 31);
        let m = (g.next_i32() as u32 >> 1) as i32;
        let shift = -((g.next_i32() as u32 % 31) as i32);
        let den = 1i128 << (31 - shift);
        let p = i128::from(x) * i128::from(m);
        let exact = p.signum() * ((p.abs() + den / 2) / den);
        let got = i128::from(mbqm(x, m, shift));
        assert!((got - exact).abs() <= 1, "MBQM({x}, {m}, {shift})");
        differ += i32::from(got != exact);
    }
    assert!(differ > 0, "double rounding never showed");
}

#[test]
#[should_panic(expected = "overflows i32")]
fn mbqm_left_shift_overflow_panics() {
    mbqm(1 << 30, 1 << 30, 1);
}

/// Requantization adds the output zero point after the multiply and then
/// clamps: per tensor, per channel (multipliers built as (S_in·S_w)/S_out)
/// and with the ReLU range [Z_out, 127].
#[test]
fn requantize_adds_zero_point_then_clamps() {
    let rq = Requant::from_real(0.25);
    assert_eq!(
        rq,
        Requant {
            multiplier: 1 << 30,
            shift: -1
        }
    );
    assert_eq!(requantize(100, rq, 5, Activation::NONE), 30);
    assert_eq!(requantize(-100, rq, 5, Activation::NONE), -20);
    assert_eq!(
        requantize(-102, rq, 5, Activation::NONE),
        -21,
        "−25.5 → −26"
    );
    assert_eq!(requantize(102, rq, 5, Activation::NONE), 31, "25.5 → 26");
    assert_eq!(requantize(-100, rq, 5, Activation::relu(5)), 5);
    assert_eq!(requantize(10_000, rq, 5, Activation::NONE), 127);
    assert_eq!(requantize(-10_000, rq, 5, Activation::NONE), -128);
    assert_eq!(
        requantize(i32::MAX, Requant::from_real(0.5), 127, Activation::NONE),
        127
    );
    assert_eq!(
        requantize(i32::MIN, Requant::from_real(0.5), -128, Activation::NONE),
        -128
    );
    let pc = Requant::per_channel(0.5, &[0.01, 0.02, 0.003], 0.1);
    // The float32 scales widened to f64, multiplied, then divided.
    let w = |v: f32| f64::from(v);
    let reals = [
        w(0.5) * w(0.01) / w(0.1),
        w(0.5) * w(0.02) / w(0.1),
        w(0.5) * w(0.003) / w(0.1),
    ];
    for (got, real) in pc.iter().zip(reals) {
        assert_eq!(*got, Requant::from_real(real));
    }
    let mut g = Lcg(7);
    for _ in 0..50_000 {
        let acc = g.next_i32() >> 8;
        let zp = g.next_i8();
        let c = g.below(3);
        let (m, s) = (pc[c].multiplier, pc[c].shift);
        let want = requant_reference(acc.into(), m, s, zp, i8::MIN, i8::MAX);
        assert_eq!(requantize(acc, pc[c], zp, Activation::NONE), want);
        let relu = want.max(zp);
        assert_eq!(requantize(acc, pc[c], zp, Activation::relu(zp)), relu);
    }
}

/// `Requant::per_channel` computes (f64(S_in)·f64(S_w)) / f64(S_out) in
/// that order, as TFLite's `PopulateConvolutionQuantizationParams` does.
/// It equals that formula over many float32 scale triples. The product of
/// two widened f32 values is exact, so the other association
/// S_in·(S_w/S_out) differs only near a rounding tie of m; the four triples
/// below (found by a search over LCG scales) are such ties, and pin the
/// order.
#[test]
fn per_channel_follows_tflite_operation_order() {
    let mut g = Lcg(32);
    let mut scale = || f32::from_bits(0x3a00_0000 + (g.next_i32() as u32 >> 9)) * 4.0;
    for _ in 0..20_000 {
        let (si, sw, so) = (scale(), scale(), scale());
        let (a, b, c) = (f64::from(si), f64::from(sw), f64::from(so));
        let got = Requant::per_channel(si, &[sw], so)[0];
        assert_eq!(got, Requant::from_real(a * b / c), "{si:e} {sw:e} {so:e}");
    }
    let ties: [(u32, u32, u32, i32, i32); 4] = [
        (0x3c67_b2f7, 0x3b63_1d73, 0x3d2d_1be6, 1_275_000_958, -9),
        (0x3c0f_6942, 0x3b5c_8d74, 0x3d15_107f, 1_779_962_686, -10),
        (0x3c2e_7439, 0x3b63_7409, 0x3d57_38d1, 1_546_594_457, -10),
        (0x3c79_eea3, 0x3b5f_99d4, 0x3d78_7d3a, 1_886_592_655, -10),
    ];
    for (si, sw, so, m, shift) in ties {
        let (si, sw, so) = (f32::from_bits(si), f32::from_bits(sw), f32::from_bits(so));
        let got = Requant::per_channel(si, &[sw], so)[0];
        assert_eq!(
            got,
            Requant {
                multiplier: m,
                shift
            },
            "{si:e} {sw:e} {so:e}"
        );
        let other = Requant::from_real(f64::from(si) * (f64::from(sw) / f64::from(so)));
        assert_ne!(got, other, "the two orders agree for {si:e} {sw:e} {so:e}");
    }
}
