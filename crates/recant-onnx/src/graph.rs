//! The QDQ graph matcher: an ONNX graph of the `ai.onnx` domain to a chain
//! of integer layers ([`QLayer`]), or a refusal that names what does not
//! match.
//!
//! The chain is the one `onnxruntime.quantization.quantize_static` writes
//! in QDQ format, per tensor, and the one ONNX Runtime fuses into its
//! integer kernels (`QGemm`, `QLinearMatMul`):
//!
//! - a head `QuantizeLinear` on the one graph input;
//! - layers, each `DequantizeLinear` of the activation, then `Gemm`,
//!   `MatMul` (+ `Add`) or `Conv` with a `DequantizeLinear`'d int8 weight
//!   and int32 bias (bias scale exactly `f32(s_a * s_w)`, zero point 0), an
//!   optional `Relu` (only before a zero point of -128, which ORT fuses it
//!   into), and a `QuantizeLinear`; or one `QLinearMatMul` or
//!   `QLinearConv`;
//! - `MaxPool` stages ([`Stage::MaxPool`]): on the int8 value itself, or
//!   as `DequantizeLinear -> MaxPool -> QuantizeLinear` with one scale and
//!   zero point (a requantizing MaxPool is refused);
//! - `AveragePool` and `GlobalAveragePool` stages ([`Stage::AvgPool`],
//!   [`crate::pool`]) as `DequantizeLinear -> op -> QuantizeLinear`;
//! - residual `Add` stages ([`Stage::Add`], [`crate::residual`]): an
//!   earlier int8 value, read again through a `DequantizeLinear`, added to
//!   the chain's value, then a `QuantizeLinear`;
//! - `Flatten`, `Reshape`, `Squeeze` and `Unsqueeze` pass through (the
//!   private `view` module), on either side of a `DequantizeLinear` (a
//!   `DQ -> op -> Q` pair must keep its scale and zero point);
//! - a tail `DequantizeLinear` whose output is the one graph output.
//!
//! Every activation is int8 with one scale and zero point; every weight is
//! int8 with one scale; every requantization scale is finite and positive.
//! Every node of the graph must be on the chain, and every value but a
//! residual skip has one reader. The node, value and shape
//! rules are the private `wellformed` module's; the reading of each node's
//! params is the private `qparams` module's; convolution and pooling
//! windows are [`crate::conv`]'s.

use crate::ImportError;
use crate::conv::{Reader, Window, kernel, per_output, same_params, window};
use crate::pool::{self, AvgPool};
use crate::proto::{Model, Node};
use crate::qparams::{Matcher, Rows, attr, bias, bias_dense, int8, label, output, refuse, weights};
use crate::requant::QMIN;
use crate::residual::{self, QAdd, Skips};
use crate::tensor::{INT8, INT32, Tensor};
use crate::view::{VIEWS, view};
use crate::wellformed::{Flow, nodes};

/// A per-tensor quantization: real value = `scale * (q - zero)`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct QParams {
    /// The scale.
    pub scale: f32,
    /// The zero point.
    pub zero: i32,
}

/// One integer layer: `y_j = requant(bias_j + sum (x_i - za) * (w_t -
/// zw))` over output `j`'s taps `(i, t)` ([`QLayer::taps`],
/// [`crate::requant::requant`]).
#[derive(Clone, Debug, PartialEq)]
pub struct QLayer {
    /// The weights: `n` rows of `k` (row `j` for output `j`) for a dense
    /// layer, the kernel `[c_out, c_in, kernel..]` for a convolution.
    pub w: Vec<i32>,
    /// The output count.
    pub n: usize,
    /// The input count.
    pub k: usize,
    /// The int32 bias, one per output (a convolution's channel bias for
    /// each of its pixels; 0 when there is none).
    pub bias: Vec<i32>,
    /// The input zero point.
    pub za: i32,
    /// The weight zero point.
    pub zw: i32,
    /// The output zero point.
    pub zy: i32,
    /// The requantization scale, `(s_a * s_w) / s_y` in `f32`, the order
    /// ONNX Runtime's `QGemm` and `QLinearMatMul` compute it in; finite
    /// and positive.
    pub s_f32: f32,
    /// A `Relu` before the output `QuantizeLinear`.
    pub relu: bool,
    /// The convolution window; `None` for a dense layer.
    pub conv: Option<Window>,
}

/// One stage of the chain.
#[derive(Clone, Debug, PartialEq)]
pub enum Stage {
    /// A requantizing integer layer.
    Layer(QLayer),
    /// A MaxPool on the int8 value, with one scale and zero point.
    MaxPool(Window),
    /// An `AveragePool` or `GlobalAveragePool`.
    AvgPool(AvgPool),
    /// A residual `Add` of two values.
    Add(QAdd),
}

impl Stage {
    /// The values the stage reads (from each input of an `Add`).
    pub fn inputs(&self) -> usize {
        match self {
            Stage::Layer(l) => l.k,
            Stage::MaxPool(w) => w.inputs(),
            Stage::AvgPool(p) => p.window.inputs(),
            Stage::Add(a) => a.n,
        }
    }

    /// The values the stage gives.
    pub fn outputs(&self) -> usize {
        match self {
            Stage::Layer(l) => l.n,
            Stage::MaxPool(w) => w.outputs(),
            Stage::AvgPool(p) => p.window.outputs(),
            Stage::Add(a) => a.n,
        }
    }
}

/// The matched chain.
#[derive(Clone, Debug, PartialEq)]
pub struct Net {
    /// The head `QuantizeLinear`.
    pub input: QParams,
    /// The stages, in order.
    pub stages: Vec<Stage>,
    /// The tail `DequantizeLinear`.
    pub output: QParams,
}

/// The quantized value after a step, and its params.
type Quantized<'g> = (&'g str, QParams);

/// A layer's weights (`(w, n, k)`) and their params, its bias and its
/// convolution window.
struct Parts {
    rows: Rows,
    w: QParams,
    bias: Vec<i32>,
    conv: Option<Window>,
}

/// Match `m`'s graph.
pub fn lower(m: &Model) -> Result<Net, ImportError> {
    let opset = m
        .opsets
        .iter()
        .find(|(d, _)| d.is_empty() || d == "ai.onnx")
        .map_or(0, |o| o.1);
    if opset < 13 {
        return Err(ImportError::Opset(opset));
    }
    let g = &m.graph;
    nodes(g)?;
    let mut mt = Matcher::new(g);
    if let Some(over) = g
        .inputs
        .iter()
        .find(|i| mt.inits.contains_key(i.name.as_str()))
    {
        return refuse(format!(
            "graph input {:?} also names an initializer (overridable weights are not supported)",
            over.name
        ));
    }
    let ([x], [out]) = (g.inputs.as_slice(), g.outputs.as_slice()) else {
        let (i, o) = (g.inputs.len(), g.outputs.len());
        return refuse(format!("{i} inputs and {o} outputs, not one of each"));
    };
    let mut flow = Flow::input(x)?;
    let head = mt.sole(&x.name)?;
    if head.op != "QuantizeLinear" {
        return refuse(format!(
            "the input {:?} is read by {}, not QuantizeLinear",
            x.name,
            label(head)
        ));
    }
    let input = mt.qdq(head)?;
    let mut cur: Quantized<'_> = (output(head)?, input);
    let mut stages: Vec<Stage> = Vec::new();
    let mut skips = Skips::default();
    let output = loop {
        skips.scan(&mut mt, cur.0, (stages.len(), cur.1), &flow.dims)?;
        let n = mt.sole(cur.0)?;
        match n.op.as_str() {
            op if VIEWS.contains(&op) => {
                view(&mt, n, &mut flow)?;
                cur.0 = output(n)?;
            }
            "MaxPool" => {
                stages.push(Stage::MaxPool(window(n, Reader::MaxPool, &mut flow)?));
                cur.0 = output(n)?;
            }
            "QLinearMatMul" | "QLinearConv" => {
                let q = |i| mt.qdq_at(n, i);
                let (a, w, y) = (q(1)?, q(4)?, q(6)?);
                if a != cur.1 {
                    return refuse(format!(
                        "{} input params differ from its producer's",
                        label(n)
                    ));
                }
                let t = int8(mt.init(mt.arg(n, 3)?)?)?;
                let p = match n.op == "QLinearConv" {
                    true => {
                        let b = match n.inputs.get(8).filter(|s| !s.is_empty()) {
                            Some(b) => Some(mt.init(b)?.clone()),
                            None => None,
                        };
                        conv_parts(n, t, w, b, &mut flow)?
                    }
                    false => {
                        let rows = weights(t, false)?;
                        flow.layer(&label(n), rows.2, rows.1)?;
                        let bias = vec![0; rows.1];
                        Parts {
                            rows,
                            w,
                            bias,
                            conv: None,
                        }
                    }
                };
                stages.push(Stage::Layer(layer(n, p, a, y, false)?));
                cur = (output(n)?, y);
            }
            "DequantizeLinear" => {
                if mt.qdq(n)? != cur.1 {
                    return refuse(format!(
                        "{} params differ from its QuantizeLinear's",
                        label(n)
                    ));
                }
                let f = output(n)?;
                if f == out.name.as_str() && mt.live(f).is_empty() {
                    break cur.1;
                }
                let next = mt.sole(f)?;
                let (l, q) = match next.op == "Add" {
                    true => {
                        let at = (f, stages.len(), cur.1);
                        let (t, q) = residual::add(&mut mt, &skips, next, at, &flow.dims)?;
                        let y = t.y;
                        (Some(Stage::Add(t)), (output(q)?, y))
                    }
                    false => float_side(&mut mt, next, cur.1, &mut flow)?,
                };
                stages.extend(l);
                cur = q;
            }
            _ => return refuse(format!("{} is not on a QDQ chain", label(n))),
        }
    };
    flow.output(out)?;
    if let Some(i) = mt.used.iter().position(|u| !u) {
        return refuse(format!(
            "{} is not on the matched chain",
            label(&g.nodes[i])
        ));
    }
    match stages.is_empty() {
        true => refuse("no layer".to_string()),
        false => Ok(Net {
            input,
            stages,
            output,
        }),
    }
}

/// A convolution's parts: its int8 kernel `t` (params `w`), its int32
/// bias `b` (one per output channel) and its window, the flow advanced.
fn conv_parts(
    n: &Node,
    t: &Tensor,
    w: QParams,
    b: Option<Tensor>,
    flow: &mut Flow,
) -> Result<Parts, ImportError> {
    let (kw, win) = kernel(n, t, flow)?;
    let bias = match b {
        Some(b) => per_output(&bias(&b, win.c_out)?, &win),
        None => vec![0; win.outputs()],
    };
    Ok(Parts {
        rows: (kw, win.outputs(), win.inputs()),
        w,
        bias,
        conv: Some(win),
    })
}

/// The layer `n` (its weights and bias `p`) between the input params `a`
/// and the output params `y`.
fn layer(n: &Node, p: Parts, a: QParams, y: QParams, relu: bool) -> Result<QLayer, ImportError> {
    let (w, nn, k) = p.rows;
    let s_f32 = (a.scale * p.w.scale) / y.scale;
    if !(s_f32.is_finite() && s_f32 > 0.0) {
        return refuse(format!(
            "{}: requantization scale {s_f32} is not finite and positive",
            label(n)
        ));
    }
    Ok(QLayer {
        w,
        n: nn,
        k,
        bias: p.bias,
        za: a.zero,
        zw: p.w.zero,
        zy: y.zero,
        s_f32,
        relu,
        conv: p.conv,
    })
}

/// The float side after an activation `DequantizeLinear` with params `a`,
/// from the node `n` reading its output to the next `QuantizeLinear`: a
/// layer, a pool, or a pass-through (`None`); and the quantized value after
/// it.
fn float_side<'g>(
    mt: &mut Matcher<'g>,
    n: &'g Node,
    a: QParams,
    flow: &mut Flow,
) -> Result<(Option<Stage>, Quantized<'g>), ImportError> {
    let (mut v, p) = match n.op.as_str() {
        op if VIEWS.contains(&op) || op.ends_with("Pool") => {
            let (max, avg) = match op {
                "MaxPool" => (Some(window(n, Reader::MaxPool, flow)?), None),
                "AveragePool" | "GlobalAveragePool" => (None, Some(pool::read(n, flow)?)),
                _ => {
                    view(mt, n, flow)?;
                    (None, None)
                }
            };
            let q = mt.sole(output(n)?)?;
            if q.op != "QuantizeLinear" {
                return refuse(format!("{} does not end in QuantizeLinear", label(n)));
            }
            let y = mt.qdq(q)?;
            let stage = match (max, avg) {
                (Some(w), _) => same_params(n, a, y).map(|_| Stage::MaxPool(w))?,
                (_, Some(r)) => Stage::AvgPool(AvgPool::new(r, a, y)?),
                _ if y != a => {
                    return refuse(format!(
                        "{} is not wrapped by one scale and zero point",
                        label(n)
                    ));
                }
                _ => return Ok((None, (output(q)?, a))),
            };
            return Ok((Some(stage), (output(q)?, y)));
        }
        "Gemm" => {
            let has_bias = n.inputs.get(2).is_some_and(|s| !s.is_empty());
            for at in &n.attrs {
                let ok = match at.name.as_str() {
                    "alpha" => at.f == Some(1.0),
                    "beta" => {
                        has_bias && at.f == Some(1.0)
                            || !has_bias && at.f.is_some_and(f32::is_finite)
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
            let b = optional_bias(mt, n, 2, a, w.1)?;
            (
                output(n)?,
                dense(n, weights(&w.0, tb)?, (w.1, w.2), b, flow)?,
            )
        }
        "MatMul" => {
            let w = mt.constant(mt.arg(n, 1)?, INT8)?;
            let rows = weights(&w.0, false)?;
            let mut out = output(n)?;
            let mut b = None;
            let next = mt
                .users
                .get(out)
                .and_then(|u| u.first())
                .map(|i| &mt.g.nodes[*i]);
            if next.is_some_and(|add| add.op == "Add") {
                let add = mt.sole(out)?;
                let other = add
                    .inputs
                    .iter()
                    .find(|s| s.as_str() != out)
                    .cloned()
                    .unwrap_or_default();
                b = Some(checked_bias(mt.constant(&other, INT32)?, a, w.1)?);
                out = output(add)?;
            }
            (out, dense(n, rows, (w.1, w.2), b, flow)?)
        }
        "Conv" => {
            let w = mt.constant(mt.arg(n, 1)?, INT8)?;
            let b = optional_bias(mt, n, 2, a, w.1)?;
            let q = QParams {
                scale: w.1,
                zero: w.2,
            };
            (output(n)?, conv_parts(n, &w.0, q, b, flow)?)
        }
        _ => {
            return refuse(format!(
                "{} is not Gemm, MatMul, Conv, a pool, a residual Add or a layout op",
                label(n)
            ));
        }
    };
    let mut relu = false;
    let mut q = mt.sole(v)?;
    if q.op == "Relu" {
        relu = true;
        v = output(q)?;
        q = mt.sole(v)?;
    }
    if q.op != "QuantizeLinear" {
        return refuse(format!("{} does not end in QuantizeLinear", label(n)));
    }
    let y = mt.qdq(q)?;
    if relu && y.zero != QMIN {
        // ORT fuses a Relu away only into a zero point of -128; else it
        // runs the layer in float (FusedGemm, FusedConv), which no golden
        // fixes
        return refuse(format!(
            "{}: a Relu before zero point {}, not -128",
            label(n),
            y.zero
        ));
    }
    let l = layer(n, p, a, y, relu)?;
    Ok((Some(Stage::Layer(l)), (output(q)?, y)))
}

/// A dense layer's parts: its rows, weight params and bias, checked
/// against the flow.
fn dense(
    n: &Node,
    rows: Rows,
    (scale, zero): (f32, i32),
    b: Option<Tensor>,
    flow: &mut Flow,
) -> Result<Parts, ImportError> {
    flow.layer(&label(n), rows.2, rows.1)?;
    let bias = match b {
        Some(t) => bias_dense(&t, rows.1)?,
        None => vec![0; rows.1],
    };
    Ok(Parts {
        rows,
        w: QParams { scale, zero },
        bias,
        conv: None,
    })
}

/// The `DequantizeLinear`'d int32 bias at input `i` of `n`, when given.
fn optional_bias(
    mt: &mut Matcher<'_>,
    n: &Node,
    i: usize,
    a: QParams,
    sw: f32,
) -> Result<Option<Tensor>, ImportError> {
    match n.inputs.get(i).filter(|s| !s.is_empty()) {
        Some(b) => Ok(Some(checked_bias(mt.constant(b, INT32)?, a, sw)?)),
        None => Ok(None),
    }
}

/// A bias `DequantizeLinear`: refused unless its scale is exactly
/// `f32(s_a * s_w)` and its zero point 0.
fn checked_bias((t, s, z): (Tensor, f32, i32), a: QParams, sw: f32) -> Result<Tensor, ImportError> {
    match z == 0 && s.to_bits() == (a.scale * sw).to_bits() {
        true => Ok(t),
        false => refuse(format!(
            "bias {:?} is not scale s_a * s_w with zero point 0",
            t.name
        )),
    }
}
