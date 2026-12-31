//! The ONNX messages the importer reads, decoded from the wire
//! ([`crate::wire`]). Field numbers are those of `onnx/onnx.proto` in the
//! `onnx` 1.23.2 release (`ModelProto`, `OperatorSetIdProto`, `GraphProto`,
//! `ValueInfoProto`, `TypeProto`, `TensorShapeProto`, `NodeProto`,
//! `AttributeProto`; `TensorProto` is [`crate::tensor`]'s). Fields the
//! importer does not use are skipped, as protobuf allows.
//!
//! The schema fixes the nesting, so decoding never recurses on data. What
//! the importer cannot read faithfully is refused here:
//!
//! - model-local functions (`ModelProto.functions`), training graphs
//!   (`training_info`), node overloads (`NodeProto.overload`) and device
//!   configurations (`device_configurations`);
//! - graph-valued attributes (`g`, `graphs`) and sparse tensors
//!   (`sparse_initializer`, `sparse_tensor`, `sparse_tensors`);
//! - a second `graph`, two initializers or two attributes of one node with
//!   the same name, two opset imports of one domain;
//! - more than the caps below of nodes, initializers, graph values, node
//!   inputs and outputs, attributes, attribute `ints` or opsets, each
//!   checked before its value is stored, so memory stays a small multiple
//!   of the input.

use crate::ImportError;
use crate::tensor::{MAX_DIMS, Tensor, int, int32, tensor, text, wire};
use crate::wire::{Reader, varints};
use std::collections::HashSet;

/// The most nodes of a graph.
pub const MAX_NODES: usize = 10_000;
/// The most initializers of a graph.
pub const MAX_INITIALIZERS: usize = 10_000;
/// The most graph inputs, and the most graph outputs.
pub const MAX_GRAPH_VALUES: usize = 1_024;
/// The most inputs, and the most outputs, of one node.
pub const MAX_NODE_VALUES: usize = 16;
/// The most attributes of one node.
pub const MAX_ATTRS: usize = 32;
/// The most opset imports.
pub const MAX_OPSETS: usize = 64;
/// The most values of an `ints` attribute: a begin and an end pad for
/// each of [`MAX_DIMS`] dims.
pub const MAX_ATTR_INTS: usize = 2 * MAX_DIMS;

/// A `ModelProto`: its opsets and its graph.
#[derive(Clone, Debug, Default)]
pub struct Model {
    /// `ir_version` (1).
    pub ir_version: i64,
    /// `opset_import` (8): each domain and version.
    pub opsets: Vec<(String, i64)>,
    /// `graph` (7).
    pub graph: Graph,
}

/// A `GraphProto`.
#[derive(Clone, Debug, Default)]
pub struct Graph {
    /// `name` (2).
    pub name: String,
    /// `node` (1), in file order.
    pub nodes: Vec<Node>,
    /// `initializer` (5).
    pub initializers: Vec<Tensor>,
    /// `input` (11).
    pub inputs: Vec<Value>,
    /// `output` (12).
    pub outputs: Vec<Value>,
}

/// One dim of a value's shape (`TensorShapeProto.Dimension`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Dim {
    /// `dim_value` (1).
    Fixed(i64),
    /// `dim_param` (2), or neither: a symbolic or unknown dim.
    Symbolic(String),
}

/// A `ValueInfoProto`: a graph input or output.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Value {
    /// `name` (1).
    pub name: String,
    /// `type.tensor_type.elem_type`; 0 when the type is not a tensor.
    pub elem: i32,
    /// `type.tensor_type.shape`, when it has one.
    pub shape: Option<Vec<Dim>>,
}

/// A `NodeProto`.
#[derive(Clone, Debug, Default)]
pub struct Node {
    /// `input` (1).
    pub inputs: Vec<String>,
    /// `output` (2).
    pub outputs: Vec<String>,
    /// `name` (3).
    pub name: String,
    /// `op_type` (4).
    pub op: String,
    /// `domain` (7).
    pub domain: String,
    /// `attribute` (5).
    pub attrs: Vec<Attr>,
}

/// An `AttributeProto` of the kinds the importer reads.
#[derive(Clone, Debug, Default)]
pub struct Attr {
    /// `name` (1).
    pub name: String,
    /// `f` (2).
    pub f: Option<f32>,
    /// `i` (3).
    pub i: Option<i64>,
    /// `s` (4), refused unless UTF-8.
    pub s: Option<String>,
    /// `ints` (8), packed or not, at most [`MAX_ATTR_INTS`] values.
    pub ints: Vec<i64>,
    /// Any other value field was set (`t`, `floats`, `strings`,
    /// `tensors`, `tp`, `type_protos`, `ref_attr_name`): the matcher reads
    /// none of them.
    pub other: bool,
}

/// Push `v` unless `out` holds `cap` values already.
fn capped<T>(out: &mut Vec<T>, v: T, cap: usize, what: &'static str) -> Result<(), ImportError> {
    if out.len() >= cap {
        return Err(ImportError::TooMany { what, limit: cap });
    }
    out.push(v);
    Ok(())
}

fn unsupported(field: &'static str) -> ImportError {
    ImportError::Unsupported { field }
}

fn duplicate(what: &'static str, name: &str) -> ImportError {
    ImportError::Duplicate {
        what,
        name: name.to_string(),
    }
}

/// Decode a `ModelProto`.
pub fn model(buf: &[u8]) -> Result<Model, ImportError> {
    const M: &str = "ModelProto";
    let mut m = Model::default();
    let mut has_graph = false;
    for f in Reader::new(buf).map_err(wire(M))? {
        let f = f.map_err(wire(M))?;
        match f.number {
            1 => m.ir_version = int(&f, M)?,
            7 if has_graph => return Err(duplicate("graph", "ModelProto.graph")),
            7 => {
                m.graph = graph(f.bytes().map_err(wire(M))?)?;
                has_graph = true;
            }
            8 => {
                const O: &str = "OperatorSetIdProto";
                let (mut domain, mut version) = (String::new(), 0);
                for g in Reader::new(f.bytes().map_err(wire(M))?).map_err(wire(O))? {
                    let g = g.map_err(wire(O))?;
                    match g.number {
                        1 => domain = text(&g, O)?,
                        2 => version = int(&g, O)?,
                        _ => {}
                    }
                }
                fn norm(d: &str) -> &str {
                    if d.is_empty() { "ai.onnx" } else { d }
                }
                if m.opsets.iter().any(|(d, _)| norm(d) == norm(&domain)) {
                    return Err(duplicate("opset import", &domain));
                }
                capped(
                    &mut m.opsets,
                    (domain, version),
                    MAX_OPSETS,
                    "opset imports",
                )?;
            }
            20 => return Err(unsupported("ModelProto.training_info")),
            25 => return Err(unsupported("ModelProto.functions")),
            _ => {}
        }
    }
    match has_graph {
        true => Ok(m),
        false => Err(ImportError::NoGraph),
    }
}

fn graph(buf: &[u8]) -> Result<Graph, ImportError> {
    const G: &str = "GraphProto";
    let mut g = Graph::default();
    let mut names = HashSet::new();
    for f in Reader::new(buf).map_err(wire(G))? {
        let f = f.map_err(wire(G))?;
        let b = || f.bytes().map_err(wire(G));
        match f.number {
            1 => {
                if g.nodes.len() >= MAX_NODES {
                    return Err(ImportError::TooMany {
                        what: "nodes",
                        limit: MAX_NODES,
                    });
                }
                g.nodes.push(node(b()?)?);
            }
            2 => g.name = text(&f, G)?,
            5 => {
                if g.initializers.len() >= MAX_INITIALIZERS {
                    let limit = MAX_INITIALIZERS;
                    return Err(ImportError::TooMany {
                        what: "initializers",
                        limit,
                    });
                }
                let t = tensor(b()?)?;
                if !names.insert(t.name.clone()) {
                    return Err(duplicate("initializer", &t.name));
                }
                g.initializers.push(t);
            }
            11 => capped(
                &mut g.inputs,
                value(b()?)?,
                MAX_GRAPH_VALUES,
                "graph inputs",
            )?,
            12 => capped(
                &mut g.outputs,
                value(b()?)?,
                MAX_GRAPH_VALUES,
                "graph outputs",
            )?,
            15 => {
                let t = sparse_name(b()?)?;
                return Err(ImportError::SparseInitializer { name: t });
            }
            _ => {}
        }
    }
    Ok(g)
}

/// A `ValueInfoProto`: its name (1), and from its `TypeProto` (2) the
/// `tensor_type` (1) element type (1) and shape (2).
fn value(buf: &[u8]) -> Result<Value, ImportError> {
    const V: &str = "ValueInfoProto";
    let mut v = Value::default();
    for f in Reader::new(buf).map_err(wire(V))? {
        let f = f.map_err(wire(V))?;
        match f.number {
            1 => v.name = text(&f, V)?,
            2 => {
                for t in Reader::new(f.bytes().map_err(wire(V))?).map_err(wire(V))? {
                    let t = t.map_err(wire(V))?;
                    if t.number == 1 {
                        tensor_type(t.bytes().map_err(wire(V))?, &mut v)?;
                    }
                }
            }
            _ => {}
        }
    }
    Ok(v)
}

/// A `TypeProto.Tensor`: its `elem_type` (1) and `shape` (2).
fn tensor_type(buf: &[u8], v: &mut Value) -> Result<(), ImportError> {
    const T: &str = "TypeProto.Tensor";
    for e in Reader::new(buf).map_err(wire(T))? {
        let e = e.map_err(wire(T))?;
        match e.number {
            1 => v.elem = int32(&e, T)?,
            2 => v.shape = Some(dims(e.bytes().map_err(wire(T))?)?),
            _ => {}
        }
    }
    Ok(())
}

/// A `TensorShapeProto`'s dims (1), each `dim_value` (1) or `dim_param`
/// (2).
fn dims(buf: &[u8]) -> Result<Vec<Dim>, ImportError> {
    const S: &str = "TensorShapeProto";
    let mut out = Vec::new();
    for f in Reader::new(buf).map_err(wire(S))? {
        let f = f.map_err(wire(S))?;
        if f.number != 1 {
            continue;
        }
        let mut d = Dim::Symbolic(String::new());
        for g in Reader::new(f.bytes().map_err(wire(S))?).map_err(wire(S))? {
            let g = g.map_err(wire(S))?;
            match g.number {
                1 => d = Dim::Fixed(int(&g, S)?),
                2 => d = Dim::Symbolic(text(&g, S)?),
                _ => {}
            }
        }
        capped(&mut out, d, MAX_DIMS, "shape dims")?;
    }
    Ok(out)
}

/// The name of a `SparseTensorProto`'s `values` tensor (1), for the
/// refusal's message.
fn sparse_name(buf: &[u8]) -> Result<String, ImportError> {
    const S: &str = "SparseTensorProto";
    for f in Reader::new(buf).map_err(wire(S))? {
        let f = f.map_err(wire(S))?;
        if f.number == 1 {
            return Ok(tensor(f.bytes().map_err(wire(S))?)?.name);
        }
    }
    Ok(String::new())
}

fn node(buf: &[u8]) -> Result<Node, ImportError> {
    const N: &str = "NodeProto";
    let mut n = Node::default();
    let mut attrs = Vec::new();
    for f in Reader::new(buf).map_err(wire(N))? {
        let f = f.map_err(wire(N))?;
        match f.number {
            1 => capped(&mut n.inputs, text(&f, N)?, MAX_NODE_VALUES, "node inputs")?,
            2 => capped(
                &mut n.outputs,
                text(&f, N)?,
                MAX_NODE_VALUES,
                "node outputs",
            )?,
            3 => n.name = text(&f, N)?,
            4 => n.op = text(&f, N)?,
            5 => capped(
                &mut attrs,
                f.bytes().map_err(wire(N))?,
                MAX_ATTRS,
                "attributes",
            )?,
            7 => n.domain = text(&f, N)?,
            8 if !f.bytes().map_err(wire(N))?.is_empty() => {
                return Err(unsupported("NodeProto.overload"));
            }
            10 => return Err(unsupported("NodeProto.device_configurations")),
            _ => {}
        }
    }
    for a in attrs {
        let a = attr(a, &n.name)?;
        if n.attrs.iter().any(|b| b.name == a.name) {
            return Err(duplicate("attribute", &format!("{}.{}", n.name, a.name)));
        }
        n.attrs.push(a);
    }
    Ok(n)
}

fn attr(buf: &[u8], node: &str) -> Result<Attr, ImportError> {
    const A: &str = "AttributeProto";
    let mut a = Attr::default();
    let mut ints = Vec::new();
    let mut refused = None;
    let mut attr_type = None;
    for f in Reader::new(buf).map_err(wire(A))? {
        let f = f.map_err(wire(A))?;
        match f.number {
            1 => a.name = text(&f, A)?,
            2 => a.f = Some(f32::from_bits(f.fixed32().map_err(wire(A))?)),
            3 => a.i = Some(int(&f, A)?),
            4 => a.s = Some(text(&f, A)?),
            8 => varints(&f, &mut ints, MAX_ATTR_INTS).map_err(wire(A))?,
            6 | 11 => refused = Some(true),
            22 | 23 => refused = Some(false),
            5 | 7 | 9 | 10 | 14 | 15 | 21 => a.other = true,
            20 => {
                let ty = int32(&f, A)?;
                match ty {
                    5 | 10 => refused = Some(true),
                    11 | 12 => refused = Some(false),
                    _ => attr_type = Some(ty),
                }
            }
            _ => {}
        }
    }
    a.ints = ints.into_iter().map(|v| v as i64).collect();
    if let Some(ty) = attr_type {
        let valid = match ty {
            0 => true,
            1 => a.f.is_some() && a.i.is_none() && a.s.is_none() && a.ints.is_empty(),
            2 => a.i.is_some() && a.f.is_none() && a.s.is_none() && a.ints.is_empty(),
            3 => a.s.is_some() && a.f.is_none() && a.i.is_none() && a.ints.is_empty(),
            7 => a.f.is_none() && a.i.is_none() && a.s.is_none(),
            _ => false,
        };
        if !valid {
            a.other = true;
        }
    }
    match refused {
        Some(true) => Err(ImportError::Subgraph {
            node: node.to_string(),
            attribute: a.name,
        }),
        Some(false) => Err(ImportError::SparseInitializer {
            name: format!("{node}.{}", a.name),
        }),
        None => Ok(a),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::WireError;

    fn varint(mut v: u64, out: &mut Vec<u8>) {
        while v >= 0x80 {
            out.push(v as u8 | 0x80);
            v >>= 7;
        }
        out.push(v as u8);
    }

    fn elem_buf(val: u64) -> Vec<u8> {
        let mut buf = Vec::new();
        varint(1 << 3, &mut buf);
        varint(val, &mut buf);
        buf
    }

    #[test]
    fn tensor_type_rejects_truncated_elem_type_varint() {
        let mut v = Value::default();
        assert!(tensor_type(&elem_buf(1), &mut v).is_ok());
        assert_eq!(v.elem, 1);
        for bad in [(1u64 << 32) | 1, (1u64 << 63) | 1] {
            let mut out = Value::default();
            let res = tensor_type(&elem_buf(bad), &mut out);
            assert_eq!(
                res,
                Err(ImportError::Wire {
                    message: "TypeProto.Tensor",
                    error: WireError::Mismatch(1, 0),
                })
            );
        }
    }

    #[test]
    fn attr_rejects_truncated_type_varint() {
        let encode = |v: u64| {
            let mut buf = Vec::new();
            varint(20 << 3, &mut buf);
            varint(v, &mut buf);
            buf
        };
        assert!(attr(&encode(2), "n").is_ok());
        let err = attr(&encode((1u64 << 32) | 5), "n").expect_err("refused");
        assert_eq!(
            err,
            ImportError::Wire {
                message: "AttributeProto",
                error: WireError::Mismatch(20, 0),
            }
        );
    }
}
