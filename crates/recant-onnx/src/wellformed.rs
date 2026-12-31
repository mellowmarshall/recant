//! The graph's well-formedness around the match:
//!
//! - **nodes** ([`nodes`]): each node is of the `ai.onnx` domain, of an op
//!   the matcher knows, with that op's input count (its required inputs
//!   given) and exactly one output; each value is given once, by one
//!   initializer, graph input or node output;
//! - **shapes** ([`Flow`]): the program computes one sample. The graph
//!   input is a float tensor of rank 2 or more whose first dim, the batch,
//!   is 1 or symbolic (a model of any batch size computes each sample
//!   alone, so a symbolic batch is read as one sample; a fixed batch above
//!   1 is refused), and whose other dims are fixed. A dense layer reads a
//!   2-D value of its input count; the layout ops (`crate::view`) give
//!   one. A `Conv`, `QLinearConv`, `MaxPool`, `AveragePool` or
//!   `GlobalAveragePool` reads a value of rank 3 or 4 (`crate::conv`,
//!   `crate::pool`); a residual `Add` reads two values of one shape
//!   (`crate::residual`); the graph output is a float `[batch, n]` of the
//!   last stage's output count.

use crate::ImportError;
use crate::proto::{Dim, Graph, Model, Value};
use crate::qparams::{label, refuse};
use crate::tensor::{FLOAT, INT8, INT32, MAX_ELEMENTS};
use std::collections::HashSet;

pub(crate) type OpSpec = (&'static str, usize, usize, usize, usize);

pub(crate) fn default_opset(m: &Model) -> i64 {
    m.opsets
        .iter()
        .find(|(d, _)| d.is_empty() || d == "ai.onnx")
        .map_or(0, |o| o.1)
}

pub(crate) fn check_opset(m: &Model) -> Result<(), ImportError> {
    let opset = default_opset(m);
    if opset < 13 {
        return Err(ImportError::Opset(opset));
    }
    Ok(())
}

pub(crate) fn check_nodes(g: &Graph, ops: &[OpSpec]) -> Result<(), ImportError> {
    let inits: HashSet<&str> = g.initializers.iter().map(|t| t.name.as_str()).collect();
    let mut given = inits.clone();
    for v in &g.inputs {
        if inits.contains(v.name.as_str()) {
            return refuse(format!(
                "graph input {:?} also names an initializer",
                v.name
            ));
        }
        if !given.insert(v.name.as_str()) {
            return Err(dup(&v.name));
        }
    }
    for n in &g.nodes {
        if !(n.domain.is_empty() || n.domain == "ai.onnx") {
            return Err(ImportError::Domain {
                node: label(n),
                domain: n.domain.clone(),
            });
        }
        let Some(&(_, in_lo, in_hi, out_lo, out_hi)) = ops.iter().find(|o| o.0 == n.op) else {
            return Err(ImportError::Op {
                node: label(n),
                op: n.op.clone(),
            });
        };
        let req_in = n.inputs.iter().take(in_lo).all(|i| !i.is_empty());
        let req_out = n.outputs.iter().all(|o| !o.is_empty());
        let ok_in = (in_lo..=in_hi).contains(&n.inputs.len()) && req_in;
        let ok_out = (out_lo..=out_hi).contains(&n.outputs.len()) && req_out;
        if !ok_in || !ok_out {
            return Err(ImportError::Arity {
                node: label(n),
                inputs: n.inputs.len(),
                outputs: n.outputs.len(),
            });
        }
        for out in &n.outputs {
            if !given.insert(out.as_str()) {
                return Err(dup(out));
            }
        }
    }
    Ok(())
}

pub(crate) fn value_shape(
    v: &Value,
    allow_int8: bool,
    allow_int32: bool,
) -> Result<(usize, usize, usize, i32), ImportError> {
    let ok_elem =
        v.elem == FLOAT || (allow_int8 && v.elem == INT8) || (allow_int32 && v.elem == INT32);
    let Some(dims) = v.shape.as_ref().filter(|_| ok_elem) else {
        return Err(shape_error(
            v,
            "unsupported tensor element type or missing shape",
        ));
    };
    let fixed = |d: &Dim| match d {
        Dim::Fixed(x) if *x > 0 => usize::try_from(*x).ok(),
        _ => None,
    };
    let ok_batch = |d: &Dim| matches!(d, Dim::Fixed(1) | Dim::Symbolic(_));
    let (rank, tokens, width) = match dims.as_slice() {
        [b, w] if ok_batch(b) => (
            2,
            1,
            fixed(w).ok_or_else(|| shape_error(v, "width must be fixed"))?,
        ),
        [b, s, w] if ok_batch(b) => (
            3,
            fixed(s).ok_or_else(|| shape_error(v, "sequence length must be fixed"))?,
            fixed(w).ok_or_else(|| shape_error(v, "width must be fixed"))?,
        ),
        _ => return Err(shape_error(v, "expected [1, W] or [1, S, W] shape")),
    };
    let total = tokens
        .checked_mul(width)
        .filter(|t| *t <= MAX_ELEMENTS)
        .ok_or_else(|| shape_error(v, "tensor element count exceeds limit"))?;
    if total == 0 {
        return Err(shape_error(v, "tensor element count must be positive"));
    }
    Ok((rank, tokens, width, v.elem))
}

/// Each op the matcher knows, with its least and greatest input count.
const OPS: &[(&str, usize, usize)] = &[
    ("QuantizeLinear", 2, 3),
    ("DequantizeLinear", 2, 3),
    ("Gemm", 2, 3),
    ("MatMul", 2, 2),
    ("Add", 2, 2),
    ("Relu", 1, 1),
    ("Flatten", 1, 1),
    ("Reshape", 2, 2),
    ("Squeeze", 1, 2),
    ("Unsqueeze", 2, 2),
    ("AveragePool", 1, 1),
    ("GlobalAveragePool", 1, 1),
    ("QLinearMatMul", 8, 8),
    ("Conv", 2, 3),
    ("QLinearConv", 8, 9),
    ("MaxPool", 1, 1),
];

/// Check every node of `g` and that each value is given once.
pub(crate) fn nodes(g: &Graph) -> Result<(), ImportError> {
    let inits: HashSet<&str> = g.initializers.iter().map(|t| t.name.as_str()).collect();
    let mut given = inits.clone();
    // a graph input may name an initializer (before IR version 4, they were)
    for v in g.inputs.iter().filter(|v| !inits.contains(v.name.as_str())) {
        if !given.insert(v.name.as_str()) {
            return Err(dup(&v.name));
        }
    }
    for n in &g.nodes {
        if !(n.domain.is_empty() || n.domain == "ai.onnx") {
            return Err(ImportError::Domain {
                node: label(n),
                domain: n.domain.clone(),
            });
        }
        let Some(&(_, lo, hi)) = OPS.iter().find(|(op, ..)| *op == n.op) else {
            return Err(ImportError::Op {
                node: label(n),
                op: n.op.clone(),
            });
        };
        let required = n.inputs.iter().take(lo).all(|i| !i.is_empty());
        let one_out = n.outputs.len() == 1 && !n.outputs[0].is_empty();
        if !(lo..=hi).contains(&n.inputs.len()) || !required || !one_out {
            return Err(ImportError::Arity {
                node: label(n),
                inputs: n.inputs.len(),
                outputs: n.outputs.len(),
            });
        }
        if !given.insert(n.outputs[0].as_str()) {
            return Err(dup(&n.outputs[0]));
        }
    }
    Ok(())
}

fn dup(name: &str) -> ImportError {
    ImportError::Duplicate {
        what: "value",
        name: name.to_string(),
    }
}

fn shape_error(v: &Value, why: &'static str) -> ImportError {
    ImportError::IoShape {
        value: v.name.clone(),
        why,
    }
}

/// The batch dim: 1 or symbolic.
fn batch(v: &Value, d: &Dim) -> Result<(), ImportError> {
    match d {
        Dim::Fixed(1) | Dim::Symbolic(_) => Ok(()),
        Dim::Fixed(_) => Err(shape_error(v, "its batch dim is a fixed size other than 1")),
    }
}

/// The shape of one sample of the value flowing down the chain: its dims
/// after the batch (`[width]` for a 2-D value).
#[derive(Debug)]
pub(crate) struct Flow {
    /// The dims after the batch.
    pub(crate) dims: Vec<usize>,
}

impl Flow {
    /// The flow at the graph input `v`.
    pub(crate) fn input(v: &Value) -> Result<Flow, ImportError> {
        let Some(dims) = v.shape.as_ref().filter(|_| v.elem == FLOAT) else {
            return Err(shape_error(v, "it is not a float tensor of known shape"));
        };
        let [b, rest @ ..] = dims.as_slice() else {
            return Err(shape_error(v, "it has rank 0"));
        };
        if rest.is_empty() {
            return Err(shape_error(v, "it has rank 1, with no batch dim"));
        }
        batch(v, b)?;
        let mut dims: Vec<usize> = Vec::with_capacity(rest.len());
        let mut width: usize = 1;
        for d in rest {
            let valid = match d {
                Dim::Fixed(d) if *d > 0 => usize::try_from(*d)
                    .ok()
                    .and_then(|dim| width.checked_mul(dim).map(|next| (dim, next)))
                    .filter(|(_, next)| *next <= MAX_ELEMENTS),
                _ => None,
            };
            match valid {
                Some((dim, next)) => {
                    dims.push(dim);
                    width = next;
                }
                None => return Err(shape_error(v, "a dim after the batch is not a fixed size")),
            }
        }
        Ok(Flow { dims })
    }

    /// The values per sample.
    pub(crate) fn width(&self) -> usize {
        self.dims.iter().product()
    }

    /// A layer of `k` inputs and `n` outputs (node `node`).
    pub(crate) fn layer(&mut self, node: &str, k: usize, n: usize) -> Result<(), ImportError> {
        if self.dims.len() != 1 {
            return refuse(format!("{node} reads a value of rank above 2"));
        }
        if k != self.width() {
            return refuse(format!("{node} takes {k} values, given {}", self.width()));
        }
        self.dims = vec![n];
        Ok(())
    }

    /// The graph output `v` at the chain's end.
    pub(crate) fn output(&self, v: &Value) -> Result<(), ImportError> {
        let Some(dims) = v.shape.as_ref().filter(|_| v.elem == FLOAT) else {
            return Err(shape_error(v, "it is not a float tensor of known shape"));
        };
        match (dims.as_slice(), self.dims.as_slice()) {
            ([b, Dim::Fixed(n)], [out]) if usize::try_from(*n) == Ok(*out) => batch(v, b),
            _ => Err(shape_error(
                v,
                "it is not [batch, the last layer's output count]",
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn out_val(dims: Vec<Dim>) -> Value {
        Value {
            name: "y".to_string(),
            elem: FLOAT,
            shape: Some(dims),
        }
    }

    #[test]
    fn output_rejects_negative_fixed_dim_and_rank_mismatch() {
        let flow = Flow { dims: vec![4] };
        let ok = out_val(vec![Dim::Fixed(1), Dim::Fixed(4)]);
        assert!(flow.output(&ok).is_ok());

        for bad in [-1, i64::MIN, 5] {
            let v = out_val(vec![Dim::Fixed(1), Dim::Fixed(bad)]);
            let err = flow.output(&v).expect_err("refused");
            assert!(matches!(err, ImportError::IoShape { .. }));
        }

        let rank2 = Flow { dims: vec![4, 2] };
        let err = rank2.output(&ok).expect_err("refused");
        assert!(matches!(err, ImportError::IoShape { .. }));
    }

    #[test]
    fn input_preserves_spatial_dims_and_rejects_invalid_fixed_dims() {
        let dims = Vec::from([1, 3, 4, 5].map(Dim::Fixed));
        let flow = Flow::input(&out_val(dims)).expect("valid 4-D input");
        assert_eq!(flow.dims, [3, 4, 5]);
        assert_eq!(flow.width(), 60);

        for bad in [
            vec![Dim::Fixed(1), Dim::Fixed(0)],
            vec![Dim::Fixed(1), Dim::Fixed(-1)],
            vec![Dim::Fixed(1), Dim::Fixed(i64::MIN)],
            vec![Dim::Fixed(1), Dim::Fixed(i64::MAX)],
            vec![Dim::Fixed(1), Dim::Fixed(2048), Dim::Fixed(2048)],
        ] {
            let err = Flow::input(&out_val(bad)).expect_err("refused");
            assert!(matches!(err, ImportError::IoShape { .. }));
        }
    }
}
