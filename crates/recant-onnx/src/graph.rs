//! The QDQ graph matcher: an ONNX graph of the `ai.onnx` domain to a chain
//! of integer layers ([`QLayer`]), or a refusal that names what does not
//! match.
//!
//! The chain is the one `onnxruntime.quantization.quantize_static` writes
//! in QDQ format, per tensor, and the one ONNX Runtime fuses into its
//! integer kernels (`QGemm`, `QLinearMatMul`):
//!
//! - a head `QuantizeLinear` on the one graph input;
//! - layers, each `DequantizeLinear` of the activation, then `Gemm` or
//!   `MatMul` (+ `Add`) with a `DequantizeLinear`'d int8 weight and int32
//!   bias (bias scale exactly `f32(s_a * s_w)`, zero point 0), an optional
//!   `Relu` (only before a zero point of -128, which ORT fuses it into), and
//!   a `QuantizeLinear`; or one `QLinearMatMul`;
//! - `Flatten` and `Reshape` to `[1, w]` pass through, on either side of a
//!   `DequantizeLinear` (a `DQ -> Reshape -> Q` pair must keep its scale
//!   and zero point);
//! - a tail `DequantizeLinear` whose output is the one graph output.
//!
//! Every activation is int8 with one scale and zero point; every weight is
//! int8 with one scale; every requantization scale is finite and positive.
//! Every node of the graph must be on the chain. The node, value and shape
//! rules are the private `wellformed` module's; the reading of each node's params is
//! the private `qparams` module's.

use crate::ImportError;
use crate::proto::{Model, Node};
use crate::qparams::{Matcher, Rows, attr, bias, int8, label, output, refuse, weights};
use crate::requant::QMIN;
use crate::tensor::{INT8, INT32};
use crate::wellformed::{Flow, nodes};

/// A per-tensor quantization: real value = `scale * (q - zero)`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct QParams {
    /// The scale.
    pub scale: f32,
    /// The zero point.
    pub zero: i32,
}

/// One integer layer: `y_j = requant(bias_j + sum_i (x_i - za) * (w_ji -
/// zw))` ([`crate::requant::requant`]).
#[derive(Clone, Debug, PartialEq)]
pub struct QLayer {
    /// The weights, `n` rows of `k`, row `j` for output `j`.
    pub w: Vec<i32>,
    /// The output count.
    pub n: usize,
    /// The input count.
    pub k: usize,
    /// The int32 bias, one per output (0 for `QLinearMatMul`).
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
}

/// The matched chain.
#[derive(Clone, Debug, PartialEq)]
pub struct Net {
    /// The head `QuantizeLinear`.
    pub input: QParams,
    /// The layers, in order.
    pub layers: Vec<QLayer>,
    /// The tail `DequantizeLinear`.
    pub output: QParams,
}

/// The quantized value after a step, and its params.
type Quantized<'g> = (&'g str, QParams);

/// A layer's weights and their params, and its bias.
struct Parts {
    rows: Rows,
    w: QParams,
    bias: Vec<i32>,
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
    let inputs: Vec<_> = g
        .inputs
        .iter()
        .filter(|i| !mt.inits.contains_key(i.name.as_str()))
        .collect();
    let (&[x], [out]) = (inputs.as_slice(), g.outputs.as_slice()) else {
        let (i, o) = (inputs.len(), g.outputs.len());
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
    let mut layers: Vec<QLayer> = Vec::new();
    let output = loop {
        let n = mt.sole(cur.0)?;
        match n.op.as_str() {
            "Flatten" | "Reshape" => cur.0 = pass(&mt, n, &mut flow)?,
            "QLinearMatMul" => {
                let q = |i| mt.qdq_at(n, i);
                let (a, w, y) = (q(1)?, q(4)?, q(6)?);
                if a != cur.1 {
                    return refuse(format!(
                        "{} input params differ from its producer's",
                        label(n)
                    ));
                }
                let rows = weights(int8(mt.init(mt.arg(n, 3)?)?)?, false)?;
                let bias = vec![0; rows.1];
                layers.push(layer(n, Parts { rows, w, bias }, a, y, false, &mut flow)?);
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
                if f == out.name.as_str() && !mt.users.contains_key(f) {
                    break cur.1;
                }
                let (l, q) = float_side(&mut mt, f, cur.1, &mut flow)?;
                layers.extend(l);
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
    match layers.is_empty() {
        true => refuse("no layer".to_string()),
        false => Ok(Net {
            input,
            layers,
            output,
        }),
    }
}

/// A `Flatten` (axis 1) or a `Reshape` to `[1, w]`: its output.
fn pass<'g>(mt: &Matcher<'g>, n: &'g Node, flow: &mut Flow) -> Result<&'g str, ImportError> {
    match n.op.as_str() {
        "Flatten" => {
            if let Some(a) = n
                .attrs
                .iter()
                .find(|a| a.name == "axis" && a.i.unwrap_or(1) != 1)
            {
                return Err(attr(n, &a.name, "only axis 1 keeps one row"));
            }
            flow.flatten();
        }
        _ => flow.reshape(mt.init(mt.arg(n, 1)?)?)?,
    }
    output(n)
}

/// The layer `n` (its weights and bias `p`) between the input params `a`
/// and the output params `y`, checked against the flow.
fn layer(
    n: &Node,
    p: Parts,
    a: QParams,
    y: QParams,
    relu: bool,
    flow: &mut Flow,
) -> Result<QLayer, ImportError> {
    let (w, nn, k) = p.rows;
    flow.layer(&label(n), k, nn)?;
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
    })
}

/// The float side after an activation `DequantizeLinear` with params `a`,
/// from its output `f` to the next `QuantizeLinear`: a layer, or a
/// pass-through (`None`); and the quantized value after it.
fn float_side<'g>(
    mt: &mut Matcher<'g>,
    f: &'g str,
    a: QParams,
    flow: &mut Flow,
) -> Result<(Option<QLayer>, Quantized<'g>), ImportError> {
    let n = mt.sole(f)?;
    let (mut v, w, b) = match n.op.as_str() {
        "Flatten" | "Reshape" => {
            let q = mt.sole(pass(mt, n, flow)?)?;
            if q.op != "QuantizeLinear" || mt.qdq(q)? != a {
                return refuse(format!(
                    "{} is not wrapped by one scale and zero point",
                    label(n)
                ));
            }
            return Ok((None, (output(q)?, a)));
        }
        "Gemm" => {
            for at in &n.attrs {
                let ok = match at.name.as_str() {
                    "alpha" | "beta" => at.f == Some(1.0),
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
            let rows = weights(&w.0, tb)?;
            let b = match n.inputs.get(2).filter(|s| !s.is_empty()) {
                Some(b) => Some(mt.constant(b, INT32)?),
                None => None,
            };
            (output(n)?, (rows, w.1, w.2), b)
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
                b = Some(mt.constant(&other, INT32)?);
                out = output(add)?;
            }
            (out, (rows, w.1, w.2), b)
        }
        _ => {
            return refuse(format!(
                "{} is not Gemm, MatMul, Flatten or Reshape",
                label(n)
            ));
        }
    };
    let (rows, sw, zw) = w;
    let bias = match b {
        None => vec![0; rows.1],
        Some((t, s, z)) => {
            if z != 0 || s.to_bits() != (a.scale * sw).to_bits() {
                return refuse(format!(
                    "bias {:?} is not scale s_a * s_w with zero point 0",
                    t.name
                ));
            }
            bias(&t, rows.1)?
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
        // runs the layer in float (FusedGemm), which no golden fixes
        return refuse(format!(
            "{}: a Relu before zero point {}, not -128",
            label(n),
            y.zero
        ));
    }
    let w = QParams {
        scale: sw,
        zero: zw,
    };
    let l = layer(n, Parts { rows, w, bias }, a, y, relu, flow)?;
    Ok((Some(l), (output(q)?, y)))
}
