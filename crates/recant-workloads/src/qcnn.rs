//! A small fixed INT8 CNN workload (the anomaly classifier of the bridge
//! and pipeline monitors), built from [`qconv`](crate::qconv) and
//! [`qgemm`](crate::qgemm) with deterministic weights, and its full
//! forward pass.
//!
//! # Network
//!
//! ```text
//! input  1×16×16×1   S0 = 0.05, Z0 = −10
//! conv1  4 × 3×3×1, stride 1, pad 1 on every side, ReLU  → 1×16×16×4   S1 = 0.1, Z1 = −20
//! pool1  2×2 max                                         → 1×8×8×4
//! conv2  8 × 3×3×4, stride 2, pad (top 0, bottom 1, left 0, right 1), ReLU
//!                                                        → 1×4×4×8     S2 = 0.2, Z2 = −15
//! pool2  2×2 max                                         → 1×2×2×8
//! flatten (NHWC order)                                   → 1×32
//! fc     4 × 32, no activation                           → 1×4 logits  S3 = 0.2, Z3 = 3
//! ```
//!
//! Weight scales are per output channel o for the convolutions,
//! S_w1[o] = 0.005·(1 + o/4) and S_w2[o] = 0.004·(1 + o/8), and per tensor
//! for the fully connected layer, S_w3 = 0.003. Every scale is stored as
//! float32, as in a `.tflite` file: the decimal value (S_w computed in f64)
//! rounded to the nearest f32. The requantization multipliers are
//! [`Requant::per_channel`]`(S_in, S_w, S_out)`, which widens the f32
//! scales to f64 as TFLite does. They are (m, shift):
//!
//! ```text
//! conv1  o = 0..3: (1374389504, −8) (1717986944, −8) (2061584256, −8) (1202590848, −7)
//! conv2  o = 0..7: (1099511680, −8) (1236950528, −8) (1374389504, −8) (1511828480, −8)
//!                  (1649267456, −8) (1786706432, −8) (1924145408, −8) (2061584256, −8)
//! fc     all:      (1649267456, −8)
//! ```
//!
//! # Deterministic parameters
//!
//! For layer L = 1, 2, 3, the weight at flat index i of its OHWI (conv) or
//! `[out][in]` (fc) array, and the bias of output channel o, are
//!
//! ```text
//! w_L[i] = ((37·i + 11·L) mod 251) − 125              (in [−125, 125])
//! b_L[o] = (((97·o + 13·L) mod 201) − 100) · 20       (int32, scale S_in·S_w[o])
//! ```
//!
//! and the input pixel at (y, x) is `((y² + 3·x·y + 7·x) mod 256) − 128`.
//!
//! # Forward pass
//!
//! [`Cnn::forward`] runs the layers in order with either convolution path
//! ([`ConvPath`]); both give the same bits (see [`qconv`](crate::qconv)).

use alloc::vec::Vec;

use crate::qconv::{Conv2dParams, Filter, QTensor, conv2d, conv2d_im2col, max_pool_2x2};
use crate::qgemm::{OutputQuant, QMatrix, qgemm};
use crate::quant::{Activation, Requant};

/// Input scale S0 and zero point Z0.
pub const INPUT_QUANT: (f32, i8) = (0.05, -10);
/// conv1 output scale S1 and zero point Z1.
pub const CONV1_QUANT: (f32, i8) = (0.1, -20);
/// conv2 output scale S2 and zero point Z2.
pub const CONV2_QUANT: (f32, i8) = (0.2, -15);
/// Logit scale S3 and zero point Z3.
pub const LOGIT_QUANT: (f32, i8) = (0.2, 3);

/// conv1 parameters: stride 1, pad 1 on every side.
pub const CONV1_PARAMS: Conv2dParams = Conv2dParams {
    stride: [1, 1],
    pad: [1, 1, 1, 1],
};
/// conv2 parameters: stride 2, pad bottom and right by 1.
pub const CONV2_PARAMS: Conv2dParams = Conv2dParams {
    stride: [2, 2],
    pad: [0, 1, 0, 1],
};

/// w_L[i] (module docs).
pub fn weight(layer: usize, i: usize) -> i8 {
    (((37 * i + 11 * layer) % 251) as i32 - 125) as i8
}

/// b_L[o] (module docs).
pub fn bias(layer: usize, o: usize) -> i32 {
    (((97 * o + 13 * layer) % 201) as i32 - 100) * 20
}

/// The documented 1×16×16×1 input.
pub fn input() -> QTensor {
    let data = (0..256usize)
        .map(|k| {
            let (y, x) = (k / 16, k % 16);
            ((y * y + 3 * x * y + 7 * x) % 256) as i32 - 128
        })
        .map(|v| v as i8)
        .collect();
    QTensor::new([1, 16, 16, 1], data, INPUT_QUANT.1)
}

/// Which convolution implementation the forward pass uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConvPath {
    /// [`conv2d`]: the direct loop nest.
    Direct,
    /// [`conv2d_im2col`]: im2col then qgemm.
    Im2col,
}

/// One quantized layer's weights, biases and multipliers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Layer {
    /// OHWI weights (`[out, 1, 1, in]` for the fully connected layer).
    pub filter: Filter,
    /// One int32 bias per output channel.
    pub bias: Vec<i32>,
    /// One multiplier per output channel, or one for all.
    pub requant: Vec<Requant>,
}

impl Layer {
    fn build(
        layer: usize,
        shape: [usize; 4],
        weight_scales: &[f32],
        s_in: f32,
        s_out: f32,
    ) -> Self {
        let n: usize = shape.iter().product();
        Self {
            filter: Filter {
                shape,
                data: (0..n).map(|i| weight(layer, i)).collect(),
            },
            bias: (0..shape[0]).map(|o| bias(layer, o)).collect(),
            requant: Requant::per_channel(s_in, weight_scales, s_out),
        }
    }
}

/// Every intermediate tensor of a forward pass.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Trace {
    /// conv1 + ReLU output.
    pub conv1: QTensor,
    /// pool1 output.
    pub pool1: QTensor,
    /// conv2 + ReLU output.
    pub conv2: QTensor,
    /// pool2 output.
    pub pool2: QTensor,
    /// The int8 logits.
    pub logits: Vec<i8>,
}

/// The fixed network (module docs).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cnn {
    /// conv1.
    pub conv1: Layer,
    /// conv2.
    pub conv2: Layer,
    /// The fully connected layer.
    pub fc: Layer,
}

impl Cnn {
    /// The network with its documented parameters.
    pub fn fixed() -> Self {
        let w1: Vec<f32> = (0..4)
            .map(|o| (0.005 * (1.0 + o as f64 / 4.0)) as f32)
            .collect();
        let w2: Vec<f32> = (0..8)
            .map(|o| (0.004 * (1.0 + o as f64 / 8.0)) as f32)
            .collect();
        Self {
            conv1: Layer::build(1, [4, 3, 3, 1], &w1, INPUT_QUANT.0, CONV1_QUANT.0),
            conv2: Layer::build(2, [8, 3, 3, 4], &w2, CONV1_QUANT.0, CONV2_QUANT.0),
            fc: Layer::build(3, [4, 1, 1, 32], &[0.003], CONV2_QUANT.0, LOGIT_QUANT.0),
        }
    }

    /// The forward pass with every intermediate (module docs).
    pub fn trace(&self, x: &QTensor, path: ConvPath) -> Trace {
        assert_eq!(x.shape, [1, 16, 16, 1], "input shape");
        let conv = |x: &QTensor, l: &Layer, p: &Conv2dParams, zp: i8| {
            let out = OutputQuant {
                requant: &l.requant,
                zero_point: zp,
                act: Activation::relu(zp),
            };
            match path {
                ConvPath::Direct => conv2d(x, &l.filter, &l.bias, p, &out),
                ConvPath::Im2col => conv2d_im2col(x, &l.filter, &l.bias, p, &out),
            }
        };
        let conv1 = conv(x, &self.conv1, &CONV1_PARAMS, CONV1_QUANT.1);
        let pool1 = max_pool_2x2(&conv1);
        let conv2 = conv(&pool1, &self.conv2, &CONV2_PARAMS, CONV2_QUANT.1);
        let pool2 = max_pool_2x2(&conv2);
        let flat = QMatrix {
            data: &pool2.data,
            rows: 1,
            cols: pool2.data.len(),
            zero_point: pool2.zero_point,
        };
        let w = QMatrix {
            data: &self.fc.filter.data,
            rows: self.fc.filter.shape[0],
            cols: self.fc.filter.shape[3],
            zero_point: 0,
        };
        let out = OutputQuant {
            requant: &self.fc.requant,
            zero_point: LOGIT_QUANT.1,
            act: Activation::NONE,
        };
        let logits = qgemm(&flat, &w, &self.fc.bias, &out);
        Trace {
            conv1,
            pool1,
            conv2,
            pool2,
            logits,
        }
    }

    /// The int8 logits of input `x`.
    pub fn forward(&self, x: &QTensor, path: ConvPath) -> Vec<i8> {
        self.trace(x, path).logits
    }
}
