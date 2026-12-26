#![doc = "Reversible two-stream RevNet coupling blocks (y1 = x1 + F(x2), y2 = x2 + G(y1))."]

use crate::ImportError;
use crate::emit::{Layout, Rom};
use crate::emit_revnet;
use crate::graph::QParams;
use crate::linear::{LinearLayer, eval as eval_linear};
use crate::parse_revnet;
use crate::proto::Model;

#[doc = "One coupling branch function (F or G) as a sequence of quantized linear layers."]
#[derive(Clone, Debug, PartialEq)]
pub struct CouplingFn {
    #[doc = "Sequential quantized linear layers from stream width d to d."]
    pub layers: Vec<LinearLayer>,
}

#[doc = "One reversible two-stream RevNet coupling block: y1 = x1 + F(x2), y2 = x2 + G(y1)."]
#[derive(Clone, Debug, PartialEq)]
pub struct RevBlock {
    #[doc = "Coupling update added to stream 1 from stream 2."]
    pub f: CouplingFn,
    #[doc = "Coupling update added to stream 2 from updated stream 1."]
    pub g: CouplingFn,
}

#[doc = "A stack of reversible two-stream RevNet coupling blocks."]
#[derive(Clone, Debug, PartialEq)]
pub struct RevNet {
    #[doc = "Width d of each stream (total width is 2 * d)."]
    pub stream_width: usize,
    #[doc = "Token count per sample (1 for [1, 2*d], S for [1, S, 2*d])."]
    pub tokens: usize,
    #[doc = "Coupling blocks executed in sequence."]
    pub blocks: Vec<RevBlock>,
    #[doc = "Optional head QuantizeLinear parameters."]
    pub input: Option<QParams>,
    #[doc = "Optional tail DequantizeLinear parameters."]
    pub output: Option<QParams>,
}

#[doc = "A lowered zero-burn in-place reversible RevNet program."]
#[derive(Clone, Debug, PartialEq)]
pub struct RevNetProgram {
    #[doc = "Generated Recant source."]
    pub source: String,
    #[doc = "Read-only ROM image."]
    pub rom: Rom,
    #[doc = "Store layout (input and output share the same in-place stream words)."]
    pub layout: Layout,
    #[doc = "Matched RevNet specification."]
    pub net: RevNet,
}

#[doc = "Parse a real ONNX two-stream RevNet graph into a RevNet specification."]
pub fn parse(model: &Model) -> Result<RevNet, ImportError> {
    parse_revnet::parse(model)
}

#[doc = "Reference integer forward evaluation of a RevNet on row-major [tokens, 2 * d] input."]
pub fn eval_forward(net: &RevNet, x: &[i32]) -> Vec<i32> {
    let (s, d) = (net.tokens, net.stream_width);
    let mut s1 = Vec::with_capacity(s * d);
    let mut s2 = Vec::with_capacity(s * d);
    for tok in 0..s {
        let base = tok * 2 * d;
        s1.extend_from_slice(&x[base..base + d]);
        s2.extend_from_slice(&x[base + d..base + 2 * d]);
    }
    for blk in &net.blocks {
        let df = eval_linear(&blk.f.layers, &s2);
        for (a, dv) in s1.iter_mut().zip(&df) {
            *a = a.wrapping_add(*dv);
        }
        let dg = eval_linear(&blk.g.layers, &s1);
        for (b, dv) in s2.iter_mut().zip(&dg) {
            *b = b.wrapping_add(*dv);
        }
    }
    let mut out = Vec::with_capacity(s * 2 * d);
    for tok in 0..s {
        out.extend_from_slice(&s1[tok * d..(tok + 1) * d]);
        out.extend_from_slice(&s2[tok * d..(tok + 1) * d]);
    }
    out
}

#[doc = "Reference analytical inverse evaluation of a RevNet on row-major [tokens, 2 * d] output."]
pub fn eval_backward(net: &RevNet, y: &[i32]) -> Vec<i32> {
    let (s, d) = (net.tokens, net.stream_width);
    let mut s1 = Vec::with_capacity(s * d);
    let mut s2 = Vec::with_capacity(s * d);
    for tok in 0..s {
        let base = tok * 2 * d;
        s1.extend_from_slice(&y[base..base + d]);
        s2.extend_from_slice(&y[base + d..base + 2 * d]);
    }
    for blk in net.blocks.iter().rev() {
        let dg = eval_linear(&blk.g.layers, &s1);
        for (b, dv) in s2.iter_mut().zip(&dg) {
            *b = b.wrapping_sub(*dv);
        }
        let df = eval_linear(&blk.f.layers, &s2);
        for (a, dv) in s1.iter_mut().zip(&df) {
            *a = a.wrapping_sub(*dv);
        }
    }
    let mut out = Vec::with_capacity(s * 2 * d);
    for tok in 0..s {
        out.extend_from_slice(&s1[tok * d..(tok + 1) * d]);
        out.extend_from_slice(&s2[tok * d..(tok + 1) * d]);
    }
    out
}

#[doc = "Lower a RevNet specification into a verified zero-burn in-place Recant program."]
pub fn lower(net: &RevNet) -> Result<RevNetProgram, ImportError> {
    emit_revnet::lower(net)
}

#[doc = "Import ONNX bytes of a two-stream RevNet into a verified zero-burn in-place Recant program."]
pub fn import(bytes: &[u8]) -> Result<RevNetProgram, ImportError> {
    let model = crate::proto::model(bytes)?;
    let net = parse(&model)?;
    lower(&net)
}
