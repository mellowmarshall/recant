//! Q15 FIR checks: against an exact `i128` convolution followed by the
//! documented rounding (written independently with floor division), against
//! f64 convolution within ½ unit, streaming form = block form, and the
//! impulse response.
//!
//! Pseudo-random inputs come from the Numerical Recipes LCG
//! s ← 1664525·s + 1013904223 (mod 2^32), sample = top 16 bits as `i16`.

use core::f64::consts::PI;
use recant_workloads::fir::{self, Fir};

struct Lcg(u32);

impl Lcg {
    fn next_i16(&mut self) -> i16 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.0 >> 16) as u16 as i16
    }
}

/// A 31-tap Hamming-windowed sinc low-pass (cut-off 0.2 of the sample rate),
/// rounded to Q15.
fn lowpass_taps() -> Vec<i16> {
    let n = 31;
    let mid = (n - 1) as f64 / 2.0;
    (0..n)
        .map(|k| {
            let t = k as f64 - mid;
            let sinc = if t == 0.0 {
                0.4
            } else {
                (2.0 * PI * 0.2 * t).sin() / (PI * t)
            };
            let w = 0.54 - 0.46 * (2.0 * PI * k as f64 / (n - 1) as f64).cos();
            (sinc * w * 32768.0).round() as i16
        })
        .collect()
}

/// The test cases: (name, taps, input).
fn cases() -> Vec<(&'static str, Vec<i16>, Vec<i16>)> {
    let mut g = Lcg(31337);
    let noise: Vec<i16> = (0..500).map(|_| g.next_i16()).collect();
    let square: Vec<i16> = (0..300)
        .map(|i| if (i / 10) % 2 == 0 { 32767 } else { -32768 })
        .collect();
    let random_taps: Vec<i16> = (0..17).map(|_| g.next_i16()).collect();
    vec![
        ("lowpass on noise", lowpass_taps(), noise.clone()),
        ("lowpass on square", lowpass_taps(), square.clone()),
        (
            "random taps on noise (saturates)",
            random_taps.clone(),
            noise,
        ),
        ("random taps on square (saturates)", random_taps, square),
        ("extremes", vec![-32768; 4], vec![-32768; 12]),
        ("single tap", vec![12345], vec![-32768, 32767, 1, -1, 0]),
    ]
}

/// The documented output step written from its definition: ⌊(acc + 2^14) /
/// 2^15⌋ with exact floor division, clamped to the `i16` range.
fn reference_round(acc: i128) -> i16 {
    (acc + (1 << 14))
        .div_euclid(1 << 15)
        .clamp(i16::MIN.into(), i16::MAX.into()) as i16
}

/// The exact convolution in `i128`: every pair (k, m) with k + m = n.
fn reference(taps: &[i16], x: &[i16]) -> Vec<i16> {
    let mut acc = vec![0i128; x.len()];
    for (k, &h) in taps.iter().enumerate() {
        for (m, &s) in x.iter().enumerate() {
            if k + m < x.len() {
                acc[k + m] += i128::from(h) * i128::from(s);
            }
        }
    }
    acc.into_iter().map(reference_round).collect()
}

/// Block form equals the exact convolution with the documented rounding,
/// bit for bit, including saturated outputs.
#[test]
fn block_matches_exact_convolution() {
    for (what, taps, x) in cases() {
        assert_eq!(fir::filter(&taps, &x), reference(&taps, &x), "{what}");
    }
}

/// Block form against the f64 convolution of the same Q15 values: within ½
/// unit of 2^−15 (the one rounding) wherever the exact value is in the
/// `i16` range; where it is above or below, the output is the saturation
/// limit. A slack of 1e-9 covers the f64 sum's own rounding.
#[test]
fn block_within_half_unit_of_f64() {
    for (what, taps, x) in cases() {
        let hf: Vec<f64> = taps.iter().map(|&h| f64::from(h) / 32768.0).collect();
        let xf: Vec<f64> = x.iter().map(|&s| f64::from(s)).collect();
        let yf = fir::filter_f64(&hf, &xf);
        for (n, (&q, &f)) in fir::filter(&taps, &x).iter().zip(&yf).enumerate() {
            if f > 32767.5 {
                assert_eq!(q, i16::MAX, "{what} n = {n}");
            } else if f < -32768.5 {
                assert_eq!(q, i16::MIN, "{what} n = {n}");
            } else {
                let err = (f64::from(q) - f).abs();
                assert!(err <= 0.5 + 1e-9, "{what} n = {n}: {err}");
            }
        }
    }
}

/// Streaming one sample at a time equals the block form; after `reset` the
/// filter starts at rest again.
#[test]
fn streaming_equals_block() {
    for (what, taps, x) in cases() {
        let mut f = Fir::new(&taps);
        let streamed: Vec<i16> = x.iter().map(|&s| f.push(s)).collect();
        assert_eq!(streamed, fir::filter(&taps, &x), "{what}");
        f.reset();
        let again: Vec<i16> = x.iter().map(|&s| f.push(s)).collect();
        assert_eq!(again, streamed, "{what} after reset");
    }
}

/// The impulse response is the taps: an impulse of −32768 (= −1.0 in Q15)
/// gives exactly −h[k] (no tap is −32768, so −h[k] fits), then zeros.
#[test]
fn impulse_response_is_taps() {
    let taps = lowpass_taps();
    let mut x = vec![0i16; taps.len() + 5];
    x[0] = -32768;
    let y = fir::filter(&taps, &x);
    for (k, &h) in taps.iter().enumerate() {
        assert_eq!(y[k], -h, "k = {k}");
    }
    assert!(y[taps.len()..].iter().all(|&v| v == 0));
}

/// The rounding at and next to the tie, from the rule ⌊(acc + 2^14)/2^15⌋:
/// with the single tap 1, acc = x, so x = 16384 (= 2^14, a tie) gives 1,
/// 16383 gives 0, −16384 (a tie) gives 0 (half up, toward +∞), −16385 gives
/// −1 (floor, not truncation toward zero), and −32768 gives −1.
#[test]
fn rounding_ties() {
    let x = [16384, 16383, -16384, -16385, -32768];
    let y = fir::filter(&[1], &x);
    assert_eq!(y, vec![1, 0, 0, -1, -1]);
    let mut f = Fir::new(&[1]);
    let streamed: Vec<i16> = x.iter().map(|&s| f.push(s)).collect();
    assert_eq!(streamed, y);
}
