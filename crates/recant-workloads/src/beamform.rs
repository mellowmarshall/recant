//! Delay-and-sum beamformer for a uniform line array of `M` sensors, in exact
//! integer arithmetic on Q15 samples, with the power of each beam and the
//! index of the beam with the most power.
//!
//! # Definition
//!
//! The input is `M` windows of `N` Q15 samples (`i16`), one window for each
//! sensor, taken at the same instants. A steering table gives, for each of
//! the `B` beams, one integer sample delay for each sensor: `delays[b][m]`.
//! Samples before the first one are zero. Beam `b` is
//!
//! ```text
//! y_b[n] = Σ_m x_m[n − d],  d = delays[b][m],  over every m with n ≥ d,
//! ```
//!
//! for `n` in `0..N`, and its power is `P_b = Σ_n y_b[n]²`. The peak beam is
//! the index of the largest power; on a tie, the smallest such index.
//!
//! # Word sizes and overflow
//!
//! Each sum is exact and there is no rounding or saturation. A sample is at
//! most `2^15` in magnitude, so `|y_b[n]| ≤ M · 2^15`, and
//! `P_b ≤ N · M² · 2^30`. For `M = 4` and `N = 32` these are `2^17` and
//! `2^39`, reached when every sample is −32768 and the delays of a beam are
//! all zero. [`beams`] gives `y_b[n]` as `i32` and [`powers`] gives `P_b` as
//! `u64`: both fit whenever `M · N < 2^15`, the window sizes that a
//! 32767-word store can hold, since then `M · 2^15 < 2^30` and
//! `N · M² · 2^30 < 2^60`.
//!
//! # Steering
//!
//! [`steering`] builds the table of a uniform line array for the inter-sensor
//! delays `s` in `−S..=S` (`B = 2S + 1` beams, the broadside beam `s = 0` in
//! the middle): for `s ≥ 0`, sensor `m` is delayed by `(M − 1 − m) · s`; for
//! `s < 0`, by `m · |s|`. A plane wave that reaches sensor `m` at `m · s`
//! samples after sensor 0 then adds in phase in beam `s`.

use alloc::vec;
use alloc::vec::Vec;

/// Refuse an empty array or window, a window size that does not keep the
/// sums of the module docs in their words, a delay table of the wrong shape,
/// or a delay of `N` or more samples.
fn check(x: &[Vec<i16>], delays: &[Vec<usize>]) -> usize {
    let n = x.first().map_or(0, Vec::len);
    assert!(
        n > 0 && x.iter().all(|w| w.len() == n) && x.len() * n < 1 << 15,
        "need M >= 1 windows of one length N >= 1 with M * N < 2^15"
    );
    assert!(
        !delays.is_empty()
            && delays
                .iter()
                .all(|row| row.len() == x.len() && row.iter().all(|&d| d < n)),
        "need B >= 1 rows of M delays, each below N"
    );
    n
}

/// The beams: `beams(x, delays)[b][n]` is `y_b[n]` of the module docs.
pub fn beams(x: &[Vec<i16>], delays: &[Vec<usize>]) -> Vec<Vec<i32>> {
    let n = check(x, delays);
    delays
        .iter()
        .map(|row| {
            let mut y = vec![0i32; n];
            for (w, &d) in x.iter().zip(row) {
                for t in d..n {
                    y[t] += i32::from(w[t - d]);
                }
            }
            y
        })
        .collect()
}

/// The power of each beam, `Σ_n y_b[n]²`.
pub fn powers(y: &[Vec<i32>]) -> Vec<u64> {
    y.iter()
        .map(|beam| {
            beam.iter()
                .map(|&v| (i64::from(v) * i64::from(v)) as u64)
                .sum()
        })
        .collect()
}

/// The index of the largest power; on a tie, the smallest such index.
pub fn peak(p: &[u64]) -> usize {
    let mut best = 0;
    for (i, &v) in p.iter().enumerate() {
        if v > p[best] {
            best = i;
        }
    }
    best
}

/// The steering table of a uniform line array of `m` sensors for the
/// inter-sensor delays `−s..=s` (module docs).
pub fn steering(m: usize, s: usize) -> Vec<Vec<usize>> {
    (0..=2 * s)
        .map(|b| {
            (0..m)
                .map(|k| {
                    if b >= s {
                        (m - 1 - k) * (b - s)
                    } else {
                        k * (s - b)
                    }
                })
                .collect()
        })
        .collect()
}
