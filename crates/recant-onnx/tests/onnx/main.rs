//! Integration tests for `recant-onnx`, on the committed ONNX Runtime
//! 1.32.0 records (`data/*_ort.tsv`, tool output with their provenance in
//! their headers; no Python runs here).

mod attention;
#[path = "../../fixtures/baby_jev.rs"]
mod baby_jev;
mod conv;
mod edges;
mod import;
mod malformed;
mod onnx_builder;
mod ort;
mod residual;
mod rev_linear;
mod revnet;
mod rmir;
mod silicon;
mod silicon_attn;
mod spatial_emit;
mod spatial_map;
mod tcn;
mod transformer;
#[path = "../../fixtures/transformer.rs"]
mod transformer_fixture;

use recant_onnx::Imported;
use recant_onnx::graph::{QLayer, Stage};

/// The committed QDQ digits MLP.
pub const DIGITS: &[u8] = include_bytes!("../../data/digits_mlp_qdq.onnx");
/// ORT 1.32.0 on it.
pub const DIGITS_ORT: &str = include_str!("../../data/digits_mlp_qdq_ort.tsv");
/// The committed exact-tie probe model.
pub const TIE: &[u8] = include_bytes!("../../data/tie_probe_qdq.onnx");
/// ORT 1.32.0 on it.
pub const TIE_ORT: &str = include_str!("../../data/tie_probe_qdq_ort.tsv");
/// The committed chain probe model (Reshape, Flatten, MatMul + Add, Relu,
/// QLinearMatMul).
pub const CHAIN: &[u8] = include_bytes!("../../data/chain_probe_qdq.onnx");
/// ORT 1.32.0 on it.
pub const CHAIN_ORT: &str = include_str!("../../data/chain_probe_qdq_ort.tsv");

/// The committed QDQ digits 2-D CNN (NCHW).
pub const CNN2D: &[u8] = include_bytes!("../../data/digits_cnn2d_qdq.onnx");
/// ORT 1.32.0 on it.
pub const CNN2D_ORT: &str = include_str!("../../data/digits_cnn2d_qdq_ort.tsv");
/// The committed QDQ digits 1-D CNN (NCL, asymmetric pads).
pub const CNN1D: &[u8] = include_bytes!("../../data/digits_cnn1d_qdq.onnx");
/// ORT 1.32.0 on it.
pub const CNN1D_ORT: &str = include_str!("../../data/digits_cnn1d_qdq_ort.tsv");
/// The committed convolution tie probe (QDQ Conv + Relu, QDQ and int8
/// MaxPool, QLinearConv with and without a bias).
pub const CONV_TIE: &[u8] = include_bytes!("../../data/conv_tie_probe.onnx");
/// ORT 1.32.0 on it.
pub const CONV_TIE_ORT: &str = include_str!("../../data/conv_tie_probe_ort.tsv");

/// The committed QDQ digits residual 1-D CNN (Conv, skip Add, AveragePool
/// of 2 taps, Flatten, Gemm).
pub const RESNET: &[u8] = include_bytes!("../../data/digits_resnet1d_qdq.onnx");
/// ORT 1.32.0 on it.
pub const RESNET_ORT: &str = include_str!("../../data/digits_resnet1d_qdq_ort.tsv");
/// The committed pool, residual and layout probe (AveragePool and
/// GlobalAveragePool 1-D and 2-D, a skip Add of distinct scales, Reshape,
/// Squeeze, Unsqueeze, Flatten).
pub const POOLS: &[u8] = include_bytes!("../../data/pool_view_probe.onnx");
/// ORT 1.32.0 on it.
pub const POOLS_ORT: &str = include_str!("../../data/pool_view_probe_ort.tsv");

/// One row of an ORT record: the float input, the int8 tensors ORT gave
/// (the input's `QuantizeLinear`, then each layer's output) and the
/// dequantized output.
#[derive(Clone, Debug)]
pub struct Row {
    /// `test` or `probe` (the digits records), `tie`, `chain`.
    pub kind: String,
    /// The row's id.
    pub id: usize,
    /// The true digit of a test image.
    pub label: Option<usize>,
    /// The float input.
    pub x: Vec<f32>,
    /// ORT's int8 tensors: input, then each stage's output.
    pub q: Vec<Vec<i32>>,
    /// ORT's float output.
    pub y: Vec<f32>,
}

fn floats(s: &str) -> Vec<f32> {
    s.split(',').map(|v| v.parse().expect("an f32")).collect()
}

fn ints(s: &str) -> Vec<i32> {
    s.split(',').map(|v| v.parse().expect("an int")).collect()
}

/// Skip the header and comment lines. Convolution rows give kind, id, label,
/// float input, each byte tensor in order and the float output.
pub fn rows(tsv: &str) -> Vec<Row> {
    let data = tsv.lines().filter(|l| !l.starts_with('#')).skip(1);
    data.map(|l| {
        let c: Vec<&str> = l.split('\t').collect();
        match c.len() {
            8 => Row {
                kind: c[0].to_string(),
                id: c[1].parse().expect("id"),
                label: c[2].parse().ok(),
                x: floats(c[3]),
                q: vec![ints(c[4]), ints(c[5]), ints(c[6])],
                y: floats(c[7]),
            },
            6 => Row {
                kind: "chain".to_string(),
                id: c[0].parse().expect("id"),
                label: None,
                x: floats(c[1]),
                q: vec![ints(c[2]), ints(c[3]), ints(c[4])],
                y: floats(c[5]),
            },
            5 => Row {
                kind: "tie".to_string(),
                id: c[0].parse().expect("id"),
                label: None,
                x: floats(c[1]),
                q: vec![ints(c[2]), ints(c[3])],
                y: floats(c[4]),
            },
            n if n >= 9 => Row {
                kind: c[0].to_string(),
                id: c[1].parse().expect("id"),
                label: c[2].parse().ok(),
                x: floats(c[3]),
                q: c[4..n - 1].iter().map(|t| ints(t)).collect(),
                y: floats(c[n - 1]),
            },
            n => panic!("{n} columns in {l:?}"),
        }
    })
    .collect()
}

/// The requantizing layers of `m`, in order (its other stages left out).
pub fn layers(m: &Imported) -> Vec<&QLayer> {
    m.net
        .stages
        .iter()
        .filter_map(|s| match s {
            Stage::Layer(l) => Some(l),
            _ => None,
        })
        .collect()
}

/// The digits model, imported.
pub fn digits() -> Imported {
    recant_onnx::import(DIGITS).expect("the committed digits model imports")
}

/// The tie probe model, imported.
pub fn tie() -> Imported {
    recant_onnx::import(TIE).expect("the committed tie probe model imports")
}

/// The 2-D CNN, imported.
pub fn cnn2d() -> Imported {
    recant_onnx::import(CNN2D).expect("the committed 2-D CNN imports")
}

/// The 1-D CNN, imported.
pub fn cnn1d() -> Imported {
    recant_onnx::import(CNN1D).expect("the committed 1-D CNN imports")
}

/// The convolution tie probe, imported.
pub fn conv_tie() -> Imported {
    recant_onnx::import(CONV_TIE).expect("the committed convolution tie probe imports")
}

/// The pool, residual and layout probe, imported.
pub fn pools() -> Imported {
    recant_onnx::import(POOLS).expect("the committed pool probe imports")
}

/// `bytes` matched and given its ROM and layout, with no source: the
/// import without its toolchain check (which takes seconds for the
/// residual CNN), for the golden and the tables.
pub fn lowered(bytes: &[u8]) -> Imported {
    let model = recant_onnx::proto::model(bytes).expect("decodes");
    let net = recant_onnx::graph::lower(&model).expect("matches");
    let rom = recant_onnx::emit::rom(&net).expect("a ROM");
    let layout = recant_onnx::emit::layout(&net);
    Imported {
        source: String::new(),
        rom,
        layout,
        net,
    }
}

/// The chain probe model, imported.
pub fn chain() -> Imported {
    recant_onnx::import(CHAIN).expect("the committed chain probe model imports")
}
