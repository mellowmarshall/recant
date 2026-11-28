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
//! - `Flatten` and `Reshape` to a 2-D shape pass through, on either side
//!   of a `DequantizeLinear` (a `DQ -> Reshape -> Q` pair must keep its
//!   scale and zero point);
//! - a tail `DequantizeLinear` whose output is the one graph output.
//!
//! Every activation is int8 with one scale and zero point; every weight is
//! int8 with one scale. Every node of the graph must be on the chain.

use crate::ImportError;
use crate::proto::{Graph, INT8, INT32, INT64, Model, Node, Tensor};
use crate::requant::QMIN;
use std::collections::HashMap;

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
    /// ONNX Runtime's `QGemm` and `QLinearMatMul` compute it in.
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

/// The ops the matcher knows.
const OPS: &[&str] = &[
    "QuantizeLinear",
    "DequantizeLinear",
    "Gemm",
    "MatMul",
    "Add",
    "Relu",
    "Flatten",
    "Reshape",
    "QLinearMatMul",
];

fn label(n: &Node) -> String {
    match n.name.is_empty() {
        true => format!("{}({})", n.op, n.outputs.first().map_or("", String::as_str)),
        false => n.name.clone(),
    }
}

/// A node's first output.
fn output(n: &Node) -> Result<&str, ImportError> {
    match n.outputs.first().filter(|o| !o.is_empty()) {
        Some(o) => Ok(o),
        None => refuse(format!("{} has no output", label(n))),
    }
}

fn refuse<T>(why: String) -> Result<T, ImportError> {
    Err(ImportError::Graph(why))
}

struct Matcher<'g> {
    g: &'g Graph,
    inits: HashMap<&'g str, &'g Tensor>,
    users: HashMap<&'g str, Vec<usize>>,
    used: Vec<bool>,
}

impl<'g> Matcher<'g> {
    fn init(&self, name: &str) -> Result<&'g Tensor, ImportError> {
        match self.inits.get(name) {
            Some(t) => Ok(t),
            None => refuse(format!("{name:?} is not an initializer")),
        }
    }

    /// The one node reading `value`, marked used.
    fn sole(&mut self, value: &str) -> Result<&'g Node, ImportError> {
        match self.users.get(value).map(Vec::as_slice) {
            Some(&[i]) if !self.used[i] => {
                self.used[i] = true;
                Ok(&self.g.nodes[i])
            }
            Some(us) if us.len() > 1 => refuse(format!("{value:?} has {} readers", us.len())),
            _ => refuse(format!("nothing reads {value:?}")),
        }
    }

    fn arg(&self, n: &'g Node, i: usize) -> Result<&'g str, ImportError> {
        match n.inputs.get(i).filter(|s| !s.is_empty()) {
            Some(s) => Ok(s),
            None => refuse(format!("{} has no input {i}", label(n))),
        }
    }

    fn scale(&self, name: &str) -> Result<f32, ImportError> {
        let t = self.init(name)?;
        match t.floats()?.as_slice() {
            [s] if s.is_finite() && *s > 0.0 => Ok(*s),
            [_] => refuse(format!("scale {name:?} is not finite and positive")),
            v => Err(ImportError::PerChannel {
                tensor: name.to_string(),
                len: v.len(),
            }),
        }
    }

    /// A zero point of type `dtype`: one element, or 0 when absent.
    fn zero(&self, n: &'g Node, i: usize, dtype: i32) -> Result<i32, ImportError> {
        let Some(name) = n.inputs.get(i).filter(|s| !s.is_empty()) else {
            return match dtype == INT8 || dtype == INT32 {
                true if n.op == "DequantizeLinear" => Ok(0),
                _ => Err(ImportError::Dtype {
                    tensor: format!("{}.zero_point", label(n)),
                    dtype: crate::proto::UINT8,
                }),
            };
        };
        let t = self.init(name)?;
        if t.dtype != dtype {
            return Err(ImportError::Dtype {
                tensor: name.clone(),
                dtype: t.dtype,
            });
        }
        match t.ints()?.as_slice() {
            [z] => Ok(*z as i32),
            v => Err(ImportError::PerChannel {
                tensor: name.clone(),
                len: v.len(),
            }),
        }
    }

    /// A `QuantizeLinear` or `DequantizeLinear`'s int8 per-tensor params.
    fn qdq(&self, n: &'g Node) -> Result<QParams, ImportError> {
        for a in &n.attrs {
            let ok = match a.name.as_str() {
                "axis" | "saturate" => true,
                "block_size" => a.i.unwrap_or(0) == 0,
                "output_dtype" => matches!(a.i.unwrap_or(0), 0 | 3),
                _ => false,
            };
            if !ok {
                return Err(attr(n, &a.name, "not a per-tensor int8 quantization"));
            }
        }
        Ok(QParams {
            scale: self.scale(self.arg(n, 1)?)?,
            zero: self.zero(n, 2, INT8)?,
        })
    }

    /// A `DequantizeLinear` of an initializer: its integer values, dims,
    /// scale and zero point; `dtype` is the type it must have.
    fn constant(&mut self, value: &str, dtype: i32) -> Result<(Tensor, f32, i32), ImportError> {
        let i = self
            .g
            .nodes
            .iter()
            .position(|n| n.outputs.first().is_some_and(|o| o == value));
        let Some(i) = i.filter(|i| self.g.nodes[*i].op == "DequantizeLinear") else {
            return refuse(format!(
                "{value:?} is not a DequantizeLinear of an initializer"
            ));
        };
        let n = &self.g.nodes[i];
        self.used[i] = true;
        let t = self.init(self.arg(n, 0)?)?;
        if t.dtype != dtype {
            return Err(ImportError::Dtype {
                tensor: t.name.clone(),
                dtype: t.dtype,
            });
        }
        let scale = self.scale(self.arg(n, 1)?)?;
        let zero = self.zero(n, 2, dtype)?;
        Ok((t.clone(), scale, zero))
    }
}

fn attr(n: &Node, attribute: &str, why: &'static str) -> ImportError {
    ImportError::Attribute {
        node: label(n),
        attribute: attribute.to_string(),
        why,
    }
}

/// Read a 2-D weight as `n` rows of `k`; `nk` says the tensor is `[n, k]`
/// (else `[k, n]`).
fn weights(t: &Tensor, nk: bool) -> Result<Rows, ImportError> {
    let (r, c) = match t.dims.as_slice() {
        [r, c] if *r > 0 && *c > 0 => (*r as usize, *c as usize),
        _ => {
            return Err(ImportError::Shape {
                tensor: t.name.clone(),
                dims: t.dims.clone(),
            });
        }
    };
    let v = t.ints()?;
    let (n, k) = if nk { (r, c) } else { (c, r) };
    let at = |j: usize, i: usize| if nk { v[j * c + i] } else { v[i * c + j] };
    let w = (0..n)
        .flat_map(|j| (0..k).map(move |i| at(j, i) as i32))
        .collect();
    Ok((w, n, k))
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
    for n in &g.nodes {
        if !(n.domain.is_empty() || n.domain == "ai.onnx") {
            return Err(ImportError::Domain {
                node: label(n),
                domain: n.domain.clone(),
            });
        }
        if !OPS.contains(&n.op.as_str()) {
            return Err(ImportError::Op {
                node: label(n),
                op: n.op.clone(),
            });
        }
    }
    let mut mt = Matcher {
        g,
        inits: g
            .initializers
            .iter()
            .map(|t| (t.name.as_str(), t))
            .collect(),
        users: HashMap::new(),
        used: vec![false; g.nodes.len()],
    };
    for (i, n) in g.nodes.iter().enumerate() {
        for v in n.inputs.iter().filter(|v| !v.is_empty()) {
            mt.users.entry(v.as_str()).or_default().push(i);
        }
    }
    let inputs: Vec<&String> = g
        .inputs
        .iter()
        .filter(|i| !mt.inits.contains_key(i.as_str()))
        .collect();
    let (&[x], [out]) = (inputs.as_slice(), g.outputs.as_slice()) else {
        return refuse(format!(
            "{} inputs and {} outputs, not one of each",
            inputs.len(),
            g.outputs.len()
        ));
    };
    let head = mt.sole(x)?;
    if head.op != "QuantizeLinear" {
        return refuse(format!(
            "the input {x:?} is read by {}, not QuantizeLinear",
            label(head)
        ));
    }
    let input = mt.qdq(head)?;
    let mut cur: Quantized<'_> = (output(head)?, input);
    let mut layers: Vec<QLayer> = Vec::new();
    let output = loop {
        let n = mt.sole(cur.0)?;
        match n.op.as_str() {
            "Flatten" | "Reshape" => cur.0 = pass(&mt, n)?,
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
                layers.push(layer(rows, bias, a, w, y, false));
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
                if f == out.as_str() && !mt.users.contains_key(f) {
                    break cur.1;
                }
                let (l, q) = mt.float_layer(f, cur.1)?;
                if let Some(l) = l {
                    layers.push(l);
                }
                cur = q;
            }
            _ => return refuse(format!("{} is not on a QDQ chain", label(n))),
        }
    };
    for w in layers.windows(2) {
        if w[0].n != w[1].k {
            return refuse(format!(
                "a layer gives {} values to one that takes {}",
                w[0].n, w[1].k
            ));
        }
    }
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

fn int8(t: &Tensor) -> Result<&Tensor, ImportError> {
    match t.dtype == INT8 {
        true => Ok(t),
        false => Err(ImportError::Dtype {
            tensor: t.name.clone(),
            dtype: t.dtype,
        }),
    }
}

/// A `Flatten` (axis 1) or `Reshape` to a 2-D shape: its output.
fn pass<'g>(mt: &Matcher<'g>, n: &'g Node) -> Result<&'g str, ImportError> {
    match n.op.as_str() {
        "Flatten" => {
            if let Some(a) = n
                .attrs
                .iter()
                .find(|a| a.name == "axis" && a.i.unwrap_or(1) != 1)
            {
                return Err(attr(n, &a.name, "only axis 1 keeps one row"));
            }
        }
        _ => {
            let t = mt.init(mt.arg(n, 1)?)?;
            let dims = match t.dtype == INT64 {
                true => t.ints()?,
                false => vec![],
            };
            if dims.len() != 2 {
                return Err(ImportError::Shape {
                    tensor: t.name.clone(),
                    dims,
                });
            }
        }
    }
    output(n)
}

/// Weights as `n` rows of `k`: `(w, n, k)`.
type Rows = (Vec<i32>, usize, usize);

/// The quantized value after a step, and its params.
type Quantized<'g> = (&'g str, QParams);

fn layer(
    (w, n, k): Rows,
    bias: Vec<i32>,
    a: QParams,
    wq: QParams,
    y: QParams,
    relu: bool,
) -> QLayer {
    QLayer {
        w,
        n,
        k,
        bias,
        za: a.zero,
        zw: wq.zero,
        zy: y.zero,
        s_f32: (a.scale * wq.scale) / y.scale,
        relu,
    }
}

impl<'g> Matcher<'g> {
    /// `QLinearMatMul`'s params at inputs `i` (scale) and `i + 1` (zero
    /// point).
    fn qdq_at(&self, n: &'g Node, i: usize) -> Result<QParams, ImportError> {
        Ok(QParams {
            scale: self.scale(self.arg(n, i)?)?,
            zero: self.zero(n, i + 1, INT8)?,
        })
    }

    /// The float side after an activation `DequantizeLinear` with params
    /// `a`, from its output `f` to the next `QuantizeLinear`: a layer, or
    /// a pass-through (`None`); and the quantized value after it.
    fn float_layer(
        &mut self,
        f: &'g str,
        a: QParams,
    ) -> Result<(Option<QLayer>, Quantized<'g>), ImportError> {
        let n = self.sole(f)?;
        let (mut v, w, bias) = match n.op.as_str() {
            "Flatten" | "Reshape" => {
                let q = self.sole(pass(self, n)?)?;
                if q.op != "QuantizeLinear" || self.qdq(q)? != a {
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
                let w = self.constant(self.arg(n, 1)?, INT8)?;
                let wts = weights(&w.0, tb)?;
                let bias = match n.inputs.get(2).filter(|s| !s.is_empty()) {
                    Some(b) => Some(self.constant(b, INT32)?),
                    None => None,
                };
                (output(n)?, (wts, w.1, w.2), bias)
            }
            "MatMul" => {
                let w = self.constant(self.arg(n, 1)?, INT8)?;
                let wts = weights(&w.0, false)?;
                let mut out = output(n)?;
                let mut bias = None;
                if let Some(add) = self
                    .users
                    .get(out)
                    .and_then(|u| u.first())
                    .map(|i| &self.g.nodes[*i])
                    && add.op == "Add"
                {
                    let add = self.sole(out)?;
                    let other = add
                        .inputs
                        .iter()
                        .find(|s| s.as_str() != out)
                        .cloned()
                        .unwrap_or_default();
                    bias = Some(self.constant(&other, INT32)?);
                    out = output(add)?;
                }
                (out, (wts, w.1, w.2), bias)
            }
            _ => {
                return refuse(format!(
                    "{} is not Gemm, MatMul, Flatten or Reshape",
                    label(n)
                ));
            }
        };
        let (rows, sw, zw) = w;
        let nn = rows.1;
        let bias = match bias {
            None => vec![0; nn],
            Some((t, s, z)) => {
                if t.dims != [nn as i64] {
                    return Err(ImportError::Shape {
                        tensor: t.name.clone(),
                        dims: t.dims.clone(),
                    });
                }
                if z != 0 || s.to_bits() != (a.scale * sw).to_bits() {
                    return refuse(format!(
                        "bias {:?} is not scale s_a * s_w with zero point 0",
                        t.name
                    ));
                }
                t.ints()?.into_iter().map(|b| b as i32).collect()
            }
        };
        let mut relu = false;
        let mut q = self.sole(v)?;
        if q.op == "Relu" {
            relu = true;
            v = output(q)?;
            q = self.sole(v)?;
        }
        if q.op != "QuantizeLinear" {
            return refuse(format!("{} does not end in QuantizeLinear", label(n)));
        }
        let y = self.qdq(q)?;
        if relu && y.zero != QMIN {
            // ORT fuses a Relu away only into a zero point of -128; else it
            // runs the layer in float (FusedGemm), which no golden fixes
            return refuse(format!(
                "{}: a Relu before zero point {}, not -128",
                label(n),
                y.zero
            ));
        }
        let wq = QParams {
            scale: sw,
            zero: zw,
        };
        Ok((Some(layer(rows, bias, a, wq, y, relu)), (output(q)?, y)))
    }
}
