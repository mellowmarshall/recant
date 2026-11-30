//! Quantized INT8 2-D convolution (NHWC, per-channel weights, stride,
//! explicit zero padding) and 2 × 2 max pooling, in the TFLite affine
//! scheme of [`quant`](crate::quant). The convolution is given twice: a
//! direct loop nest ([`conv2d`]) and im2col followed by [`qgemm`]
//! ([`conv2d_im2col`]); the two are bit-identical by construction of the
//! same exact accumulator.
//!
//! # Layouts
//!
//! Activations are NHWC (`[batch][row][col][channel]`, row-major). Filters
//! are OHWI (`[out_ch][k_row][k_col][in_ch]`), TFLite's conv filter
//! layout, symmetric (zero point 0, per the TFLite spec for per-channel
//! weights) with one requantization multiplier per output channel (or one
//! for all). Bias is int32, one per output channel.
//!
//! # Convolution
//!
//! With strides (s_h, s_w) and padding (top, bottom, left, right), the
//! output is H_out = ⌊(H + top + bottom − K_h) / s_h⌋ + 1 (likewise W_out),
//! and
//!
//! ```text
//! acc[b][y][x][o] = bias[o] + Σ_{i,j,c} (X̃[b][y·s_h + i − top][x·s_w + j − left][c] − Z_in)·W[o][i][j][c]
//! out[b][y][x][o] = clamp( MBQM(acc, m_o, shift_o) + Z_out, act_min, act_max )
//! ```
//!
//! where X̃ is the input extended by the pad value **Z_in** (the input zero
//! point, real value 0) outside its bounds, so padded taps contribute
//! exactly 0. Requantization is [`requantize`] with channel o's multiplier.
//!
//! # im2col
//!
//! [`im2col`] builds the padded input X̃ explicitly ((H + top + bottom) ×
//! (W + left + right), filled with Z_in, the image copied in at (top,
//! left)), then lays out, for each output position (b, y, x) in NHWC order,
//! one row of K_h·K_w·C_in values X̃[…] in (i, j, c) order, each kernel row
//! i being one contiguous K_w·C_in slice of X̃. That row times the
//! flattened OHWI filter row of channel o is the sum above, so
//! [`conv2d_im2col`] is `qgemm(im2col(X), W)`. The two paths share only the
//! output-size rule and [`requantize`]: the direct path indexes the
//! unpadded input with bounds checks and requantizes itself, the im2col
//! path indexes the padded copy and requantizes through [`qgemm`].
//!
//! # Max pooling
//!
//! [`max_pool_2x2`] takes the int8 maximum over each 2 × 2 window with
//! stride 2 and no padding (H_out = ⌊H/2⌋, W_out = ⌊W/2⌋; an odd last
//! row or column is dropped). The maximum commutes with the monotone
//! affine map, so the output keeps the input scale and zero point, as
//! TFLite requires for int8 max pooling.

use alloc::vec;
use alloc::vec::Vec;

use crate::qgemm::{OutputQuant, QMatrix, qgemm};
use crate::quant::requantize;

/// An NHWC int8 tensor with a per-tensor zero point.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QTensor {
    /// [batch, height, width, channels].
    pub shape: [usize; 4],
    /// The elements in NHWC order.
    pub data: Vec<i8>,
    /// The zero point Z.
    pub zero_point: i8,
}

impl QTensor {
    /// A tensor of the given shape and data (length checked).
    pub fn new(shape: [usize; 4], data: Vec<i8>, zero_point: i8) -> Self {
        assert_eq!(data.len(), shape.iter().product::<usize>(), "tensor size");
        Self {
            shape,
            data,
            zero_point,
        }
    }

    /// The element at (b, y, x, c).
    pub fn at(&self, b: usize, y: usize, x: usize, c: usize) -> i8 {
        let [_, h, w, ch] = self.shape;
        self.data[((b * h + y) * w + x) * ch + c]
    }

    /// X̃: the element at signed (y, x), or Z when outside the image.
    fn padded(&self, b: usize, y: isize, x: isize, c: usize) -> i8 {
        let [_, h, w, _] = self.shape;
        if y < 0 || x < 0 || y as usize >= h || x as usize >= w {
            self.zero_point
        } else {
            self.at(b, y as usize, x as usize, c)
        }
    }
}

/// An OHWI int8 filter, symmetric (zero point 0).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Filter {
    /// [out_channels, kernel_rows, kernel_cols, in_channels].
    pub shape: [usize; 4],
    /// The weights in OHWI order.
    pub data: Vec<i8>,
}

impl Filter {
    /// The weight at (o, i, j, c).
    pub fn at(&self, o: usize, i: usize, j: usize, c: usize) -> i8 {
        let [_, kh, kw, ci] = self.shape;
        self.data[((o * kh + i) * kw + j) * ci + c]
    }
}

/// Strides and explicit padding.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Conv2dParams {
    /// [s_h, s_w].
    pub stride: [usize; 2],
    /// [top, bottom, left, right].
    pub pad: [usize; 4],
}

impl Conv2dParams {
    /// The output [H_out, W_out] for an H × W input and K_h × K_w kernel.
    pub fn output_size(&self, h: usize, w: usize, kh: usize, kw: usize) -> [usize; 2] {
        let [top, bottom, left, right] = self.pad;
        let (ph, pw) = (h + top + bottom, w + left + right);
        assert!(ph >= kh && pw >= kw, "kernel larger than padded input");
        assert!(self.stride[0] > 0 && self.stride[1] > 0, "zero stride");
        [
            (ph - kh) / self.stride[0] + 1,
            (pw - kw) / self.stride[1] + 1,
        ]
    }

    /// The signed input coordinates of tap (i, j) for output (y, x).
    fn tap(&self, y: usize, x: usize, i: usize, j: usize) -> (isize, isize) {
        let iy = (y * self.stride[0] + i) as isize - self.pad[0] as isize;
        let ix = (x * self.stride[1] + j) as isize - self.pad[2] as isize;
        (iy, ix)
    }
}

fn check_shapes(input: &QTensor, filter: &Filter, bias: &[i32], out: &OutputQuant) {
    assert_eq!(input.shape[3], filter.shape[3], "input channels differ");
    assert_eq!(
        filter.data.len(),
        filter.shape.iter().product::<usize>(),
        "filter size"
    );
    assert_eq!(bias.len(), filter.shape[0], "one bias per output channel");
    out.check(filter.shape[0]);
}

/// The direct convolution: a 7-deep loop nest over (b, y, x, o, i, j, c)
/// for the accumulators, then the requantization (module docs).
pub fn conv2d(
    input: &QTensor,
    filter: &Filter,
    bias: &[i32],
    p: &Conv2dParams,
    out: &OutputQuant,
) -> QTensor {
    check_shapes(input, filter, bias, out);
    let [batch, h, w, _] = input.shape;
    let [cout, kh, kw, _] = filter.shape;
    let [ho, wo] = p.output_size(h, w, kh, kw);
    let data = direct_acc(input, filter, bias, p)
        .iter()
        .enumerate()
        .map(|(idx, &acc)| {
            let rq = match out.requant {
                [one] => *one,
                many => many[idx % cout],
            };
            requantize(acc, rq, out.zero_point, out.act)
        })
        .collect();
    QTensor::new([batch, ho, wo, cout], data, out.zero_point)
}

/// The direct convolution's exact int32 accumulators, in output (NHWC)
/// order.
fn direct_acc(input: &QTensor, filter: &Filter, bias: &[i32], p: &Conv2dParams) -> Vec<i32> {
    #[cfg(all(feature = "xcv", target_arch = "riscv32"))]
    if let Some(acc) = crate::xcv::conv2d_acc(input, filter, bias, p) {
        return acc;
    }
    let [batch, h, w, cin] = input.shape;
    let [_, kh, kw, _] = filter.shape;
    let [ho, wo] = p.output_size(h, w, kh, kw);
    let zp = i64::from(input.zero_point);
    let mut data = Vec::with_capacity(batch * ho * wo * bias.len());
    for b in 0..batch {
        for y in 0..ho {
            for x in 0..wo {
                for (o, &bias_o) in bias.iter().enumerate() {
                    let mut acc = i64::from(bias_o);
                    for i in 0..kh {
                        for j in 0..kw {
                            let (iy, ix) = p.tap(y, x, i, j);
                            for c in 0..cin {
                                let v = i64::from(input.padded(b, iy, ix, c));
                                acc += (v - zp) * i64::from(filter.at(o, i, j, c));
                            }
                        }
                    }
                    data.push(i32::try_from(acc).expect("accumulator overflows int32"));
                }
            }
        }
    }
    data
}

/// The im2col matrix of `input` for a K_h × K_w kernel: one row per output
/// position (NHWC order) of K_h·K_w·C_in values in (i, j, c) order, Z_in at
/// padded taps (module docs). It first builds the padded input explicitly,
/// then copies each window. Returns the data and its row count.
pub fn im2col(input: &QTensor, kh: usize, kw: usize, p: &Conv2dParams) -> (Vec<i8>, usize) {
    let [batch, h, w, cin] = input.shape;
    let [ho, wo] = p.output_size(h, w, kh, kw);
    let [top, bottom, left, right] = p.pad;
    let (ph, pw) = (h + top + bottom, w + left + right);
    let mut padded = vec![input.zero_point; batch * ph * pw * cin];
    for b in 0..batch {
        for y in 0..h {
            let src = (b * h + y) * w * cin;
            let dst = ((b * ph + y + top) * pw + left) * cin;
            padded[dst..dst + w * cin].copy_from_slice(&input.data[src..src + w * cin]);
        }
    }
    let mut data = Vec::with_capacity(batch * ho * wo * kh * kw * cin);
    for b in 0..batch {
        for y in 0..ho {
            for x in 0..wo {
                for i in 0..kh {
                    let row = (b * ph + y * p.stride[0] + i) * pw + x * p.stride[1];
                    data.extend_from_slice(&padded[row * cin..(row + kw) * cin]);
                }
            }
        }
    }
    (data, batch * ho * wo)
}

/// The convolution as `qgemm(im2col(input), filter)` (module docs).
pub fn conv2d_im2col(
    input: &QTensor,
    filter: &Filter,
    bias: &[i32],
    p: &Conv2dParams,
    out: &OutputQuant,
) -> QTensor {
    check_shapes(input, filter, bias, out);
    let [batch, h, w, cin] = input.shape;
    let [cout, kh, kw, _] = filter.shape;
    let [ho, wo] = p.output_size(h, w, kh, kw);
    let (cols, rows) = im2col(input, kh, kw, p);
    let a = QMatrix {
        data: &cols,
        rows,
        cols: kh * kw * cin,
        zero_point: input.zero_point,
    };
    let wm = QMatrix {
        data: &filter.data,
        rows: cout,
        cols: kh * kw * cin,
        zero_point: 0,
    };
    let data = qgemm(&a, &wm, bias, out);
    QTensor::new([batch, ho, wo, cout], data, out.zero_point)
}

/// 2 × 2 max pooling with stride 2, no padding (module docs).
pub fn max_pool_2x2(input: &QTensor) -> QTensor {
    let [batch, h, w, c] = input.shape;
    let (ho, wo) = (h / 2, w / 2);
    let mut data = Vec::with_capacity(batch * ho * wo * c);
    for b in 0..batch {
        for y in 0..ho {
            for x in 0..wo {
                for ch in 0..c {
                    let m = [(0, 0), (0, 1), (1, 0), (1, 1)]
                        .iter()
                        .map(|&(dy, dx)| input.at(b, 2 * y + dy, 2 * x + dx, ch))
                        .max()
                        .expect("four taps");
                    data.push(m);
                }
            }
        }
    }
    QTensor::new([batch, ho, wo, c], data, input.zero_point)
}
