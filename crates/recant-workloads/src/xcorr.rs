//! Cross-correlation of two real Q15 sequences, directly (exact integer) and
//! through the Q15 FFT of [`crate::fft`], and the lag of its maximum (the
//! leak-detection use: the lag of the peak is the delay between two sensors).
//!
//! # Definition
//!
//! For x of length Nx and y of length Ny,
//!
//! ```text
//! r[l] = Σ_n x[n + l] · y[n]      over every n with 0 ≤ n < Ny and 0 ≤ n + l < Nx,
//! ```
//!
//! for every lag l in −(Ny − 1) ..= Nx − 1. If x[n] = y[n − D] (x is y
//! delayed by D samples) the peak is at l = D; a negative D means x leads.
//!
//! # Direct form
//!
//! [`direct`] sums the products exactly in `i64`: each product is at most
//! 2^30 in magnitude, so the sum is exact for min(Nx, Ny) < 2^33.
//!
//! # FFT form, format and rounding
//!
//! [`via_fft`] uses N, the smallest power of two ≥ Nx + Ny − 1 (at most
//! 4096), so the circular correlation has no wrap-around. Both inputs are
//! zero-padded to N and transformed with [`fft::fft_q15`], giving
//! Xq ≈ X/N and Yq ≈ Y/N. The cross spectrum is formed per bin, exactly in
//! `i64`, and rounded once with a caller-chosen right shift s:
//!
//! ```text
//! R[k] = sat16( floor( (Xq[k]·conj(Yq[k]) + 2^(s−1)) / 2^s ) )   (no rounding term when s = 0)
//! ```
//!
//! per real and imaginary part. Then [`fft::ifft_q15`] gives a sequence
//! whose real part, at index l mod N, is the result for lag l; the
//! imaginary part is dropped. The result therefore stands for
//! r[l] / (N² · 2^s). The shift s sets the trade between resolution and
//! saturation of R; the caller picks it from the signal level. The error
//! against r[l] / (N²·2^s) follows from the FFT bound of [`crate::fft`];
//! the tests state and check it.

use alloc::vec;
use alloc::vec::Vec;

use crate::fft::{self, Cq15};

/// A correlation over consecutive lags: `values[i]` is the value at lag
/// `first_lag + i`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Correlation<T> {
    /// The lag of `values[0]`, −(Ny − 1).
    pub first_lag: isize,
    /// The values for lags `first_lag ..= first_lag + len − 1`.
    pub values: Vec<T>,
}

impl<T: Copy + Ord> Correlation<T> {
    /// The lag of the largest value; on a tie, the smallest such lag.
    pub fn peak_lag(&self) -> isize {
        let mut best = 0;
        for (i, v) in self.values.iter().enumerate() {
            if *v > self.values[best] {
                best = i;
            }
        }
        self.first_lag + best as isize
    }
}

/// The FFT length used by [`via_fft`]: the smallest power of two ≥ nx + ny − 1.
pub fn fft_len(nx: usize, ny: usize) -> usize {
    (nx + ny - 1).next_power_of_two()
}

/// Refuse empty inputs.
fn check(x: &[i16], y: &[i16]) {
    assert!(
        !x.is_empty() && !y.is_empty(),
        "cross-correlation needs two non-empty sequences"
    );
}

/// The exact cross-correlation r[l] for every lag (module docs).
pub fn direct(x: &[i16], y: &[i16]) -> Correlation<i64> {
    check(x, y);
    let first_lag = -(y.len() as isize - 1);
    let mut values = vec![0i64; x.len() + y.len() - 1];
    direct_into(x, y, &mut values);
    Correlation { first_lag, values }
}

/// The exact cross-correlation without allocation: writes `r[l]` for
/// lags `-(y.len() - 1) .. x.len()` into `out` up to `out.len()`.
/// Other words of `out` keep their values; empty `x` or `y` writes nothing.
pub fn direct_into(x: &[i16], y: &[i16], out: &mut [i64]) {
    if x.is_empty() || y.is_empty() {
        return;
    }
    let y_last = y.len() - 1;
    let max_terms = x.len().min(y.len());
    let len = (x.len() + y_last).min(out.len());
    let mut idx = 0;
    while idx < len {
        let (x0, y0, terms) = if idx < y_last {
            (0, y_last - idx, max_terms.min(idx + 1))
        } else {
            let x0 = idx - y_last;
            (x0, 0, (x.len() - x0).min(max_terms))
        };
        let mut acc: i64 = 0;
        let mut k = 0;
        while k < terms {
            acc += i64::from(x[x0 + k]) * i64::from(y[y0 + k]);
            k += 1;
        }
        out[idx] = acc;
        idx += 1;
    }
}

/// floor((v + 2^(s−1))/2^s) (plain v when s = 0), saturated to `i16`.
fn shift_round_sat(v: i64, s: u32) -> i16 {
    let r = if s == 0 { v } else { (v + (1 << (s - 1))) >> s };
    r.clamp(i16::MIN.into(), i16::MAX.into()) as i16
}

/// Zero-pad a real sequence to a complex one of length n.
fn pad(x: &[i16], n: usize) -> Vec<Cq15> {
    let mut v = vec![Cq15::default(); n];
    for (d, &s) in v.iter_mut().zip(x) {
        d.re = s;
    }
    v
}

/// The cross-correlation through the Q15 FFT with cross-spectrum shift
/// `shift`; the values stand for r[l] / (N²·2^shift) (module docs).
pub fn via_fft(x: &[i16], y: &[i16], shift: u32) -> Correlation<i16> {
    check(x, y);
    assert!(shift < 48, "shift {shift} out of range");
    let n = fft_len(x.len(), y.len());
    assert!(
        n <= fft::MAX_LEN,
        "Nx + Ny − 1 = {} needs an FFT of {n} points; the Q15 FFT supports at most {}",
        x.len() + y.len() - 1,
        fft::MAX_LEN
    );
    let xs = fft::fft_q15(&pad(x, n));
    let ys = fft::fft_q15(&pad(y, n));
    let cross: Vec<Cq15> = xs
        .iter()
        .zip(&ys)
        .map(|(a, b)| {
            let (ar, ai) = (i64::from(a.re), i64::from(a.im));
            let (br, bi) = (i64::from(b.re), i64::from(b.im));
            Cq15 {
                re: shift_round_sat(ar * br + ai * bi, shift),
                im: shift_round_sat(ai * br - ar * bi, shift),
            }
        })
        .collect();
    let circ = fft::ifft_q15(&cross);
    let first_lag = -(y.len() as isize - 1);
    let values = (first_lag..x.len() as isize)
        .map(|l| circ[l.rem_euclid(n as isize) as usize].re)
        .collect();
    Correlation { first_lag, values }
}
