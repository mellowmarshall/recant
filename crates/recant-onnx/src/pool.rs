//! Average pooling (#968): QDQ `AveragePool` (1-D and 2-D) and
//! `GlobalAveragePool`, which ONNX Runtime 1.32.0 runs as
//! `com.microsoft.QLinearAveragePool` and `QLinearGlobalAveragePool`.
//! Both are measured against live ORT on every int8 input pair of
//! scales the records hold (`data/*_ort.tsv`); the two kernels compute
//! differently:
//!
//! - **`QLinearGlobalAveragePool`** is MLAS's integer kernel: the exact
//!   sum `K = sum (x - zx)` over the `N` pixels of a channel, then
//!   `crate::requant::requant(K, s)` with `s = sx / (sy * N)` in `f32`
//!   (rounded half to even, then `zy` added). MLAS refuses `N >= 2^24` and
//!   `s` outside `[2^-32, 256)`, so the importer does too.
//! - **`QLinearAveragePool`** dequantizes in `f32` and averages in
//!   `f32`: `d_i = sx * f32(x_i - zx)`, summed in window order from 0,
//!   divided by the count (the window's in-input taps, or the whole kernel
//!   when `count_include_pad = 1`), divided by `sy`, plus `f32(zy)`, then
//!   rounded half to even and clamped ([`AvgPool::forward`]). The zero
//!   point is added before the rounding.
//!
//! **The program's tables** ([`AvgPool::blocks`], one ROM block per
//! `(m, count)` key, `m` the taps of a window):
//!
//! - a global pool, or an `AveragePool` whose float sum is exact: the
//!   program sums the window's int8 words (`S = sum x_i`, so `K = S - zx *
//!   m`) and searches a 255-step table over `S`, as a layer does. The sum
//!   is exact when `M * 255 * m < 2^24`, `M` the odd part of `sx`'s
//!   significand: then every `d_i` and partial sum is `sx` times an
//!   integer below `2^24 / M`, so ORT's sum is exactly `sx * K`;
//! - any other `AveragePool` window of 1 or 2 taps: a table of ORT's
//!   float chain over the ordered int8 taps (256 or 65,536 words), read by
//!   them, as a residual `Add`'s table is;
//! - any other `AveragePool` window is refused by name. `quantize_static`
//!   gives an AveragePool one scale and zero point on both sides, so its
//!   exact average `K / count` is often a half-way case, and there the
//!   `f32` roundings of ORT's sum can move its output by one step: which
//!   way depends on the order of the window's values (the committed 2x2
//!   windows of a trained model showed it on real images), which no table
//!   over the sum follows and no table over 3 or more taps fits.

use crate::ImportError;
use crate::conv::{MAX_SPATIAL, Reader, Window, window};
use crate::graph::QParams;
use crate::proto::Node;
use crate::qparams::{attr, label, refuse};
use crate::requant::{QMAX, QMIN, requant, thresholds_by};
use crate::wellformed::Flow;

/// One average pooling stage over a `[c, input..]` value.
#[derive(Clone, Debug, PartialEq)]
pub struct AvgPool {
    /// The window (for a global pool, the whole input at stride 1).
    pub window: Window,
    /// The input params.
    pub x: QParams,
    /// The output params.
    pub y: QParams,
    /// `count_include_pad = 1`: the divisor is the whole kernel.
    pub include_pad: bool,
    /// A `GlobalAveragePool`: MLAS's integer average.
    pub global: bool,
}

/// One table's key: the taps `m` of a window and its divisor.
pub type Key = (usize, usize);

/// A pool node's reading: its window, `count_include_pad` and whether it
/// is global.
pub(crate) type Read = (Window, bool, bool);

/// The `AveragePool` or `GlobalAveragePool` `n` over the flow's value, and
/// the flow after it. A global pool has no attributes and reads `[c, l]`
/// or `[c, h, w]`.
pub(crate) fn read(n: &Node, flow: &mut Flow) -> Result<Read, ImportError> {
    if n.op == "AveragePool" {
        let w = window(n, Reader::AvgPool, flow)?;
        let pad = n
            .attrs
            .iter()
            .any(|a| a.name == "count_include_pad" && a.i == Some(1));
        return Ok((w, pad, false));
    }
    if let Some(a) = n.attrs.first() {
        return Err(attr(n, &a.name, "a GlobalAveragePool has no attributes"));
    }
    let [c, input @ ..] = flow.dims.as_slice() else {
        return refuse(format!("{} reads a value of rank 1", label(n)));
    };
    if !(1..=MAX_SPATIAL).contains(&input.len()) {
        return refuse(format!(
            "{} reads a value of rank {}: [N, C, L] or [N, C, H, W] is read",
            label(n),
            input.len() + 2
        ));
    }
    let rank = input.len();
    let w = Window {
        c_in: *c,
        c_out: *c,
        input: input.to_vec(),
        output: vec![1; rank],
        kernel: input.to_vec(),
        strides: vec![1; rank],
        pads: vec![0; rank],
    };
    flow.dims = std::iter::once(*c).chain(vec![1; rank]).collect();
    Ok((w, false, true))
}

impl AvgPool {
    /// The stage `r` read by [`read`], between the input params `x` and
    /// the output params `y`; a global pool refused where MLAS refuses.
    pub(crate) fn new(r: Read, x: QParams, y: QParams) -> Result<AvgPool, ImportError> {
        let (window, include_pad, global) = r;
        let p = AvgPool {
            window,
            x,
            y,
            include_pad,
            global,
        };
        let n: usize = p.window.input.iter().product();
        let s = p.scale(n);
        match !global || (n < 1 << 24 && (2f32.powi(-32)..256.0).contains(&s)) {
            true => Ok(p),
            false => Err(ImportError::Graph(format!(
                "a GlobalAveragePool of {n} pixels at scale {s}: MLAS reads fewer than 2^24 at a scale in [2^-32, 256)"
            ))),
        }
    }

    /// MLAS's requantization scale of a global pool of `n` pixels.
    fn scale(&self, n: usize) -> f32 {
        self.x.scale / (self.y.scale * n as f32)
    }

    /// Output `j`'s input indices and its divisor.
    pub fn taps(&self, j: usize) -> (Vec<usize>, usize) {
        let taps = self.window.pool_taps(j);
        let count = match self.include_pad {
            true => self.window.kernel.iter().product(),
            false => taps.len(),
        };
        (taps, count)
    }

    /// The golden: ORT 1.32.0's `QLinearGlobalAveragePool` or
    /// `QLinearAveragePool` on the int8 input `x`.
    pub fn forward(&self, x: &[i32]) -> Vec<i32> {
        (0..self.window.outputs())
            .map(|j| {
                let (taps, count) = self.taps(j);
                if self.global {
                    let k: i32 = taps.iter().map(|i| x[*i] - self.x.zero).sum();
                    return requant(k, self.scale(count), self.y.zero, false);
                }
                self.finish(self.sum(taps.iter().map(|i| x[*i])), count)
            })
            .collect()
    }

    /// `QLinearAveragePool` after its float sum `s` over `count`.
    fn finish(&self, s: f32, count: usize) -> i32 {
        let z = s / count as f32 / self.y.scale + self.y.zero as f32;
        z.round_ties_even().clamp(QMIN as f32, QMAX as f32) as i32
    }

    /// The tables' keys, and each output's key index.
    pub fn keys(&self) -> (Vec<Key>, Vec<usize>) {
        let per: Vec<Key> = (0..self.window.outputs())
            .map(|j| {
                let (t, c) = self.taps(j);
                (t.len(), c)
            })
            .collect();
        let mut keys = per.clone();
        keys.sort_unstable();
        keys.dedup();
        let at = per
            .iter()
            .map(|k| keys.binary_search(k).unwrap_or(0))
            .collect();
        (keys, at)
    }

    /// ORT's float sum of the window `x` (in window order, from 0).
    fn sum(&self, x: impl Iterator<Item = i32>) -> f32 {
        x.fold(0f32, |s, v| s + self.x.scale * (v - self.x.zero) as f32)
    }

    /// The program's output at the int8 window sum `s` of key `(m,
    /// count)`: the golden on the sum `K = s - zx * m` (for an
    /// `AveragePool`, its float chain on `sx * K`, exact when
    /// [`AvgPool::lut`] is `Ok(false)`).
    pub fn value(&self, (m, count): Key, s: i32) -> i32 {
        let k = i64::from(s) - i64::from(self.x.zero) * m as i64;
        match self.global {
            true => requant(k as i32, self.scale(count), self.y.zero, false),
            false => self.finish((f64::from(self.x.scale) * k as f64) as f32, count),
        }
    }

    /// Whether key `(m, _)` of stage `index` reads a table of its ordered
    /// taps (`true`) or a step table over its sum (`false`); refused when
    /// neither is exact.
    pub fn lut(&self, (m, _): Key, index: usize) -> Result<bool, ImportError> {
        let sx = self.x.scale;
        let bits = sx.to_bits() & 0x7f_ffff | 0x80_0000;
        let odd = u64::from(bits >> bits.trailing_zeros());
        let exact = sx.is_normal()
            && (sx * (255 * m) as f32).is_finite()
            && odd * 255 * (m as u64) < 1 << 24;
        match (self.global || exact, m <= 2) {
            (true, _) => Ok(false),
            (false, true) => Ok(true),
            (false, false) => Err(ImportError::Graph(format!(
                "stage {index}: an AveragePool window of {m} taps at input scale {sx}: ORT's f32 sum is inexact, so its output can depend on the order of the window's values"
            ))),
        }
    }

    /// Each key's ROM block (stage `index`, for the refusal): 255
    /// thresholds over the int8 window sum, or the output of every ordered
    /// window of 1 or 2 taps (entry `256 (a + 128) + (b + 128)`).
    pub fn blocks(&self, index: usize) -> Result<Vec<Vec<i32>>, ImportError> {
        let (keys, _) = self.keys();
        let mut out = Vec::with_capacity(keys.len());
        for key in keys {
            let words = match self.lut(key, index)? {
                false => {
                    let range = (QMIN * key.0 as i32, QMAX * key.0 as i32);
                    thresholds_by(|s| self.value(key, s), range)
                }
                true if key.0 == 1 => (QMIN..=QMAX)
                    .map(|a| self.finish(self.sum([a].into_iter()), key.1))
                    .collect(),
                true => (QMIN..=QMAX)
                    .flat_map(|a| (QMIN..=QMAX).map(move |b| (a, b)))
                    .map(|(a, b)| self.finish(self.sum([a, b].into_iter()), key.1))
                    .collect(),
            };
            out.push(words);
        }
        Ok(out)
    }
}
