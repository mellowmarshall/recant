#![doc = "Token-major sample and projection matrices from the reversible stack fixture."]

use recant_onnx::attention::{AttnConfig, MultiHeadAttention, ScaleSpec, softmax_lut};
use recant_onnx::graph::QParams;
use recant_onnx::linear::{LinearLayer, LinearRequant};
use recant_onnx::norm::{Kind, Norm};
use recant_onnx::rev_transformer::{Block, RevTransformer};

pub(crate) const INPUT: [i32; 16] = [
    127, -128, 3, 2, 127, -128, 3, 1, 4, 1, -128, 127, -128, 127, 5, -12,
];

fn projection(k: usize, n: usize, data: &[i32]) -> LinearLayer {
    let mut w = Vec::new();
    for j in 0..n {
        w.extend(data[j..].iter().step_by(n).copied());
    }
    LinearLayer {
        k,
        n,
        w,
        bias: vec![0; n],
        za: if k == 3 { -128 } else { 0 },
        zw: 0,
        zy: if n == 3 { -128 } else { 0 },
        tokens: 2,
        requant: LinearRequant::StepTable {
            s_f32: match (k, n) {
                (4, 3) => 1.0,
                (3, 4) => 0.25,
                _ => 0.5,
            },
            relu: n == 3,
        },
    }
}

pub(crate) fn stack(layers: usize, heads: usize) -> RevTransformer {
    let stream = QParams {
        scale: 0.25,
        zero: 0,
    };
    let norm = |kind| Norm {
        kind,
        tokens: 2,
        gain: vec![1.0; 4],
        bias: vec![0.0; 4],
        epsilon: 0.0,
        input: stream,
        output: stream,
    };
    let (scale, temp) = ScaleSpec::from_real(0.25 * 0.25 / 2.0).unwrap();
    let attention = MultiHeadAttention {
        num_heads: heads,
        qkv: [
            projection(4, 4, &[2, 0, 0, 0, 0, 2, 0, 0, 0, 0, 2, 0, 0, 0, 0, 2]),
            projection(4, 4, &[1, 2, 0, 0, 0, -1, 1, 0, 0, 0, 2, 0, 1, 0, 0, 1]),
            projection(4, 4, &[1, 0, 1, 0, 0, 2, 0, 1, 0, 0, -1, 0, 1, 0, 0, 2]),
        ],
        wo: projection(4, 4, &[2, 0, 0, 1, 0, 1, -1, 0, 1, 0, 2, 0, 0, 1, 0, 2]),
        attn: AttnConfig {
            seq_len: 2,
            d_k: 4 / heads,
            d_v: 4 / heads,
            zq: 0,
            zk: 0,
            zv: 0,
            scale,
            lut: softmax_lut(temp),
        },
    };
    let block = Block {
        norm1: norm(Kind::Rms),
        norm2: norm(Kind::Layer),
        attention,
        ffn: [
            projection(4, 3, &[1, 2, -3, -3, 1, 0, 1, 0, 1, -1, 2, -1]),
            projection(3, 4, &[1, 2, -3, 4, 1, -2, 1, 1, -2, 1, 3, -1]),
        ],
    };
    RevTransformer {
        stream,
        tokens: 2,
        width: 4,
        blocks: vec![block; layers],
    }
}
