//! Haar and Daubechies-4 (D4) one-level discrete wavelet transforms, with
//! periodic boundary handling: an exactly invertible integer lifting form and
//! an f64 orthonormal filter-bank form.
//!
//! All transforms take a signal of even length N and give N/2 approximation
//! (low-pass) and N/2 detail (high-pass) coefficients. The boundary is
//! periodic: index m stands for m mod N (and coefficient index n for
//! n mod N/2). A multi-level transform applies the same step again to the
//! approximation.
//!
//! # f64 filter banks
//!
//! Haar: a[n] = (x[2n] + x[2n+1])/√2, d[n] = (x[2n] − x[2n+1])/√2.
//!
//! D4 (Daubechies, *Ten Lectures on Wavelets*, 1992, §6.4, Table 6.1 with
//! Σh = √2): h = ((1+√3), (3+√3), (3−√3), (1−√3)) / (4√2), and the
//! high-pass g[k] = (−1)^k · h[3 − k]. Analysis:
//! a[n] = Σ_k h[k]·x[2n + k], d[n] = Σ_k g[k]·x[2n + k]. The periodic
//! analysis matrix is orthogonal for N ≥ 4, so synthesis is its transpose:
//! x[2n + k] += h[k]·a[n] + g[k]·d[n]. g has two vanishing moments
//! (Σ g[k] = Σ k·g[k] = 0), so a linear ramp gives d[n] = 0 for every n whose
//! window 2n..2n+3 does not wrap (all n but N/2 − 1).
//!
//! # Integer lifting
//!
//! Haar, the S-transform: d = x[2n] − x[2n+1], s = x[2n+1] + ⌊d/2⌋
//! (= ⌊(x[2n] + x[2n+1])/2⌋). Inverse: x[2n+1] = s − ⌊d/2⌋, x[2n] = d +
//! x[2n+1].
//!
//! D4, the lifting factorization of Daubechies and Sweldens ("Factoring
//! wavelet transforms into lifting steps", 1998, §7), with even samples
//! e[n] = x[2n] and odd samples o[n] = x[2n+1]:
//!
//! ```text
//! s1[n] = e[n] + P(K3 · o[n])
//! d1[n] = o[n] − P(KA · s1[n] + KB · s1[n − 1])
//! s2[n] = s1[n] − d1[n + 1]
//! ```
//!
//! with P(v) = ⌊(v + 2^15) / 2^16⌋ (round half up of a Q16 product) and the
//! Q16 constants K3 = round(√3·2^16) = 113512, KA = round(√3/4·2^16) = 28378,
//! KB = round((√3 − 2)/4·2^16) = −4390. The outputs are the approximation s2
//! and the detail d1. The final normalization of the real factorization is
//! left out because it is not an integer-invertible step. Without rounding,
//! the lifting equals the f64 filter bank exactly: a[n] = s2[n]·(√3 − 1)/√2
//! and d[n] = −d1[n + 1]·(√3 + 1)/√2 (indices periodic); the tests check this
//! within the error of the rounding. Each lifting step adds to one channel a function
//! of the other channel only, so the inverse runs the steps backwards with
//! subtraction and recomputes the same P values: reconstruction is exact for
//! every input, whatever the rounding of P.
//!
//! Integer range: inputs must satisfy |x| ≤ 2^24. Then s1, d1 and s2 are
//! below 2^27 in magnitude and every product fits an `i64`.

use alloc::vec::Vec;

/// Q16 √3 for the integer D4 lifting.
pub const K3: i64 = 113_512;
/// Q16 √3/4 for the integer D4 lifting.
pub const KA: i64 = 28_378;
/// Q16 (√3 − 2)/4 for the integer D4 lifting.
pub const KB: i64 = -4_390;

/// The largest input magnitude the integer transforms accept.
pub const MAX_INT_INPUT: i32 = 1 << 24;

/// Refuse an odd or empty length (and, for D4, a length below 4).
fn check_len(n: usize, min: usize) {
    assert!(
        n >= min && n.is_multiple_of(2),
        "wavelet length {n} must be even and at least {min}"
    );
}

/// Split a signal into even and odd samples, as i64, checking the range.
fn split_int(x: &[i32], min: usize) -> (Vec<i64>, Vec<i64>) {
    check_len(x.len(), min);
    assert!(
        x.iter().all(|v| v.unsigned_abs() <= MAX_INT_INPUT as u32),
        "integer wavelet input out of range"
    );
    let e = x.iter().step_by(2).map(|&v| i64::from(v)).collect();
    let o = x.iter().skip(1).step_by(2).map(|&v| i64::from(v)).collect();
    (e, o)
}

/// Interleave even and odd samples back into one signal.
fn merge_int(e: &[i64], o: &[i64]) -> Vec<i32> {
    e.iter()
        .zip(o)
        .flat_map(|(&a, &b)| [a, b])
        .map(|v| i32::try_from(v).expect("reconstructed sample fits i32"))
        .collect()
}

/// One pair step of the integer Haar (S-transform) lifting analysis:
/// `d = even - odd`, `s = odd + ⌊d / 2⌋` (wrapping on full `i32`; exact for
/// `|even|, |odd| ≤ MAX_INT_INPUT`).
pub fn haar_step_int(even: i32, odd: i32) -> (i32, i32) {
    let d = even.wrapping_sub(odd);
    let s = odd.wrapping_add(d >> 1);
    (s, d)
}

/// Integer Haar (S-transform) analysis: (approximation s, detail d).
pub fn haar_forward_int(x: &[i32]) -> (Vec<i32>, Vec<i32>) {
    let (e, o) = split_int(x, 2);
    e.iter()
        .zip(&o)
        .map(|(&a, &b)| haar_step_int(a as i32, b as i32))
        .unzip()
}

/// Integer Haar (S-transform) synthesis, the exact inverse of
/// [`haar_forward_int`].
pub fn haar_inverse_int(s: &[i32], d: &[i32]) -> Vec<i32> {
    assert_eq!(s.len(), d.len(), "channel lengths differ");
    let o: Vec<i64> = s
        .iter()
        .zip(d)
        .map(|(&ss, &dd)| i64::from(ss) - (i64::from(dd) >> 1))
        .collect();
    let e: Vec<i64> = d.iter().zip(&o).map(|(&dd, b)| i64::from(dd) + b).collect();
    merge_int(&e, &o)
}

/// P(v) = ⌊(v + 2^15)/2^16⌋.
fn p16(v: i64) -> i64 {
    v.wrapping_add(1 << 15) >> 16
}

/// First integer D4 lifting step on one `(even, odd)` sample pair:
/// `s1 = even + P(K3 · odd)` (exact for `|even|, |odd| ≤ MAX_INT_INPUT`).
pub fn d4_step1_int(even: i32, odd: i32) -> i32 {
    i64::from(even).wrapping_add(p16(K3.wrapping_mul(i64::from(odd)))) as i32
}

/// Predict term of the second integer D4 lifting step:
/// `P(KA · s_cur + KB · s_prev)` (exact for `|s_cur|, |s_prev| < 2^27`).
pub fn d4_predict_int(s_cur: i32, s_prev: i32) -> i32 {
    p16(KA
        .wrapping_mul(i64::from(s_cur))
        .wrapping_add(KB.wrapping_mul(i64::from(s_prev)))) as i32
}

/// The predict term of the second lifting step at index n.
fn d4_predict_term(s1: &[i64], n: usize) -> i64 {
    let h = s1.len();
    p16(KA * s1[n] + KB * s1[(n + h - 1) % h])
}

/// Integer D4 lifting analysis: (approximation s2, detail d1), module docs.
pub fn d4_forward_int(x: &[i32]) -> (Vec<i32>, Vec<i32>) {
    check_len(x.len(), 4);
    assert!(
        x.iter().all(|v| v.unsigned_abs() <= MAX_INT_INPUT as u32),
        "integer wavelet input out of range"
    );
    let mut coeffs = x.to_vec();
    d4_forward_int_inplace(&mut coeffs);
    coeffs
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&[s, d]| (s, d))
        .unzip()
}

#[doc = "Apply one integer D4 step in place with interleaved approximation and detail."]
#[doc = "Lengths below four and odd lengths leave the signal as it was."]
pub fn d4_forward_int_inplace(x: &mut [i32]) {
    let len = x.len();
    if len < 4 || !len.is_multiple_of(2) {
        return;
    }

    let mut i = 0;
    while i < len {
        x[i] = d4_step1_int(x[i], x[i + 1]);
        i += 2;
    }

    let mut i = 0;
    let mut prev = len - 2;
    while i < len {
        x[i + 1] = x[i + 1].wrapping_sub(d4_predict_int(x[i], x[prev]));
        prev = i;
        i += 2;
    }

    let mut i = 0;
    while i < len {
        let next = if i + 2 == len { 0 } else { i + 2 };
        x[i] = x[i].wrapping_sub(x[next + 1]);
        i += 2;
    }
}

/// Integer D4 lifting synthesis, the exact inverse of [`d4_forward_int`].
pub fn d4_inverse_int(s2: &[i32], d1: &[i32]) -> Vec<i32> {
    assert_eq!(s2.len(), d1.len(), "channel lengths differ");
    check_len(2 * s2.len(), 4);
    let h = s2.len();
    let d1: Vec<i64> = d1.iter().map(|&v| i64::from(v)).collect();
    let s1: Vec<i64> = (0..h).map(|n| i64::from(s2[n]) + d1[(n + 1) % h]).collect();
    let o: Vec<i64> = (0..h).map(|n| d1[n] + d4_predict_term(&s1, n)).collect();
    let e: Vec<i64> = s1.iter().zip(&o).map(|(a, b)| a - p16(K3 * b)).collect();
    merge_int(&e, &o)
}

/// f64 orthonormal Haar analysis: (approximation, detail).
pub fn haar_forward_f64(x: &[f64]) -> (Vec<f64>, Vec<f64>) {
    check_len(x.len(), 2);
    let r = core::f64::consts::FRAC_1_SQRT_2;
    x.chunks(2)
        .map(|p| ((p[0] + p[1]) * r, (p[0] - p[1]) * r))
        .unzip()
}

/// f64 orthonormal Haar synthesis, the inverse of [`haar_forward_f64`].
pub fn haar_inverse_f64(a: &[f64], d: &[f64]) -> Vec<f64> {
    assert_eq!(a.len(), d.len(), "channel lengths differ");
    let r = core::f64::consts::FRAC_1_SQRT_2;
    a.iter()
        .zip(d)
        .flat_map(|(&s, &t)| [(s + t) * r, (s - t) * r])
        .collect()
}

#[cfg(feature = "std")]
/// The D4 low-pass filter h0..h3 = ((1+√3), (3+√3), (3−√3), (1−√3))/(4√2).
pub fn d4_lowpass() -> [f64; 4] {
    let s3 = 3f64.sqrt();
    let k = 4.0 * 2f64.sqrt();
    [
        (1.0 + s3) / k,
        (3.0 + s3) / k,
        (3.0 - s3) / k,
        (1.0 - s3) / k,
    ]
}

#[cfg(feature = "std")]
/// The D4 high-pass filter g[k] = (−1)^k · h[3 − k].
pub fn d4_highpass() -> [f64; 4] {
    let h = d4_lowpass();
    [h[3], -h[2], h[1], -h[0]]
}

#[cfg(feature = "std")]
/// f64 D4 filter-bank analysis with periodic boundary: (approximation,
/// detail), module docs.
pub fn d4_forward_f64(x: &[f64]) -> (Vec<f64>, Vec<f64>) {
    check_len(x.len(), 4);
    let (h, g) = (d4_lowpass(), d4_highpass());
    let n = x.len();
    (0..n / 2)
        .map(|i| {
            (0..4).fold((0.0, 0.0), |(a, d), k| {
                let v = x[(2 * i + k) % n];
                (a + h[k] * v, d + g[k] * v)
            })
        })
        .unzip()
}

#[cfg(feature = "std")]
/// f64 D4 filter-bank synthesis, the transpose (= inverse) of
/// [`d4_forward_f64`].
pub fn d4_inverse_f64(a: &[f64], d: &[f64]) -> Vec<f64> {
    assert_eq!(a.len(), d.len(), "channel lengths differ");
    let n = 2 * a.len();
    check_len(n, 4);
    let (h, g) = (d4_lowpass(), d4_highpass());
    let mut x = alloc::vec![0.0; n];
    for i in 0..n / 2 {
        for k in 0..4 {
            x[(2 * i + k) % n] += h[k] * a[i] + g[k] * d[i];
        }
    }
    x
}
