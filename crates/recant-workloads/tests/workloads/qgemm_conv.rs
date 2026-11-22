//! INT8 GEMM, conv2d and max-pool checks against independent paths:
//!
//! - qgemm bit-exact against an `i128` evaluation of the affine formula
//!   (exact accumulator, then the `quant_ref` requantization reference);
//! - qgemm within ±1 LSB of f64 dequantize → matmul → quantize. Reason: the
//!   real result is r = acc·M with M = S_a·S_w/S_out. The f64 path rounds r
//!   once (error ≤ ½). The integer path uses m·2^(shift−31) = M·(1 + δ),
//!   |δ| ≤ 2^−31, and rounds twice (≤ ½ to an integer in units of 2^−r,
//!   then ≤ ½ at the shift), so it is within ½ + 2^−(r+1) + |acc·M|·2^−31
//!   of r. Both are integers less than 1 + 2^−(r+1) + |acc·M|·2^−31 < 2
//!   apart here, so they differ by at most 1;
//! - conv2d direct (7-loop) against im2col + qgemm, and both against an
//!   `i128` reference that first materializes the zero-point-padded input;
//! - padding by the input zero point: a constant input equal to Z_in gives
//!   requant(bias) everywhere, borders included, and padded convolution
//!   equals unpadded convolution of the explicitly padded input;
//! - max pooling against a reference with odd sizes.
//!
//! Pseudo-random data comes from the LCG in `quant_ref`.

use crate::quant_ref;

use quant_ref::{Lcg, mbqm_reference, requant_reference};
use recant_workloads::qconv::{
    Conv2dParams, Filter, QTensor, conv2d, conv2d_im2col, im2col, max_pool_2x2,
};
use recant_workloads::qgemm::{OutputQuant, QMatrix, accumulate, qgemm};
use recant_workloads::quant::{Activation, Requant};

fn bytes(g: &mut Lcg, n: usize) -> Vec<i8> {
    (0..n).map(|_| g.next_i8()).collect()
}

/// A random multiplier in roughly [2^−14, 2^−4], as for a real layer.
fn multiplier(g: &mut Lcg) -> Requant {
    let real = (1.0 + g.below(1000) as f64 / 1000.0) * 2f64.powi(-(4 + g.below(10) as i32));
    Requant::from_real(real)
}

/// The qgemm result from its definition in `i128`.
fn qgemm_reference(a: &QMatrix, w: &QMatrix, bias: &[i32], out: &OutputQuant) -> Vec<i8> {
    let mut c = Vec::new();
    for i in 0..a.rows {
        for (j, &b) in bias.iter().enumerate() {
            let mut acc = i128::from(b);
            for k in 0..a.cols {
                let av = i128::from(a.data[i * a.cols + k]) - i128::from(a.zero_point);
                let wv = i128::from(w.data[j * w.cols + k]) - i128::from(w.zero_point);
                acc += av * wv;
            }
            let rq = out.channel(j);
            c.push(requant_reference(
                acc,
                rq.multiplier,
                rq.shift,
                out.zero_point,
                out.act.min,
                out.act.max,
            ));
        }
    }
    c
}

#[test]
fn qgemm_matches_i128_reference() {
    let mut g = Lcg(84);
    for case in 0..300 {
        let (m, k, n) = (1 + g.below(6), 1 + g.below(40), 1 + g.below(7));
        let (ad, wd) = (bytes(&mut g, m * k), bytes(&mut g, n * k));
        let a = QMatrix {
            data: &ad,
            rows: m,
            cols: k,
            zero_point: g.next_i8(),
        };
        let wz = if case % 2 == 0 { 0 } else { g.next_i8() };
        let w = QMatrix {
            data: &wd,
            rows: n,
            cols: k,
            zero_point: wz,
        };
        let bias: Vec<i32> = (0..n).map(|_| g.next_i32() >> 14).collect();
        let rq: Vec<Requant> = (0..if case % 3 == 0 { 1 } else { n })
            .map(|_| multiplier(&mut g))
            .collect();
        let zp = g.next_i8();
        let act = if case % 4 == 0 {
            Activation::relu(zp)
        } else {
            Activation::NONE
        };
        let out = OutputQuant {
            requant: &rq,
            zero_point: zp,
            act,
        };
        assert_eq!(
            qgemm(&a, &w, &bias, &out),
            qgemm_reference(&a, &w, &bias, &out),
            "case {case}"
        );
    }
}

/// The extreme accumulator: K·255² with the weights at −128 and the
/// activations at 127, zero points −128 and 127, must still be exact.
#[test]
fn qgemm_extreme_zero_points() {
    let k = 1000;
    let (ad, wd) = (vec![127i8; k], vec![-128i8; k]);
    let a = QMatrix {
        data: &ad,
        rows: 1,
        cols: k,
        zero_point: -128,
    };
    let w = QMatrix {
        data: &wd,
        rows: 1,
        cols: k,
        zero_point: 127,
    };
    assert_eq!(accumulate(&a, &w, &[7]), vec![7 - 255 * 255 * 1000]);
}

#[test]
#[should_panic(expected = "overflows int32")]
fn qgemm_accumulator_overflow_panics() {
    let k = 40_000;
    let (ad, wd) = (vec![127i8; k], vec![-128i8; k]);
    let a = QMatrix {
        data: &ad,
        rows: 1,
        cols: k,
        zero_point: -128,
    };
    let w = QMatrix {
        data: &wd,
        rows: 1,
        cols: k,
        zero_point: 127,
    };
    accumulate(&a, &w, &[0]);
}

/// f64 dequantize → matmul → quantize, within ±1 LSB (module docs), with
/// per-channel weight scales and the multipliers built from the scales.
#[test]
fn qgemm_within_one_lsb_of_f64() {
    let mut g = Lcg(5);
    let mut off_by_one = 0;
    for _ in 0..200 {
        let (m, k, n) = (1 + g.below(5), 1 + g.below(64), 1 + g.below(6));
        let (ad, wd) = (bytes(&mut g, m * k), bytes(&mut g, n * k));
        let za = g.next_i8();
        let (sa, so) = (
            0.01 + g.below(100) as f64 * 1e-3,
            0.05 + g.below(100) as f64 * 1e-2,
        );
        let sw: Vec<f64> = (0..n).map(|_| 1e-3 + g.below(100) as f64 * 1e-4).collect();
        let bias: Vec<i32> = (0..n).map(|_| g.next_i32() >> 18).collect();
        // The scales are float32, as in a .tflite file; the oracle uses
        // the same values widened to f64.
        let (sa32, so32) = (sa as f32, so as f32);
        let sw32: Vec<f32> = sw.iter().map(|&v| v as f32).collect();
        let rq = Requant::per_channel(sa32, &sw32, so32);
        let (sa, so) = (f64::from(sa32), f64::from(so32));
        let sw: Vec<f64> = sw32.iter().map(|&v| f64::from(v)).collect();
        let zo = g.next_i8();
        let a = QMatrix {
            data: &ad,
            rows: m,
            cols: k,
            zero_point: za,
        };
        let w = QMatrix {
            data: &wd,
            rows: n,
            cols: k,
            zero_point: 0,
        };
        let out = OutputQuant {
            requant: &rq,
            zero_point: zo,
            act: Activation::NONE,
        };
        let got = qgemm(&a, &w, &bias, &out);
        for i in 0..m {
            for j in 0..n {
                let mut r = f64::from(bias[j]) * sa * sw[j];
                for kk in 0..k {
                    let av = sa * (f64::from(ad[i * k + kk]) - f64::from(za));
                    r += av * sw[j] * f64::from(wd[j * k + kk]);
                }
                let q = ((r / so).round() + f64::from(zo)).clamp(-128.0, 127.0);
                let d = (f64::from(got[i * n + j]) - q).abs();
                assert!(d <= 1.0, "({i}, {j}): {} vs {q}", got[i * n + j]);
                off_by_one += i32::from(d == 1.0);
            }
        }
    }
    assert!(off_by_one < 50, "{off_by_one} outputs off by one");
}

/// A random conv problem: input, filter, bias, params and output quant.
struct Problem {
    input: QTensor,
    filter: Filter,
    bias: Vec<i32>,
    params: Conv2dParams,
    requant: Vec<Requant>,
    zp: i8,
    act: Activation,
}

fn problem(g: &mut Lcg) -> Problem {
    let shape = [
        1 + g.below(2),
        1 + g.below(9),
        1 + g.below(9),
        1 + g.below(4),
    ];
    let (kh, kw, cout) = (1 + g.below(4), 1 + g.below(4), 1 + g.below(5));
    let mut pad = [g.below(3), g.below(3), g.below(3), g.below(3)];
    while shape[1] + pad[0] + pad[1] < kh {
        pad[1] += 1;
    }
    while shape[2] + pad[2] + pad[3] < kw {
        pad[3] += 1;
    }
    let params = Conv2dParams {
        stride: [1 + g.below(3), 1 + g.below(3)],
        pad,
    };
    let n = shape.iter().product();
    let input = QTensor::new(shape, bytes(g, n), g.next_i8());
    let fshape = [cout, kh, kw, shape[3]];
    let filter = Filter {
        shape: fshape,
        data: bytes(g, fshape.iter().product()),
    };
    let bias = (0..cout).map(|_| g.next_i32() >> 16).collect();
    let requant = (0..if g.below(2) == 0 { 1 } else { cout })
        .map(|_| multiplier(g))
        .collect();
    let zp = g.next_i8();
    let act = if g.below(2) == 0 {
        Activation::relu(zp)
    } else {
        Activation::NONE
    };
    Problem {
        input,
        filter,
        bias,
        params,
        requant,
        zp,
        act,
    }
}

impl Problem {
    fn out(&self) -> OutputQuant<'_> {
        OutputQuant {
            requant: &self.requant,
            zero_point: self.zp,
            act: self.act,
        }
    }
}

/// The convolution in `i128` from the formula, on an input first copied
/// into a larger array filled with Z_in (the padding made explicit).
fn conv_reference(p: &Problem) -> Vec<i8> {
    let [nb, h, w, ci] = p.input.shape;
    let [co, kh, kw, _] = p.filter.shape;
    let [top, bottom, left, right] = p.params.pad;
    let (ph, pw) = (h + top + bottom, w + left + right);
    let zp = p.input.zero_point;
    let mut padded = vec![zp; nb * ph * pw * ci];
    for b in 0..nb {
        for y in 0..h {
            for x in 0..w {
                for c in 0..ci {
                    padded[((b * ph + y + top) * pw + x + left) * ci + c] = p.input.at(b, y, x, c);
                }
            }
        }
    }
    let (ho, wo) = (
        (ph - kh) / p.params.stride[0] + 1,
        (pw - kw) / p.params.stride[1] + 1,
    );
    let out = p.out();
    let mut res = Vec::new();
    for b in 0..nb {
        for y in 0..ho {
            for x in 0..wo {
                for o in 0..co {
                    let mut acc = i128::from(p.bias[o]);
                    for i in 0..kh {
                        for j in 0..kw {
                            for c in 0..ci {
                                let (yy, xx) =
                                    (y * p.params.stride[0] + i, x * p.params.stride[1] + j);
                                let v = padded[((b * ph + yy) * pw + xx) * ci + c];
                                acc += (i128::from(v) - i128::from(zp))
                                    * i128::from(p.filter.at(o, i, j, c));
                            }
                        }
                    }
                    let rq = out.channel(o);
                    res.push(requant_reference(
                        acc,
                        rq.multiplier,
                        rq.shift,
                        p.zp,
                        p.act.min,
                        p.act.max,
                    ));
                }
            }
        }
    }
    res
}

#[test]
fn conv_direct_im2col_and_reference_agree() {
    let mut g = Lcg(1951);
    for case in 0..400 {
        let p = problem(&mut g);
        let direct = conv2d(&p.input, &p.filter, &p.bias, &p.params, &p.out());
        let viagemm = conv2d_im2col(&p.input, &p.filter, &p.bias, &p.params, &p.out());
        assert_eq!(direct, viagemm, "case {case}");
        assert_eq!(direct.data, conv_reference(&p), "case {case}");
        assert_eq!(direct.zero_point, p.zp);
    }
}

/// An input that is Z_in everywhere is real zero, padding included, so
/// every output is requant(bias) — at the borders too.
#[test]
fn constant_zero_point_input_gives_bias_everywhere() {
    let mut g = Lcg(3);
    for _ in 0..50 {
        let mut p = problem(&mut g);
        p.params.pad = [2, 2, 2, 2];
        p.input.data.fill(p.input.zero_point);
        for got in [
            conv2d(&p.input, &p.filter, &p.bias, &p.params, &p.out()),
            conv2d_im2col(&p.input, &p.filter, &p.bias, &p.params, &p.out()),
        ] {
            let co = p.filter.shape[0];
            for (idx, &v) in got.data.iter().enumerate() {
                let o = idx % co;
                let rq = p.out().channel(o);
                let want = mbqm_reference(p.bias[o], rq.multiplier, rq.shift).unwrap();
                let want =
                    (i64::from(want) + i64::from(p.zp)).clamp(p.act.min.into(), p.act.max.into());
                assert_eq!(i64::from(v), want);
            }
        }
    }
}

/// Padded convolution equals unpadded convolution of the input padded by
/// hand with Z_in; the im2col rows at padded taps hold Z_in.
#[test]
fn padding_is_the_input_zero_point() {
    let mut g = Lcg(11);
    for _ in 0..100 {
        let p = problem(&mut g);
        let [nb, h, w, ci] = p.input.shape;
        let [top, bottom, left, right] = p.params.pad;
        let (ph, pw) = (h + top + bottom, w + left + right);
        let mut data = vec![p.input.zero_point; nb * ph * pw * ci];
        for b in 0..nb {
            for y in 0..h {
                for x in 0..w {
                    for c in 0..ci {
                        data[((b * ph + y + top) * pw + x + left) * ci + c] =
                            p.input.at(b, y, x, c);
                    }
                }
            }
        }
        let big = QTensor::new([nb, ph, pw, ci], data, p.input.zero_point);
        let nopad = Conv2dParams {
            stride: p.params.stride,
            pad: [0; 4],
        };
        let want = conv2d(&big, &p.filter, &p.bias, &nopad, &p.out());
        assert_eq!(
            conv2d(&p.input, &p.filter, &p.bias, &p.params, &p.out()),
            want
        );
        let [_, kh, kw, _] = p.filter.shape;
        assert_eq!(
            im2col(&p.input, kh, kw, &p.params),
            im2col(&big, kh, kw, &nopad)
        );
    }
}

#[test]
fn max_pool_matches_reference() {
    let mut g = Lcg(22);
    for _ in 0..100 {
        let shape = [
            1 + g.below(2),
            1 + g.below(9),
            1 + g.below(9),
            1 + g.below(4),
        ];
        let x = QTensor::new(shape, bytes(&mut g, shape.iter().product()), g.next_i8());
        let y = max_pool_2x2(&x);
        let [nb, h, w, c] = shape;
        assert_eq!(y.shape, [nb, h / 2, w / 2, c]);
        assert_eq!(y.zero_point, x.zero_point);
        let mut k = 0;
        for b in 0..nb {
            for r in 0..h / 2 {
                for s in 0..w / 2 {
                    for ch in 0..c {
                        let m = x
                            .at(b, 2 * r, 2 * s, ch)
                            .max(x.at(b, 2 * r + 1, 2 * s, ch))
                            .max(x.at(b, 2 * r, 2 * s + 1, ch))
                            .max(x.at(b, 2 * r + 1, 2 * s + 1, ch));
                        assert_eq!(y.data[k], m);
                        k += 1;
                    }
                }
            }
        }
    }
}
