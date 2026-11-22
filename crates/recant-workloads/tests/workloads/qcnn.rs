//! The fixed INT8 CNN: the direct-convolution and im2col forward passes
//! agree bit for bit at every layer; both equal an `i128` forward pass
//! written here from the module-doc network table (explicitly padded
//! convolutions, exact accumulators, the `quant_ref` requantization
//! reference, its own pooling and fully connected loops), with the
//! parameters rebuilt from the documented rules; every layer is
//! non-degenerate (many distinct values, few saturated); and the logits
//! and the pooled features are pinned, as are the 13 requantization
//! multipliers.

use crate::quant_ref;

use quant_ref::{Lcg, requant_reference};
use recant_workloads::qcnn::{CONV1_PARAMS, CONV2_PARAMS, Cnn, ConvPath, input};
use recant_workloads::quant::{Requant, quantize_multiplier};

/// The pinned outputs of [`Cnn::forward`] on [`input`]: produced by this
/// crate and confirmed equal to the `i128` reference below. Rounding the
/// scales through f32 (which moved the multipliers in their low bits)
/// did not change them.
const LOGITS: [i8; 4] = [-65, 54, 23, 16];
const POOL2: [i8; 32] = [
    -4, 7, 19, -15, 5, -15, 35, 31, 17, 26, 67, 17, 10, 54, 78, 46, -10, -3, 70, 3, -11, 38, 15,
    -8, 21, 17, 20, 39, 68, 19, 42, 4,
];

/// The 13 pinned (m, shift) pairs of the fixed network (module docs).
/// They are TFLite's `QuantizeMultiplier` of f64(S_in)·f64(S_w)/f64(S_out)
/// on the float32 scales; `multipliers_are_pinned` recomputes them here.
/// The independent TFLite-model review of #84 measured the same conv1
/// channel-0 value, (1374389504, −8).
const RQ1: [(i32, i32); 4] = [
    (1374389504, -8),
    (1717986944, -8),
    (2061584256, -8),
    (1202590848, -7),
];
const RQ2: [(i32, i32); 8] = [
    (1099511680, -8),
    (1236950528, -8),
    (1374389504, -8),
    (1511828480, -8),
    (1649267456, -8),
    (1786706432, -8),
    (1924145408, -8),
    (2061584256, -8),
];
const RQ3: [(i32, i32); 1] = [(1649267456, -8)];

fn requants(pairs: &[(i32, i32)]) -> Vec<Requant> {
    pairs
        .iter()
        .map(|&(multiplier, shift)| Requant { multiplier, shift })
        .collect()
}

/// The pins match the network, and the documented rule: each scale is the
/// decimal value rounded to the nearest f32, widened back to f64, and
/// combined as (S_in·S_w)/S_out before `quantize_multiplier`.
#[test]
fn multipliers_are_pinned() {
    let cnn = Cnn::fixed();
    assert_eq!(cnn.conv1.requant, requants(&RQ1));
    assert_eq!(cnn.conv2.requant, requants(&RQ2));
    assert_eq!(cnn.fc.requant, requants(&RQ3));
    let f = |v: f64| f64::from(v as f32);
    let rule = |si: f64, sw: f64, so: f64| quantize_multiplier(f(si) * f(sw) / f(so));
    for (o, &pin) in RQ1.iter().enumerate() {
        assert_eq!(
            rule(0.05, 0.005 * (1.0 + o as f64 / 4.0), 0.1),
            pin,
            "conv1 {o}"
        );
    }
    for (o, &pin) in RQ2.iter().enumerate() {
        assert_eq!(
            rule(0.1, 0.004 * (1.0 + o as f64 / 8.0), 0.2),
            pin,
            "conv2 {o}"
        );
    }
    assert_eq!(rule(0.2, 0.003, 0.2), RQ3[0]);
    // The f32 rounding matters: the decimal scales in f64 give another m.
    assert_eq!(quantize_multiplier(0.05 * 0.005 / 0.1), (1374389535, -8));
}

/// An NHWC activation in the reference: shape, data, zero point.
struct Act {
    h: usize,
    w: usize,
    c: usize,
    data: Vec<i8>,
    zp: i8,
}

/// The reference convolution layer, from the formula: explicit Z_in
/// padding, `i128` accumulation, requantization reference, ReLU clamp.
#[allow(clippy::too_many_arguments)]
fn conv_ref(
    x: &Act,
    w: &[i8],
    [co, kh, kw]: [usize; 3],
    bias: &[i32],
    rq: &[Requant],
    stride: usize,
    [top, bottom, left, right]: [usize; 4],
    out_zp: i8,
) -> Act {
    let (ph, pw) = (x.h + top + bottom, x.w + left + right);
    let mut pad = vec![x.zp; ph * pw * x.c];
    for y in 0..x.h {
        for xx in 0..x.w {
            for c in 0..x.c {
                pad[((y + top) * pw + xx + left) * x.c + c] = x.data[(y * x.w + xx) * x.c + c];
            }
        }
    }
    let (ho, wo) = ((ph - kh) / stride + 1, (pw - kw) / stride + 1);
    let mut data = Vec::new();
    for y in 0..ho {
        for xx in 0..wo {
            for o in 0..co {
                let mut acc = i128::from(bias[o]);
                for i in 0..kh {
                    for j in 0..kw {
                        for c in 0..x.c {
                            let v = pad[((y * stride + i) * pw + xx * stride + j) * x.c + c];
                            let wv = w[((o * kh + i) * kw + j) * x.c + c];
                            acc += (i128::from(v) - i128::from(x.zp)) * i128::from(wv);
                        }
                    }
                }
                let q = rq[o];
                data.push(requant_reference(
                    acc,
                    q.multiplier,
                    q.shift,
                    out_zp,
                    out_zp,
                    127,
                ));
            }
        }
    }
    Act {
        h: ho,
        w: wo,
        c: co,
        data,
        zp: out_zp,
    }
}

fn pool_ref(x: &Act) -> Act {
    let mut data = Vec::new();
    for y in 0..x.h / 2 {
        for xx in 0..x.w / 2 {
            for c in 0..x.c {
                let at =
                    |dy: usize, dx: usize| x.data[((2 * y + dy) * x.w + 2 * xx + dx) * x.c + c];
                data.push(at(0, 0).max(at(0, 1)).max(at(1, 0)).max(at(1, 1)));
            }
        }
    }
    Act {
        h: x.h / 2,
        w: x.w / 2,
        c: x.c,
        data,
        zp: x.zp,
    }
}

/// The documented parameters, rebuilt from the module-doc rules.
fn weights(layer: usize, n: usize) -> Vec<i8> {
    (0..n)
        .map(|i| (((37 * i + 11 * layer) % 251) as i32 - 125) as i8)
        .collect()
}

fn biases(layer: usize, n: usize) -> Vec<i32> {
    (0..n)
        .map(|o| (((97 * o + 13 * layer) % 201) as i32 - 100) * 20)
        .collect()
}

/// The whole network in the reference: (pool2 features, logits).
fn forward_ref() -> (Vec<i8>, Vec<i8>) {
    let px: Vec<i8> = (0..256usize)
        .map(|k| (((k / 16).pow(2) + 3 * (k % 16) * (k / 16) + 7 * (k % 16)) % 256) as i32 - 128)
        .map(|v| v as i8)
        .collect();
    let x = Act {
        h: 16,
        w: 16,
        c: 1,
        data: px,
        zp: -10,
    };
    let rq1 = requants(&RQ1);
    let c1 = conv_ref(
        &x,
        &weights(1, 36),
        [4, 3, 3],
        &biases(1, 4),
        &rq1,
        1,
        [1, 1, 1, 1],
        -20,
    );
    let p1 = pool_ref(&c1);
    let rq2 = requants(&RQ2);
    let c2 = conv_ref(
        &p1,
        &weights(2, 288),
        [8, 3, 3],
        &biases(2, 8),
        &rq2,
        2,
        [0, 1, 0, 1],
        -15,
    );
    let p2 = pool_ref(&c2);
    assert_eq!((p2.h, p2.w, p2.c), (2, 2, 8));
    let (w3, b3, rq3) = (weights(3, 128), biases(3, 4), requants(&RQ3)[0]);
    let logits = (0..4)
        .map(|o| {
            let mut acc = i128::from(b3[o]);
            for (k, &v) in p2.data.iter().enumerate() {
                acc += (i128::from(v) - i128::from(p2.zp)) * i128::from(w3[o * 32 + k]);
            }
            requant_reference(acc, rq3.multiplier, rq3.shift, 3, -128, 127)
        })
        .collect();
    (p2.data, logits)
}

#[test]
fn direct_and_im2col_paths_agree_at_every_layer() {
    let cnn = Cnn::fixed();
    assert_eq!(
        cnn.trace(&input(), ConvPath::Direct),
        cnn.trace(&input(), ConvPath::Im2col)
    );
    let mut g = Lcg(84);
    for _ in 0..20 {
        let mut x = input();
        x.data.iter_mut().for_each(|v| *v = g.next_i8());
        x.zero_point = (g.below(256) as i32 - 128) as i8;
        assert_eq!(
            cnn.trace(&x, ConvPath::Direct),
            cnn.trace(&x, ConvPath::Im2col)
        );
    }
}

#[test]
fn forward_matches_i128_reference_and_pins() {
    let cnn = Cnn::fixed();
    let t = cnn.trace(&input(), ConvPath::Direct);
    let (pool2, logits) = forward_ref();
    assert_eq!(t.pool2.data, pool2);
    assert_eq!(t.logits, logits);
    assert_eq!(t.pool2.data, POOL2);
    assert_eq!(cnn.forward(&input(), ConvPath::Im2col), LOGITS);
    assert_eq!(t.conv2.shape, [1, 4, 4, 8]);
    assert_eq!(t.pool1.shape, [1, 8, 8, 4]);
    assert_eq!(CONV1_PARAMS.pad, [1, 1, 1, 1]);
    assert_eq!(CONV2_PARAMS.stride, [2, 2]);
}

/// Each layer uses a good part of its range: the workload exercises the
/// arithmetic rather than clamping everything.
#[test]
fn layers_are_not_degenerate() {
    let t = Cnn::fixed().trace(&input(), ConvPath::Direct);
    for (name, d, min_distinct) in [
        ("conv1", &t.conv1.data, 64),
        ("conv2", &t.conv2.data, 32),
        ("logits", &t.logits, 4),
    ] {
        let mut s = d.clone();
        s.sort_unstable();
        s.dedup();
        assert!(s.len() >= min_distinct, "{name}: {} distinct", s.len());
        let sat = d.iter().filter(|&&v| v == 127 || v == -128).count();
        assert!(sat * 50 <= d.len(), "{name}: {sat} saturated");
    }
}
