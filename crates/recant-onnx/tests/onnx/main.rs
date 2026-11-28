//! Integration tests for `recant-onnx`, on the committed ONNX Runtime
//! 1.32.0 records (`data/*_ort.tsv`, tool output with their provenance in
//! their headers; no Python runs here).

mod edges;
mod import;
mod malformed;
mod ort;
mod rmir;

use recant_onnx::Imported;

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

/// One row of an ORT record: the float input, the int8 tensors ORT gave
/// (the input's `QuantizeLinear`, then each layer's output) and the
/// dequantized output.
#[derive(Clone, Debug)]
pub struct Row {
    /// `test` or `probe` (the digits record), `tie`, `chain`.
    pub kind: String,
    /// The row's id.
    pub id: usize,
    /// The true digit of a test image.
    pub label: Option<usize>,
    /// The float input.
    pub x: Vec<f32>,
    /// ORT's int8 tensors: input, then each layer's output.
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

/// The rows of a record: `#` lines and the column header skipped.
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
            n => panic!("{n} columns in {l:?}"),
        }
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

/// The chain probe model, imported.
pub fn chain() -> Imported {
    recant_onnx::import(CHAIN).expect("the committed chain probe model imports")
}
