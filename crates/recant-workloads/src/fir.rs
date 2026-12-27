//! Real FIR filter (direct-form convolution), y[n] = Σ_k h[k]·x[n − k], in a
//! Q15 integer version (streaming and block forms) and an f64 version.
//!
//! # Q15 format, rounding and overflow
//!
//! Taps h[k] and samples x[n] are `i16` in Q15 (v stands for v/2^15).
//! Samples before the first one are zero (the filter starts at rest).
//!
//! The accumulator is an `i64` and holds the exact sum
//! `acc = Σ_k h[k]·x[n − k]` in units of 2^−30. Each product has
//! |h·x| ≤ 2^30, so the sum cannot overflow for fewer than 2^33 taps (the
//! constructors refuse more).
//!
//! The output is rounded and saturated once:
//! `y[n] = sat16( floor( (acc + 2^14) / 2^15 ) )`, that is round half up
//! (toward +∞ on a tie) to Q15, then clamp to [−32768, 32767]. There is no
//! other rounding or saturation, so |y[n] − acc/2^15| ≤ ½ whenever acc/2^15
//! is in [−32768, 32767].

use alloc::vec;
use alloc::vec::Vec;

/// Fewer taps than this keep the `i64` accumulator exact.
pub(crate) const MAX_TAPS: u64 = 1 << 33;

/// Refuse an empty tap list or one too long for the exact accumulator.
fn check_taps(taps: &[i16]) {
    assert!(
        !taps.is_empty() && (taps.len() as u64) < MAX_TAPS,
        "tap count out of range"
    );
}

/// The documented output step: floor((acc + 2^14)/2^15), saturated to `i16`.
pub fn round_sat_q15(acc: i64) -> i16 {
    ((acc + (1 << 14)) >> 15).clamp(i16::MIN.into(), i16::MAX.into()) as i16
}

/// A streaming Q15 FIR filter: one sample in, one sample out.
#[derive(Clone, Debug)]
pub struct Fir {
    taps: Vec<i16>,
    /// `history[k]` is x[n − k] once sample n has been pushed.
    history: Vec<i16>,
}

impl Fir {
    /// A filter at rest with the given Q15 taps (at least one).
    pub fn new(taps: &[i16]) -> Self {
        check_taps(taps);
        Self {
            taps: taps.to_vec(),
            history: vec![0; taps.len()],
        }
    }

    /// Feed sample x[n] and return y[n].
    pub fn push(&mut self, x: i16) -> i16 {
        self.history.rotate_right(1);
        self.history[0] = x;
        let acc: i64 = self
            .taps
            .iter()
            .zip(&self.history)
            .map(|(&h, &s)| i64::from(h) * i64::from(s))
            .sum();
        round_sat_q15(acc)
    }

    /// Return to rest (all past samples zero).
    pub fn reset(&mut self) {
        self.history.fill(0);
    }
}

/// The block form: filter `x` from rest; the output has the length of `x`.
pub fn filter(taps: &[i16], x: &[i16]) -> Vec<i16> {
    check_taps(taps);
    #[cfg(all(feature = "xcv", target_arch = "riscv32"))]
    if let Some(y) = crate::xcv::fir_filter(taps, x) {
        return y;
    }
    let mut y = vec![0; x.len()];
    filter_into(taps, x, &mut y);
    y
}

#[doc = "The block form without allocation: `y[n]` for each `n` below the lengths of both `x` and `y`, from rest."]
#[doc = "Other words of `y` keep their values."]
pub fn filter_into(taps: &[i16], x: &[i16], y: &mut [i16]) {
    let len = x.len().min(y.len());
    let mut n = 0;
    while n < len {
        let terms = taps.len().min(n + 1);
        let mut acc: i64 = 0;
        let mut k = 0;
        while k < terms {
            acc += i64::from(taps[k]) * i64::from(x[n - k]);
            k += 1;
        }
        y[n] = round_sat_q15(acc);
        n += 1;
    }
}

/// The f64 version of the block form: y[n] = Σ h[k]·x[n − k], from rest.
pub fn filter_f64(taps: &[f64], x: &[f64]) -> Vec<f64> {
    (0..x.len())
        .map(|n| {
            taps.iter()
                .enumerate()
                .take(n + 1)
                .map(|(k, &h)| h * x[n - k])
                .sum()
        })
        .collect()
}
