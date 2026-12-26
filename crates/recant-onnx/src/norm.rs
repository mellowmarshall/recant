//! Integer RMS and layer normalization on the final feature axis.
//!
//! With centered input z and width d, LayerNorm uses d*z - sum(z)
//! and d*sum(z²) - sum(z)². RMSNorm omits both sum(z) terms. Scaling
//! the numerator by p = floor(128/d) and the variance by p² retains
//! fractional precision before the integer square root. The reciprocal
//! is truncated in Q24. Affine gains and offsets enter the QDQ step tables.
//! For root r >= 1 the scaled numerator is bounded by sqrt(d)*(r+1),
//! so its product with the reciprocal is below 23 * 2^24 for d <= 128.

use crate::ImportError;
use crate::attention::MAX_ATTN_SEQ;
use crate::emit::{Layout, Rom};
use crate::graph::QParams;
use crate::parse_attention_qdq::{
    ValKind, check_all_used, check_q_match, enter_input, exit_output, require_int8,
};
use crate::parse_multi_head::read;
use crate::proto::{Model, Node};
use crate::qparams::{Matcher, attr, output, refuse};
use crate::requant::quantize;
use crate::wellformed::{OpSpec, check_nodes, check_opset, value_shape};

pub(crate) const OPS: &[OpSpec] = &[
    ("RMSNormalization", 2, 2, 1, 1),
    ("LayerNormalization", 2, 3, 1, 1),
    ("RMSNorm", 1, 2, 1, 1),
    ("LayerNorm", 1, 3, 1, 1),
];

/// Reduction used by a normalization layer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Root mean square without subtracting the mean.
    Rms,
    /// Centered population variance.
    Layer,
}

/// Per-token normalization with affine parameters in real units.
#[derive(Clone, Debug, PartialEq)]
pub struct Norm {
    /// Reduction rule.
    pub kind: Kind,
    /// Number of rows.
    pub tokens: usize,
    /// One gain per feature.
    pub gain: Vec<f32>,
    /// One offset per feature.
    pub bias: Vec<f32>,
    /// Nonnegative variance regularizer in real units.
    pub epsilon: f32,
    /// Input byte encoding.
    pub input: QParams,
    /// Output byte encoding.
    pub output: QParams,
}

/// Verified program retaining the source tensor alongside its result.
#[derive(Clone, Debug, PartialEq)]
pub struct NormProgram {
    /// Recant source.
    pub source: String,
    /// Affine quantization tables.
    pub rom: Rom,
    /// Input, output and temporary locations.
    pub layout: Layout,
    /// Matched layer.
    pub norm: Norm,
}

impl Norm {
    pub(crate) fn validate(&self) -> Result<(), ImportError> {
        let d = self.gain.len();
        if !(1..=128).contains(&d)
            || self.bias.len() != d
            || !(1..=MAX_ATTN_SEQ).contains(&self.tokens)
            || self.gain.iter().chain(&self.bias).any(|v| !v.is_finite())
            || !self.epsilon.is_finite()
            || self.epsilon < 0.0
            || [self.input, self.output]
                .iter()
                .any(|q| !q.scale.is_finite() || q.scale <= 0.0 || i8::try_from(q.zero).is_err())
        {
            return refuse("invalid normalization parameters or shape".into());
        }
        let scaled = (self.precision() * d as i32) as i64;
        let hi = (scaled * 255).pow(2).saturating_add(self.floor());
        if hi > i64::from(i32::MAX) {
            return Err(ImportError::Range {
                layer: 0,
                lo: 0,
                hi,
            });
        }
        Ok(())
    }

    pub(crate) fn precision(&self) -> i32 {
        128 / self.gain.len() as i32
    }

    pub(crate) fn floor(&self) -> i64 {
        let units =
            f64::from(self.precision()) * self.gain.len() as f64 / f64::from(self.input.scale);
        (f64::from(self.epsilon) * units * units).ceil().max(1.0) as i64
    }

    pub(crate) fn affine(&self, j: usize, value: i32) -> i32 {
        let real = (value as f32 / 16777216.0) * self.gain[j].abs() + self.bias[j];
        quantize(real, self.output.scale, self.output.zero)
    }
}

/// Evaluate a validated layer on row-major signed bytes stored in words.
pub fn eval(norm: &Norm, x: &[i32]) -> Vec<i32> {
    let d = norm.gain.len();
    let p = i64::from(norm.precision());
    let mut out = Vec::with_capacity(x.len());
    for row in x.chunks_exact(d) {
        let z = |&v: &i32| i64::from(v) - i64::from(norm.input.zero);
        let sum = match norm.kind {
            Kind::Rms => 0,
            Kind::Layer => row.iter().map(z).sum::<i64>(),
        };
        let squares = row.iter().map(|v| z(v).pow(2)).sum::<i64>();
        let variance = p * p * (d as i64 * squares - sum * sum) + norm.floor();
        let inv = 16777216 / variance.isqrt();
        for (j, v) in row.iter().enumerate() {
            let num = p * (d as i64 * z(v) - sum);
            let acc = (num * inv) as i32;
            out.push(norm.affine(j, if norm.gain[j] < 0.0 { -acc } else { acc }));
        }
    }
    out
}

pub(crate) fn from_dq<'g>(
    mt: &mut Matcher<'g>,
    dq: &'g Node,
    expected: Option<QParams>,
    (r, s, d): (usize, usize, usize),
) -> Result<(Norm, &'g str), ImportError> {
    if d > 128 || s > MAX_ATTN_SEQ {
        return refuse("normalization dimensions exceed limits".into());
    }
    let input = mt.qdq(dq)?;
    check_q_match(dq, input, expected, "normalization")?;
    let f = output(dq)?;
    let n = mt.sole(f)?;
    let kind = match n.op.as_str() {
        "RMSNormalization" | "RMSNorm" => Kind::Rms,
        "LayerNormalization" | "LayerNorm" => Kind::Layer,
        _ => return refuse("expected normalization after dequantization".into()),
    };
    if n.inputs[0] != f {
        return refuse("normalization data must be input zero".into());
    }
    let mut epsilon = 1e-5;
    for a in &n.attrs {
        if a.other || a.s.is_some() || !a.ints.is_empty() {
            return Err(attr(n, &a.name, "invalid normalization attribute type"));
        }
        match a.name.as_str() {
            "axis" if a.f.is_none() && (a.i == Some(-1) || a.i == Some(r as i64 - 1)) => {}
            "stash_type" if a.f.is_none() && a.i == Some(1) => {}
            "epsilon" if a.i.is_none() => {
                epsilon = a.f.ok_or_else(|| attr(n, "epsilon", "expected float"))?
            }
            _ => return Err(attr(n, &a.name, "expected last-axis normalization")),
        }
    }
    let vector = |i: usize, default| -> Result<Vec<f32>, ImportError> {
        let Some(name) = n.inputs.get(i).filter(|s| !s.is_empty()) else {
            return Ok(vec![default; d]);
        };
        let t = mt.init(name)?;
        if t.dims != [d as i64] {
            return Err(ImportError::Shape {
                tensor: name.clone(),
                dims: t.dims.clone(),
            });
        }
        t.floats()
    };
    let gain = vector(1, 1.0)?;
    let bias = vector(2, 0.0)?;
    let q = read(mt, output(n)?, "QuantizeLinear")?;
    let norm = Norm {
        kind,
        tokens: s,
        gain,
        bias,
        epsilon,
        input,
        output: mt.qdq(q)?,
    };
    norm.validate()?;
    Ok((norm, output(q)?))
}

/// Match one QDQ normalization, with byte or quantized float boundaries.
pub fn parse(model: &Model) -> Result<Norm, ImportError> {
    check_opset(model)?;
    let g = &model.graph;
    let mut ops = OPS.to_vec();
    ops.extend([
        ("QuantizeLinear", 2, 3, 1, 1),
        ("DequantizeLinear", 2, 3, 1, 1),
    ]);
    check_nodes(g, &ops)?;
    let ([x], [y]) = (g.inputs.as_slice(), g.outputs.as_slice()) else {
        return refuse("expected one normalization input and output".into());
    };
    let (r, s, d, e) = value_shape(x, true, false)?;
    let (ro, so, do_, eo) = value_shape(y, true, false)?;
    if (r, s, d) != (ro, so, do_) {
        return refuse("normalization shapes differ".into());
    }
    let mut mt = Matcher::new(g);
    let (v, k) = enter_input(&mut mt, &x.name, e)?;
    let dq = read(&mut mt, v, "DequantizeLinear")?;
    let (norm, out) = from_dq(&mut mt, dq, require_int8(v, k)?, (r, s, d))?;
    exit_output(&mut mt, out, ValKind::Int8(Some(norm.output)), &y.name, eo)?;
    check_all_used(&mt)?;
    Ok(norm)
}

/// Emit and check reversible normalization.
pub fn lower(norm: &Norm) -> Result<NormProgram, ImportError> {
    crate::emit_norm::lower(norm)
}

/// Import a serialized QDQ normalization graph.
pub fn import(bytes: &[u8]) -> Result<NormProgram, ImportError> {
    lower(&parse(&crate::proto::model(bytes)?)?)
}
