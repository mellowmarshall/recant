//! Convolution and pooling over 1-D (`[N, C, L]`) and 2-D
//! (`[N, C, H, W]`) values: the window geometry ([`Window`]), its taps
//! (compile-time im2col), the MaxPool golden ([`max_pool`]), and the
//! matcher's reading of `Conv`, `QLinearConv`, `MaxPool` and `AveragePool`
//! nodes (an average's arithmetic is [`crate::pool`]'s).
//!
//! **Geometry.** ONNX's explicit padding: per spatial dim `d`, a begin pad
//! `b_d` and an end pad `e_d` (`pads = [b_1.., e_1..]`), and the output
//! size `(in + b + e - k) / stride + 1`. A tap of output pixel `o` at
//! kernel offset `t` reads input `o * stride - b + t`; a tap outside the
//! input reads the padding. A convolution pads with the input zero point
//! `za`, so `(x - za) = 0` there: a padded tap adds exactly 0 to the
//! accumulator, and the importer leaves it out of the MACs and out of the
//! folded bias. A MaxPool ignores the padding (ONNX pads it with the
//! lowest value).
//!
//! **What is read.** `group = 1`, every dilation 1, `auto_pad` `NOTSET`
//! (or absent), `kernel_shape` absent or equal to the weight's spatial dims
//! (a MaxPool must give it), `strides` of 1 or more, and pads of 0 or
//! more. A MaxPool or an AveragePool also needs `ceil_mode = 0`, each pad
//! less than its kernel size (so no window lies wholly in the padding) and
//! a window of at most [`MAX_POOL_WINDOW`] inputs; a MaxPool
//! `storage_order = 0` and an output scale and zero point equal to its
//! input's; an AveragePool `count_include_pad` 0 or 1. Each stage holds at
//! most [`MAX_TAPS`] taps, and a MaxPool at most as many compares.
//! Anything else is refused by name.

use crate::ImportError;
use crate::emit::MAX_ROM_WORDS;
use crate::graph::{QLayer, QParams};
use crate::proto::Node;
use crate::qparams::{attr, label, refuse};
use crate::requant::QMIN;
use crate::tensor::{MAX_ELEMENTS, Tensor};
use crate::wellformed::Flow;

/// The most spatial dims a window reads: 2 (NCL and NCHW).
pub const MAX_SPATIAL: usize = 2;
/// The most taps of one convolution or MaxPool, and the most compares of
/// one MaxPool, as [`MAX_ROM_WORDS`] bounds a dense layer's weights. A
/// convolution's source holds one MAC statement per tap. A MaxPool output
/// of `m` inputs holds `m` selections of `m - 1` compares each, so its
/// stage's `sum m * (m - 1)` is held to this bound too.
pub const MAX_TAPS: usize = MAX_ROM_WORDS;
/// The most inputs of one MaxPool or AveragePool window (its
/// `kernel_shape` product): the selection of one MaxPool output emits
/// `m * (m - 1)` compares, and the importer checks every window sum of an
/// AveragePool (`crate::pool`), so a wide window is refused before any of
/// its work is counted.
pub const MAX_POOL_WINDOW: usize = 64;

/// A convolution's or a MaxPool's window over a `[c_in, input..]` value,
/// giving a `[c_out, output..]` value (both flattened channel-major, as
/// ONNX lays them out).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Window {
    /// The input channels.
    pub c_in: usize,
    /// The output channels (a MaxPool's equal its input's).
    pub c_out: usize,
    /// The input's spatial dims (1 or 2).
    pub input: Vec<usize>,
    /// The output's spatial dims.
    pub output: Vec<usize>,
    /// The kernel's spatial dims.
    pub kernel: Vec<usize>,
    /// The strides.
    pub strides: Vec<usize>,
    /// The begin pads (the end pads only set the output size).
    pub pads: Vec<usize>,
}

struct PixelBounds {
    r: usize,
    o: [usize; MAX_SPATIAL],
    spans: [(usize, usize); MAX_SPATIAL],
}

fn size(dims: &[usize]) -> usize {
    dims.iter().product()
}

impl Window {
    /// The input values per sample.
    pub fn inputs(&self) -> usize {
        self.c_in * size(&self.input)
    }

    /// The output values per sample.
    pub fn outputs(&self) -> usize {
        self.c_out * size(&self.output)
    }

    /// The kernel offsets `[a, b)` of output coordinate `o` in dim `d`
    /// that fall in the input: offset `t` reads padded coordinate
    /// `o * stride + t`, which is in the input when it lies in
    /// `[pad, pad + input)`.
    fn span(&self, d: usize, o: usize) -> (usize, usize) {
        let at = o * self.strides[d];
        let a = self.pads[d].saturating_sub(at).min(self.kernel[d]);
        let b = (self.pads[d] + self.input[d])
            .saturating_sub(at)
            .min(self.kernel[d]);
        (a, b.max(a))
    }

    fn pixel_bounds(&self, p: usize) -> Option<PixelBounds> {
        let r = self.input.len();
        assert!(r <= MAX_SPATIAL);
        let mut o = [0; MAX_SPATIAL];
        let mut flat = p;
        for (slot, &dim) in o[..r].iter_mut().zip(&self.output[..r]).rev() {
            *slot = flat % dim;
            flat /= dim;
        }
        let mut spans = [(0, 0); MAX_SPATIAL];
        for (d, (slot, &coord)) in spans[..r].iter_mut().zip(&o[..r]).enumerate() {
            let s = self.span(d, coord);
            if s.0 == s.1 {
                return None;
            }
            *slot = s;
        }
        Some(PixelBounds { r, o, spans })
    }

    fn visit_pixel(&self, b: &PixelBounds, mut f: impl FnMut(usize, usize)) {
        match b.r {
            0 => f(0, 0),
            1 => {
                let (s0, p0) = (b.o[0] * self.strides[0], self.pads[0]);
                for t0 in b.spans[0].0..b.spans[0].1 {
                    f(s0 + t0 - p0, t0);
                }
            }
            _ => {
                let (s0, p0) = (b.o[0] * self.strides[0], self.pads[0]);
                let (s1, p1) = (b.o[1] * self.strides[1], self.pads[1]);
                let (w_in, k1) = (self.input[1], self.kernel[1]);
                for t0 in b.spans[0].0..b.spans[0].1 {
                    let row = (s0 + t0 - p0) * w_in;
                    let krow = t0 * k1;
                    for t1 in b.spans[1].0..b.spans[1].1 {
                        f(row + (s1 + t1 - p1), krow + t1);
                    }
                }
            }
        }
    }

    pub(crate) fn for_each_conv_tap(&self, j: usize, mut f: impl FnMut(usize, usize)) {
        let (out, inp, ks) = (size(&self.output), size(&self.input), size(&self.kernel));
        let Some(bounds) = self.pixel_bounds(j % out) else {
            return;
        };
        let oc = j / out;
        for ic in 0..self.c_in {
            let ib = ic * inp;
            let wb = (oc * self.c_in + ic) * ks;
            self.visit_pixel(&bounds, |p, k| f(ib + p, wb + k));
        }
    }

    /// Output `j` of a convolution: each tap's input index and its index
    /// in the kernel `[c_out, c_in, kernel..]`.
    pub fn conv_taps(&self, j: usize) -> Vec<(usize, usize)> {
        let mut taps = Vec::with_capacity(self.c_in * size(&self.kernel));
        self.for_each_conv_tap(j, |i, t| taps.push((i, t)));
        taps
    }

    pub(crate) fn for_each_pool_tap(&self, j: usize, mut f: impl FnMut(usize)) {
        let (out, inp) = (size(&self.output), size(&self.input));
        let Some(bounds) = self.pixel_bounds(j % out) else {
            return;
        };
        let base = (j / out) * inp;
        self.visit_pixel(&bounds, |p, _| f(base + p));
    }

    /// Output `j` of a MaxPool: the input indices of its window.
    pub fn pool_taps(&self, j: usize) -> Vec<usize> {
        let mut taps = Vec::with_capacity(size(&self.kernel));
        self.for_each_pool_tap(j, |i| taps.push(i));
        taps
    }
}

impl QLayer {
    /// Output `j`'s taps: each one's input index and its index in
    /// [`QLayer::w`]. A dense layer reads every input; a convolution reads
    /// its window's in-input pixels (a padded tap adds 0, so it has none).
    pub fn taps(&self, j: usize) -> Vec<(usize, usize)> {
        match &self.conv {
            None => (0..self.k).map(|i| (i, j * self.k + i)).collect(),
            Some(w) => w.conv_taps(j),
        }
    }

    pub(crate) fn for_each_tap(&self, j: usize, mut f: impl FnMut(usize, usize)) {
        match &self.conv {
            None => {
                let base = j * self.k;
                for i in 0..self.k {
                    f(i, base + i);
                }
            }
            Some(w) => w.for_each_conv_tap(j, f),
        }
    }
}

/// The MaxPool golden: each output is the greatest input of its window.
/// (Every window holds an input: the matcher refuses a pad as large as its
/// kernel; an empty window would give [`QMIN`], the padding's value.)
pub fn max_pool(w: &Window, x: &[i32]) -> Vec<i32> {
    let mut out = Vec::with_capacity(w.outputs());
    for j in 0..w.outputs() {
        let mut best: Option<i32> = None;
        w.for_each_pool_tap(j, |i| {
            let v = x[i];
            best = Some(best.map_or(v, |m| m.max(v)));
        });
        out.push(best.unwrap_or(QMIN));
    }
    out
}

/// What reads the window: a convolution with its weight dims
/// `[c_out, c_in, kernel..]`, a MaxPool or an AveragePool.
pub(crate) enum Reader<'a> {
    /// A `Conv` or `QLinearConv`.
    Conv(&'a [i64]),
    /// A `MaxPool`.
    MaxPool,
    /// An `AveragePool`.
    AvgPool,
}

/// An `ints` attribute of `want` positive (or, for pads, non-negative)
/// values.
fn ints(n: &Node, name: &str, want: usize, least: i64) -> Result<Vec<usize>, ImportError> {
    let a = n.attrs.iter().find(|a| a.name == name);
    let Some(a) = a else {
        return Ok(Vec::new());
    };
    let ok = a.ints.len() == want && a.i.is_none() && a.ints.iter().all(|v| *v >= least);
    match ok {
        true => Ok(a.ints.iter().map(|v| *v as usize).collect()),
        false => Err(attr(n, name, "not one value per spatial dim in range")),
    }
}

/// The window of node `n` reading `r` over the flow's value, and the flow
/// after it.
pub(crate) fn window(n: &Node, r: Reader<'_>, flow: &mut Flow) -> Result<Window, ImportError> {
    let [c_in, input @ ..] = flow.dims.as_slice() else {
        return refuse(format!("{} reads a value of rank 1", label(n)));
    };
    let rank = input.len();
    if !(1..=MAX_SPATIAL).contains(&rank) {
        return refuse(format!(
            "{} reads a value of rank {}: [N, C, L] or [N, C, H, W] is read",
            label(n),
            rank + 2
        ));
    }
    let pool = !matches!(r, Reader::Conv(_));
    let max = matches!(r, Reader::MaxPool);
    for a in &n.attrs {
        let ok = match a.name.as_str() {
            "auto_pad" => a.s.as_deref() == Some("NOTSET"),
            "group" => !pool && a.i == Some(1),
            "ceil_mode" => pool && a.i == Some(0),
            "storage_order" => max && a.i == Some(0),
            "count_include_pad" => pool && !max && matches!(a.i, Some(0 | 1)),
            "dilations" => a.ints.iter().all(|d| *d == 1),
            "kernel_shape" | "pads" | "strides" => true,
            _ => false,
        };
        if !ok {
            return Err(attr(n, &a.name, why(&a.name)));
        }
    }
    ints(n, "dilations", rank, 1)?;
    let given = ints(n, "kernel_shape", rank, 1)?;
    let (c_out, kernel) = match r {
        Reader::Conv(dims) => {
            let ok =
                dims.len() == rank + 2 && dims[1] == *c_in as i64 && dims.iter().all(|d| *d > 0);
            if !ok {
                return refuse(format!(
                    "{}: weight dims {dims:?} do not read {c_in} channels of rank {rank}",
                    label(n)
                ));
            }
            let k: Vec<usize> = dims[2..].iter().map(|d| *d as usize).collect();
            if !given.is_empty() && given != k {
                return Err(attr(n, "kernel_shape", "not the weight's spatial dims"));
            }
            (dims[0] as usize, k)
        }
        _ if given.is_empty() => {
            return Err(attr(n, "kernel_shape", "a pooling node must give it"));
        }
        _ => {
            let m = given
                .iter()
                .try_fold(1usize, |m, k| m.checked_mul(*k))
                .filter(|m| *m <= MAX_POOL_WINDOW);
            if m.is_none() {
                return Err(attr(
                    n,
                    "kernel_shape",
                    "a pooling window of more than 64 inputs",
                ));
            }
            (*c_in, given)
        }
    };
    let strides = match ints(n, "strides", rank, 1)? {
        s if s.is_empty() => vec![1; rank],
        s => s,
    };
    let pads = match ints(n, "pads", 2 * rank, 0)? {
        p if p.is_empty() => vec![0; 2 * rank],
        p => p,
    };
    let mut output = Vec::with_capacity(rank);
    for d in 0..rank {
        let padded = input[d]
            .checked_add(pads[d])
            .and_then(|p| p.checked_add(pads[rank + d]))
            .filter(|p| *p <= MAX_ELEMENTS);
        let wholly_pad = pool && (pads[d] >= kernel[d] || pads[rank + d] >= kernel[d]);
        match padded {
            Some(p) if p >= kernel[d] && !wholly_pad => {
                output.push((p - kernel[d]) / strides[d] + 1)
            }
            _ => {
                return refuse(format!(
                    "{}: a window of {} passes the padded input of dim {d}",
                    label(n),
                    kernel[d]
                ));
            }
        }
    }
    let w = Window {
        c_in: *c_in,
        c_out,
        input: input.to_vec(),
        output,
        kernel,
        strides,
        pads: pads[..rank].to_vec(),
    };
    // per channel pair, sum m and sum m^2 over the output pixels, each
    // the product over dims of that dim's sums (a pixel's taps are the
    // product of its dims' in-input spans)
    let sums = |power: u32| {
        w.output.iter().zip(0..rank).try_fold(1usize, |n, (o, d)| {
            let sum = (0..*o).try_fold(0usize, |s, o| {
                let (a, b) = w.span(d, o);
                s.checked_add((b - a).checked_pow(power)?)
            })?;
            n.checked_mul(sum)
        })
    };
    let channels = if pool { w.c_out } else { w.c_out * w.c_in };
    let taps = sums(1).and_then(|t| t.checked_mul(channels));
    // a MaxPool's compares: sum m * (m - 1) = sum m^2 - sum m
    let compares = match max {
        true => sums(2)
            .zip(sums(1))
            .and_then(|(q, t)| q.checked_sub(t)?.checked_mul(channels)),
        false => Some(0),
    };
    let over = |v: Option<usize>| v.is_none_or(|v| v > MAX_TAPS);
    if w.outputs() > MAX_ELEMENTS || over(taps) || over(compares) {
        return refuse(format!(
            "{}: more than {MAX_ELEMENTS} outputs, or {MAX_TAPS} taps or compares",
            label(n)
        ));
    }
    flow.dims = std::iter::once(w.c_out).chain(w.output.clone()).collect();
    Ok(w)
}

/// Why attribute `name` is refused.
fn why(name: &str) -> &'static str {
    match name {
        "auto_pad" => "only NOTSET (explicit pads) is read",
        "group" => "only group 1 is read",
        "dilations" => "only dilation 1 is read",
        "ceil_mode" => "only ceil_mode 0 is read",
        "storage_order" => "only storage_order 0 is read",
        "count_include_pad" => "only count_include_pad 0 or 1 is read",
        _ => "not read for this op",
    }
}

/// A convolution's weights: the int8 kernel `[c_out, c_in, kernel..]` as
/// read, and its window over the flow (advanced past it).
pub(crate) fn kernel(
    n: &Node,
    t: &Tensor,
    flow: &mut Flow,
) -> Result<(Vec<i32>, Window), ImportError> {
    let w = window(n, Reader::Conv(&t.dims), flow)?;
    let v = t.ints()?.into_iter().map(|v| v as i32).collect();
    Ok((v, w))
}

/// A convolution's per-channel bias as one bias per output.
pub(crate) fn per_output(b: &[i32], w: &Window) -> Vec<i32> {
    let out = size(&w.output);
    (0..w.outputs()).map(|j| b[j / out]).collect()
}

/// A `MaxPool` after the value with params `a`, its output params `y`:
/// refused unless they are equal (a MaxPool does not requantize).
pub(crate) fn same_params(n: &Node, a: QParams, y: QParams) -> Result<(), ImportError> {
    match a == y {
        true => Ok(()),
        false => refuse(format!(
            "{}: a requantizing MaxPool ({a:?} to {y:?}) is refused",
            label(n)
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stack_window_taps_match_reference_1d_and_2d() {
        let w1 = Window {
            c_in: 2,
            c_out: 2,
            input: vec![4],
            output: vec![2],
            kernel: vec![3],
            strides: vec![2],
            pads: vec![1],
        };
        assert_eq!(w1.conv_taps(0), [(0, 1), (1, 2), (4, 4), (5, 5)]);
        assert_eq!(
            w1.conv_taps(3),
            [(1, 6), (2, 7), (3, 8), (5, 9), (6, 10), (7, 11)]
        );
        let mut got = Vec::new();
        w1.for_each_conv_tap(3, |i, t| got.push((i, t)));
        assert_eq!(got, w1.conv_taps(3));
        assert_eq!(w1.pool_taps(0), [0, 1]);
        assert_eq!(w1.pool_taps(3), [5, 6, 7]);
        let x1 = [1, 5, -2, 3, -4, 7, 2, 9];
        assert_eq!(max_pool(&w1, &x1), [5, 5, 7, 9]);

        let w2 = Window {
            c_in: 1,
            c_out: 1,
            input: vec![2, 3],
            output: vec![2, 2],
            kernel: vec![2, 2],
            strides: vec![1, 2],
            pads: vec![0, 1],
        };
        assert_eq!(w2.conv_taps(0), [(0, 1), (3, 3)]);
        assert_eq!(w2.conv_taps(1), [(1, 0), (2, 1), (4, 2), (5, 3)]);
        assert_eq!(w2.conv_taps(2), [(3, 1)]);
        assert_eq!(w2.pool_taps(1), [1, 2, 4, 5]);
        let x2 = [1, -3, 8, 4, 2, 6];
        assert_eq!(max_pool(&w2, &x2), [4, 8, 4, 6]);
    }
}
