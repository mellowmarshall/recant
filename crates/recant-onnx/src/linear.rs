#![doc = "Quantized Gemm, MatMul, and QLinearMatMul parsing and reference evaluation."]

use crate::ImportError;
use crate::emit::{Layout, Rom};
use crate::emit_linear::{self, requant_linear};
use crate::graph::QParams;
use crate::proto::{Model, Node};
use crate::qparams::{Matcher, attr, bias_dense, int8, label, output, refuse, weights};
use crate::requant::QMIN;
use crate::tensor::{FLOAT, INT8, INT32, Tensor};
use crate::wellformed::{OpSpec, check_nodes, check_opset, value_shape};

#[doc = "Requantization mode for a quantized linear layer."]
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LinearRequant {
    #[doc = "Exact ORT step-table requantization over the reachable accumulator range."]
    StepTable {
        #[doc = "Combined scale (s_a * s_w) / s_y in f32."]
        s_f32: f32,
        #[doc = "Whether a ReLU clamp at zy is fused."]
        relu: bool,
    },
    #[doc = "Deterministic fixed-point arithmetic right shift requantization."]
    Shift {
        #[doc = "Right-shift bit count in 0..=30."]
        shift: u8,
        #[doc = "Whether a ReLU clamp at zy is fused."]
        relu: bool,
    },
    #[doc = "Exact modular 32-bit integer accumulation without requantization."]
    Exact,
}

#[doc = "A quantized dense or token-wise linear layer."]
#[derive(Clone, Debug, PartialEq)]
pub struct LinearLayer {
    #[doc = "Row-major int8 weights [n, k]."]
    pub w: Vec<i32>,
    #[doc = "Output feature count."]
    pub n: usize,
    #[doc = "Input feature count."]
    pub k: usize,
    #[doc = "Token count per sample (1 for 2-D [1, k], S for 3-D [1, S, k])."]
    pub tokens: usize,
    #[doc = "Int32 bias, one per output feature."]
    pub bias: Vec<i32>,
    #[doc = "Input zero point."]
    pub za: i32,
    #[doc = "Weight zero point."]
    pub zw: i32,
    #[doc = "Output zero point."]
    pub zy: i32,
    #[doc = "Requantization strategy."]
    pub requant: LinearRequant,
}

#[doc = "An imported reversible quantized linear program."]
#[derive(Clone, Debug, PartialEq)]
pub struct LinearProgram {
    #[doc = "Generated Recant source."]
    pub source: String,
    #[doc = "Read-only ROM words."]
    pub rom: Rom,
    #[doc = "Store variable layout."]
    pub layout: Layout,
    #[doc = "Parsed quantized linear layers."]
    pub layers: Vec<LinearLayer>,
    #[doc = "Whether the output is accumulated additively in-place (y += f(x))."]
    pub residual: bool,
}

impl LinearProgram {
    #[doc = "Build a start store with input x and initial output words y_init (for residual y += f(x))."]
    pub fn store_with_output(&self, x: &[i32], y_init: &[i32]) -> Vec<u32> {
        let mut s = self.layout.store(x, &self.rom);
        for (slot, v) in s[self.layout.output.clone()].iter_mut().zip(y_init) {
            *slot = *v as u32;
        }
        s
    }
}

const LINEAR_OPS: &[OpSpec] = &[
    ("QuantizeLinear", 2, 3, 1, 1),
    ("DequantizeLinear", 2, 3, 1, 1),
    ("Gemm", 2, 3, 1, 1),
    ("MatMul", 2, 2, 1, 1),
    ("Add", 2, 2, 1, 1),
    ("Relu", 1, 1, 1, 1),
    ("QLinearMatMul", 8, 8, 1, 1),
];

fn checked_bias((t, s, z): (Tensor, f32, i32), a: QParams, sw: f32) -> Result<Tensor, ImportError> {
    match z == 0 && s.to_bits() == (a.scale * sw).to_bits() {
        true => Ok(t),
        false => refuse(format!(
            "bias {:?} is not scale s_a * s_w with zero point 0",
            t.name
        )),
    }
}

pub(crate) fn check_no_attrs(n: &Node) -> Result<(), ImportError> {
    if let Some(a) = n.attrs.first() {
        return Err(attr(n, &a.name, "this op accepts no attributes"));
    }
    Ok(())
}

pub(crate) fn match_qlinear_matmul<'g>(
    mt: &mut Matcher<'g>,
    n: &'g Node,
    cur_q: QParams,
    tokens: usize,
    cur_w: usize,
) -> Result<(LinearLayer, &'g str, QParams), ImportError> {
    check_no_attrs(n)?;
    let a = mt.qdq_at(n, 1)?;
    let w = mt.qdq_at(n, 4)?;
    let y = mt.qdq_at(n, 6)?;
    if a != cur_q {
        return refuse(format!(
            "{} input params differ from its producer's",
            label(n)
        ));
    }
    let wt = int8(mt.init(mt.arg(n, 3)?)?)?;
    let (rows, out_n, k) = weights(wt, false)?;
    if k != cur_w {
        return refuse(format!("{} takes {k} values, given {cur_w}", label(n)));
    }
    let s_f32 = (a.scale * w.scale) / y.scale;
    if !(s_f32.is_finite() && s_f32 > 0.0) {
        return refuse(format!(
            "{}: requantization scale {s_f32} is not finite and positive",
            label(n)
        ));
    }
    let layer = LinearLayer {
        w: rows,
        n: out_n,
        k,
        tokens,
        bias: vec![0; out_n],
        za: a.zero,
        zw: w.zero,
        zy: y.zero,
        requant: LinearRequant::StepTable { s_f32, relu: false },
    };
    Ok((layer, output(n)?, y))
}

pub(crate) fn match_qdq_linear<'g>(
    mt: &mut Matcher<'g>,
    n: &'g Node,
    a: QParams,
    rank: usize,
    tokens: usize,
    cur_w: usize,
) -> Result<(LinearLayer, &'g str, QParams), ImportError> {
    let (mut v, rows, out_n, k, w_q, b) = match n.op.as_str() {
        "Gemm" => {
            if rank != 2 {
                return refuse(format!("{} requires rank-2 input", label(n)));
            }
            let has_b = n.inputs.get(2).is_some_and(|s| !s.is_empty());
            for at in &n.attrs {
                let ok = match at.name.as_str() {
                    "alpha" => at.f == Some(1.0),
                    "beta" => {
                        has_b && at.f == Some(1.0) || !has_b && at.f.is_some_and(f32::is_finite)
                    }
                    "transA" => at.i == Some(0),
                    "transB" => matches!(at.i, Some(0 | 1)),
                    _ => false,
                };
                if !ok {
                    return Err(attr(n, &at.name, "only alpha = beta = 1, transA = 0"));
                }
            }
            let tb = n
                .attrs
                .iter()
                .any(|at| at.name == "transB" && at.i == Some(1));
            let w = mt.constant(mt.arg(n, 1)?, INT8)?;
            let (rows, out_n, k) = weights(&w.0, tb)?;
            let b = match n.inputs.get(2).filter(|s| !s.is_empty()) {
                Some(bn) => Some(checked_bias(mt.constant(bn, INT32)?, a, w.1)?),
                None => None,
            };
            (
                output(n)?,
                rows,
                out_n,
                k,
                QParams {
                    scale: w.1,
                    zero: w.2,
                },
                b,
            )
        }
        "MatMul" => {
            check_no_attrs(n)?;
            let w = mt.constant(mt.arg(n, 1)?, INT8)?;
            let (rows, out_n, k) = weights(&w.0, false)?;
            let mut out = output(n)?;
            let mut b = None;
            let next = mt
                .users
                .get(out)
                .and_then(|u| u.first())
                .map(|i| &mt.g.nodes[*i]);
            if next.is_some_and(|add| add.op == "Add") {
                let add = mt.sole(out)?;
                check_no_attrs(add)?;
                let other = add
                    .inputs
                    .iter()
                    .find(|s| s.as_str() != out)
                    .cloned()
                    .unwrap_or_default();
                b = Some(checked_bias(mt.constant(&other, INT32)?, a, w.1)?);
                out = output(add)?;
            }
            (
                out,
                rows,
                out_n,
                k,
                QParams {
                    scale: w.1,
                    zero: w.2,
                },
                b,
            )
        }
        _ => return refuse(format!("{} is not Gemm or MatMul", label(n))),
    };
    if k != cur_w {
        return refuse(format!("{} takes {k} values, given {cur_w}", label(n)));
    }
    let bias_vec = match b {
        Some(t) => bias_dense(&t, out_n)?,
        None => vec![0; out_n],
    };
    let mut relu = false;
    let mut q = mt.sole(v)?;
    if q.op == "Relu" {
        check_no_attrs(q)?;
        relu = true;
        v = output(q)?;
        q = mt.sole(v)?;
    }
    if q.op != "QuantizeLinear" {
        return refuse(format!("{} does not end in QuantizeLinear", label(n)));
    }
    let y = mt.qdq(q)?;
    if relu && y.zero != QMIN {
        return refuse(format!(
            "{}: a Relu before zero point {}, not -128",
            label(n),
            y.zero
        ));
    }
    let s_f32 = (a.scale * w_q.scale) / y.scale;
    if !(s_f32.is_finite() && s_f32 > 0.0) {
        return refuse(format!(
            "{}: requantization scale {s_f32} is not finite and positive",
            label(n)
        ));
    }
    let layer = LinearLayer {
        w: rows,
        n: out_n,
        k,
        tokens,
        bias: bias_vec,
        za: a.zero,
        zw: w_q.zero,
        zy: y.zero,
        requant: LinearRequant::StepTable { s_f32, relu },
    };
    Ok((layer, output(q)?, y))
}

#[doc = "Parse a quantized linear ONNX model (Gemm, MatMul, QLinearMatMul) into LinearLayers."]
pub fn parse(model: &Model) -> Result<Vec<LinearLayer>, ImportError> {
    check_opset(model)?;
    let g = &model.graph;
    check_nodes(g, LINEAR_OPS)?;
    let ([x], [out]) = (g.inputs.as_slice(), g.outputs.as_slice()) else {
        return refuse(format!(
            "{} inputs and {} outputs, not one of each",
            g.inputs.len(),
            g.outputs.len()
        ));
    };
    let (rank, tokens, mut cur_w, in_elem) = value_shape(x, true, false)?;
    let (out_rank, out_tokens, out_w, out_elem) = value_shape(out, true, false)?;
    if out_rank != rank || out_tokens != tokens {
        return Err(ImportError::IoShape {
            value: out.name.clone(),
            why: "output rank or token count differs from input",
        });
    }
    let mut mt = Matcher::new(g);
    let (mut cur_val, mut cur_q): (&str, Option<QParams>) = match in_elem {
        FLOAT => {
            let head = mt.sole(&x.name)?;
            if head.op != "QuantizeLinear" {
                return refuse(format!(
                    "float input {:?} is read by {}, not QuantizeLinear",
                    x.name,
                    label(head)
                ));
            }
            (output(head)?, Some(mt.qdq(head)?))
        }
        INT8 => (x.name.as_str(), None),
        _ => {
            return Err(ImportError::Dtype {
                tensor: x.name.clone(),
                dtype: in_elem,
            });
        }
    };
    let mut layers = Vec::new();
    loop {
        if out_elem == INT8 && cur_val == out.name.as_str() && mt.live(cur_val).is_empty() {
            break;
        }
        let n = mt.sole(cur_val)?;
        match n.op.as_str() {
            "QLinearMatMul" => {
                let q = match cur_q {
                    Some(q) => q,
                    None => mt.qdq_at(n, 1)?,
                };
                let (l, next_v, next_q) = match_qlinear_matmul(&mut mt, n, q, tokens, cur_w)?;
                cur_w = l.n;
                layers.push(l);
                cur_val = next_v;
                cur_q = Some(next_q);
            }
            "DequantizeLinear" => {
                let q = mt.qdq(n)?;
                if let Some(prev) = cur_q
                    && prev != q
                {
                    return refuse(format!("{} params differ from its producer's", label(n)));
                }
                let f = output(n)?;
                if out_elem == FLOAT && f == out.name.as_str() && mt.live(f).is_empty() {
                    break;
                }
                let next = mt.sole(f)?;
                let (l, next_v, next_q) = match_qdq_linear(&mut mt, next, q, rank, tokens, cur_w)?;
                cur_w = l.n;
                layers.push(l);
                cur_val = next_v;
                cur_q = Some(next_q);
            }
            _ => return refuse(format!("{} is not on a quantized linear chain", label(n))),
        }
    }
    if cur_w != out_w {
        return Err(ImportError::IoShape {
            value: out.name.clone(),
            why: "output width differs from last layer",
        });
    }
    if let Some(i) = mt.used.iter().position(|u| !u) {
        return refuse(format!(
            "{} is not on the matched linear chain",
            label(&g.nodes[i])
        ));
    }
    if layers.is_empty() {
        return refuse("no linear layer".to_string());
    }
    Ok(layers)
}

#[doc = "Reference integer evaluation of one LinearLayer on flat [tokens, k] inputs."]
pub fn eval_layer(layer: &LinearLayer, x: &[i32]) -> Vec<i32> {
    let mut out = Vec::with_capacity(layer.tokens * layer.n);
    let (za, zw) = (i64::from(layer.za), i64::from(layer.zw));
    for tok in 0..layer.tokens {
        let base = tok * layer.k;
        for j in 0..layer.n {
            let mut acc = i64::from(layer.bias[j]);
            let row = j * layer.k;
            for i in 0..layer.k {
                acc += (i64::from(x[base + i]) - za) * (i64::from(layer.w[row + i]) - zw);
            }
            out.push(requant_linear(acc as i32, layer.zy, layer.requant));
        }
    }
    out
}

#[doc = "Reference integer evaluation of a sequence of LinearLayers."]
pub fn eval(layers: &[LinearLayer], x: &[i32]) -> Vec<i32> {
    let mut cur = x.to_vec();
    for l in layers {
        cur = eval_layer(l, &cur);
    }
    cur
}

#[doc = "Emit a verified zero-burn Recant program from LinearLayers."]
pub fn emit_layers(layers: &[LinearLayer], residual: bool) -> Result<LinearProgram, ImportError> {
    emit_linear::emit_layers(layers, residual)
}

#[doc = "Import ONNX bytes containing quantized Gemm, MatMul, or QLinearMatMul layers."]
pub fn import(bytes: &[u8]) -> Result<LinearProgram, ImportError> {
    let model = crate::proto::model(bytes)?;
    let layers = parse(&model)?;
    emit_layers(&layers, false)
}

#[doc = "Import ONNX bytes as a reversible additive residual linear program (y += f(x))."]
pub fn import_residual(bytes: &[u8]) -> Result<LinearProgram, ImportError> {
    let model = crate::proto::model(bytes)?;
    let layers = parse(&model)?;
    emit_layers(&layers, true)
}
