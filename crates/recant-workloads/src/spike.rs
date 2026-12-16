//! Neural spike detection and template sorting on Q15 samples, in exact
//! integer arithmetic, with the wavelet band energy of a seizure detector.
//!
//! # Detector
//!
//! The input is a window `x` of `N` Q15 samples (`i16`). A snippet is `W`
//! samples, `x[a − P ..= a − P + W − 1]`, around the alignment point `a`,
//! with `P < W` samples before it. A full snippet fits in the window exactly
//! when `P ≤ a ≤ N − W + P`, so the detector looks only at these samples
//! (the alignment range):
//!
//! 1. The crossing `i0` is the first `i` in the alignment range with
//!    `x[i] < thr` (strictly below the threshold).
//! 2. The alignment point `a` is the index of the smallest sample in
//!    `x[i0 ..= min(i0 + S − 1, N − W + P)]`, the search span of `S` samples
//!    cut at the end of the alignment range; on a tie, the smallest index.
//!
//! A window with no crossing in the alignment range has no spike. A sample
//! outside the alignment range is never a crossing or an alignment point,
//! so a snippet always fits.
//!
//! # Classifier
//!
//! The distance of the snippet `s` to template `k` (`W` Q15 samples) is
//! `D_k = Σ_t (s[t] − T_k[t])²`, exact. The class is the `k` with the
//! smallest `D_k`; on a tie, the smallest such `k`.
//!
//! # Word sizes and overflow
//!
//! There is no rounding or saturation. A difference of two Q15 values is at
//! most `65535` in magnitude, so `D_k ≤ W · 65535²`, reached exactly when
//! each `s[t] − T_k[t]` is `−65535` (`s[t] = −32768`, `T_k[t] = 32767`) or
//! `65535` (`s[t] = 32767`, `T_k[t] = −32768`). [`distances`] gives `D_k` as
//! `u64`: it fits for every `W < 2^32`.
//!
//! # Seizure band energy
//!
//! [`detail_energy`] runs `L` levels of the integer D4 lifting of
//! [`crate::wavelet`] on the window: level `l` is
//! [`crate::wavelet::d4_forward_int_inplace`] on the samples `y[k · 2^l]`,
//! so the detail of level `l` is at the odd multiples of `2^l`. The energy is
//! the sum of the squares of the details of the levels `F..L`, exact in
//! `u64`. If the inputs of a level are at most `B ≥ 1` in magnitude, then
//! `|s1| ≤ (1 + K3/2^16) B + 1/2 < 2.74 B + 1`,
//! `|d1| ≤ B + |s1|/2 + 1/2 < 2.37 B + 1` (`|KA| + |KB| = 2^15`) and
//! `|s2| ≤ |s1| + |d1| < 5.11 B + 2 < 8 B`. A Q15 window has
//! `B = 2^15`, so after `L ≤ 3` levels every coefficient is below `2^24` in
//! magnitude (inside the range of [`crate::wavelet`], so the lifting does not
//! wrap), each square is below `2^48` and the energy of at most `N`
//! coefficients is below `N · 2^48`. These are upper bounds, not reached
//! values.

use crate::wavelet;
use alloc::vec::Vec;

/// The shape of the detector: the snippet length `w`, the samples `pre`
/// before the alignment point in a snippet, and the search span `span`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shape {
    /// Samples in a snippet, `W`.
    pub w: usize,
    /// Samples of a snippet before its alignment point, `P < W`.
    pub pre: usize,
    /// Samples of the search for the alignment point, `S ≥ 1`.
    pub span: usize,
}

/// One sorted spike: its alignment point, its class and the distance of its
/// snippet to that class.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spike {
    /// The alignment point `a`.
    pub align: usize,
    /// The class, the index of the nearest template.
    pub class: usize,
    /// The distance `D` of the snippet to the template of its class.
    pub dist: u64,
}

/// Refuse a shape that does not fit a window of `n` samples; give the last
/// index of the alignment range, `N − W + P`.
fn last(n: usize, s: Shape) -> usize {
    assert!(
        s.w >= 1 && s.pre < s.w && s.w <= n && s.span >= 1,
        "need 1 <= W <= N, P < W and S >= 1"
    );
    n - s.w + s.pre
}

/// The crossing `i0` of the module docs, or `None` when no sample of the
/// alignment range is below `thr`.
pub fn crossing(x: &[i16], thr: i32, s: Shape) -> Option<usize> {
    let hi = last(x.len(), s);
    (s.pre..=hi).find(|&i| i32::from(x[i]) < thr)
}

/// The alignment point of the crossing `cross`: the first index of the
/// smallest sample in the search span, cut at the end of the alignment range.
pub fn align(x: &[i16], cross: usize, s: Shape) -> usize {
    let hi = last(x.len(), s);
    assert!(
        (s.pre..=hi).contains(&cross),
        "the crossing is in the alignment range"
    );
    let end = (cross + s.span).min(hi + 1);
    let mut best = cross;
    for i in cross..end {
        if x[i] < x[best] {
            best = i;
        }
    }
    best
}

/// The distance of the snippet to each template, `D_k` of the module docs.
pub fn distances(snippet: &[i16], templates: &[Vec<i16>]) -> Vec<u64> {
    assert!(
        !templates.is_empty() && templates.iter().all(|t| t.len() == snippet.len()),
        "need K >= 1 templates of W samples"
    );
    templates
        .iter()
        .map(|t| {
            snippet
                .iter()
                .zip(t)
                .map(|(&a, &b)| {
                    let v = i64::from(a) - i64::from(b);
                    (v * v) as u64
                })
                .sum()
        })
        .collect()
}

/// The index of the smallest distance; on a tie, the smallest such index.
pub fn nearest(d: &[u64]) -> usize {
    let mut best = 0;
    for (k, &v) in d.iter().enumerate() {
        if v < d[best] {
            best = k;
        }
    }
    best
}

/// Detect and sort the spike of one window (module docs): `None` when the
/// window has no crossing.
pub fn sort(x: &[i16], thr: i32, templates: &[Vec<i16>], s: Shape) -> Option<Spike> {
    assert!(
        templates.iter().all(|t| t.len() == s.w),
        "need templates of W samples"
    );
    let cross = crossing(x, thr, s)?;
    let a = align(x, cross, s);
    let d = distances(&x[a - s.pre..a - s.pre + s.w], templates);
    let class = nearest(&d);
    Some(Spike {
        align: a,
        class,
        dist: d[class],
    })
}

/// The `levels`-level integer D4 lifting of the window, in place and
/// interleaved: the detail of level `l` at the odd multiples of `2^l`
/// (module docs).
pub fn d4_levels(x: &[i16], levels: usize) -> Vec<i32> {
    let n = x.len();
    assert!(
        (1..=3).contains(&levels) && n.is_multiple_of(1 << levels) && n >> (levels - 1) >= 4,
        "need 1 <= L <= 3, N a multiple of 2^L and N >> (L - 1) >= 4"
    );
    let mut y: Vec<i32> = x.iter().map(|&v| i32::from(v)).collect();
    for l in 0..levels {
        let stride = 1 << l;
        let mut a: Vec<i32> = y.iter().step_by(stride).copied().collect();
        wavelet::d4_forward_int_inplace(&mut a);
        for (k, v) in a.into_iter().enumerate() {
            y[k * stride] = v;
        }
    }
    y
}

/// The energy of the details of the levels `first..levels` of
/// [`d4_levels`]: the sum of their squares (module docs).
pub fn detail_energy(x: &[i16], levels: usize, first: usize) -> u64 {
    let y = d4_levels(x, levels);
    (first..levels)
        .flat_map(|l| ((1 << l)..y.len()).step_by(2 << l))
        .map(|i| {
            let v = i64::from(y[i]);
            (v * v) as u64
        })
        .sum()
}
