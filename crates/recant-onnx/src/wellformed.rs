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
//!   2-D value of its input count; a `Flatten` (axis 1) or a `Reshape` to
//!   `[1, w]`, `[1, -1]` or `[-1, w]` gives one. A `Conv`, `QLinearConv` or
//!   `MaxPool` reads a value of rank 3 or 4 (`crate::conv`); the graph
//!   output is a float `[batch, n]` of the last stage's output count.

use crate::ImportError;
use crate::proto::{Dim, Graph, Value};
use crate::qparams::{label, refuse};
use crate::tensor::{FLOAT, INT64, MAX_ELEMENTS, Tensor};
use std::collections::HashSet;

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
        for d in rest {
            let width: usize = dims.iter().product();
            match d {
                Dim::Fixed(d)
                    if *d > 0
                        && width
                            .checked_mul(*d as usize)
                            .is_some_and(|n| n <= MAX_ELEMENTS) =>
                {
                    dims.push(*d as usize)
                }
                _ => return Err(shape_error(v, "a dim after the batch is not a fixed size")),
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

    /// A `Flatten` (axis 1): `[1, width]`.
    pub(crate) fn flatten(&mut self) {
        self.dims = vec![self.width()];
    }

    /// A `Reshape` to the target `t`: `[1, w]`, `[1, -1]` or `[-1, w]`,
    /// `w` the width.
    pub(crate) fn reshape(&mut self, t: &Tensor) -> Result<(), ImportError> {
        let dims = match t.dtype == INT64 {
            true => t.ints()?,
            false => Vec::new(),
        };
        let w = self.width() as i64;
        match dims.as_slice() {
            [1, b] | [-1, b] if *b == w => {}
            [1, -1] => {}
            _ => {
                return Err(ImportError::Shape {
                    tensor: t.name.clone(),
                    dims,
                });
            }
        }
        self.flatten();
        Ok(())
    }

    /// The graph output `v` at the chain's end.
    pub(crate) fn output(&self, v: &Value) -> Result<(), ImportError> {
        let Some(dims) = v.shape.as_ref().filter(|_| v.elem == FLOAT) else {
            return Err(shape_error(v, "it is not a float tensor of known shape"));
        };
        match dims.as_slice() {
            [b, Dim::Fixed(n)] if self.dims == [*n as usize] => batch(v, b),
            _ => Err(shape_error(
                v,
                "it is not [batch, the last layer's output count]",
            )),
        }
    }
}
