//! The ONNX messages the importer reads, decoded from the wire
//! ([`crate::wire`]). Field numbers are those of `onnx/onnx.proto` in the
//! `onnx` 1.23.2 release (`ModelProto`, `OperatorSetIdProto`, `GraphProto`,
//! `ValueInfoProto`, `NodeProto`, `AttributeProto`, `TensorProto`).
//! Fields the importer does not use are skipped, as protobuf allows.
//!
//! The schema fixes the nesting (model, graph, node, attribute, tensor),
//! so decoding never recurses on data. Three things are refused here,
//! because the importer cannot read them faithfully: tensor data outside
//! the file (`external_data`, `data_location = EXTERNAL`), graph-valued
//! attributes (`g`, `graphs`, which hold subgraphs) and sparse tensors
//! (`sparse_initializer`, `sparse_tensor`, `sparse_tensors`).

use crate::ImportError;
use crate::wire::{Field, Reader, WireError, fixed32s, varints};

/// `TensorProto.DataType.FLOAT`.
pub const FLOAT: i32 = 1;
/// `TensorProto.DataType.UINT8`.
pub const UINT8: i32 = 2;
/// `TensorProto.DataType.INT8`.
pub const INT8: i32 = 3;
/// `TensorProto.DataType.INT32`.
pub const INT32: i32 = 6;
/// `TensorProto.DataType.INT64`.
pub const INT64: i32 = 7;

/// A `ModelProto`: its `ai.onnx` opset and its graph.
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
    /// `node` (1), in file order.
    pub nodes: Vec<Node>,
    /// `initializer` (5).
    pub initializers: Vec<Tensor>,
    /// The names of `input` (11).
    pub inputs: Vec<String>,
    /// The names of `output` (12).
    pub outputs: Vec<String>,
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
    /// `ints` (8).
    pub ints: Vec<i64>,
    /// Any other value field was set (`s`, `t`, `floats`, `strings`,
    /// `tensors`, `tp`, `type_protos`): the importer reads none of them.
    pub other: bool,
}

/// A `TensorProto`'s data, as the file holds it.
#[derive(Clone, Debug, PartialEq)]
pub enum Data {
    /// `raw_data` (9): little-endian elements.
    Raw(Vec<u8>),
    /// `int32_data` (5), `int64_data` (7): integer elements.
    Ints(Vec<i64>),
    /// `float_data` (4): `f32` bit patterns.
    Floats(Vec<u32>),
}

/// A `TensorProto`.
#[derive(Clone, Debug, PartialEq)]
pub struct Tensor {
    /// `name` (8).
    pub name: String,
    /// `dims` (1).
    pub dims: Vec<i64>,
    /// `data_type` (2).
    pub dtype: i32,
    /// The data.
    pub data: Data,
}

impl Tensor {
    /// The element count its dims give, or a refusal when a dim is
    /// negative or the product passes `usize`.
    pub fn count(&self) -> Result<usize, ImportError> {
        self.dims.iter().try_fold(1usize, |n, d| {
            usize::try_from(*d)
                .ok()
                .and_then(|d| n.checked_mul(d))
                .ok_or_else(|| self.bad("dims are negative or too large"))
        })
    }

    fn bad(&self, why: &'static str) -> ImportError {
        ImportError::Tensor {
            tensor: self.name.clone(),
            why,
        }
    }

    /// Its elements as integers: `INT8`, `UINT8`, `INT32` or `INT64`.
    pub fn ints(&self) -> Result<Vec<i64>, ImportError> {
        let size = match self.dtype {
            INT8 | UINT8 => 1,
            INT32 => 4,
            INT64 => 8,
            d => return Err(self.dtype_error(d)),
        };
        let out: Vec<i64> = match &self.data {
            Data::Raw(b) if b.len() % size == 0 => b
                .chunks_exact(size)
                .map(|c| match self.dtype {
                    INT8 => i64::from(c[0] as i8),
                    UINT8 => i64::from(c[0]),
                    INT32 => i64::from(i32::from_le_bytes([c[0], c[1], c[2], c[3]])),
                    _ => i64::from_le_bytes([c[0], c[1], c[2], c[3], c[4], c[5], c[6], c[7]]),
                })
                .collect(),
            Data::Ints(v) => v
                .iter()
                .map(|x| match self.dtype {
                    INT8 => i64::from(*x as i8),
                    UINT8 => i64::from(*x as u8),
                    INT32 => i64::from(*x as i32),
                    _ => *x,
                })
                .collect(),
            _ => return Err(self.bad("data does not match its type")),
        };
        self.counted(out)
    }

    /// Its elements as `f32`: `FLOAT` only.
    pub fn floats(&self) -> Result<Vec<f32>, ImportError> {
        if self.dtype != FLOAT {
            return Err(self.dtype_error(self.dtype));
        }
        let out: Vec<f32> = match &self.data {
            Data::Raw(b) if b.len() % 4 == 0 => b
                .as_chunks::<4>()
                .0
                .iter()
                .map(|c| f32::from_le_bytes(*c))
                .collect(),
            Data::Floats(v) => v.iter().map(|w| f32::from_bits(*w)).collect(),
            _ => return Err(self.bad("data does not match its type")),
        };
        self.counted(out)
    }

    fn counted<T>(&self, v: Vec<T>) -> Result<Vec<T>, ImportError> {
        match v.len() == self.count()? {
            true => Ok(v),
            false => Err(self.bad("element count differs from its dims")),
        }
    }

    fn dtype_error(&self, dtype: i32) -> ImportError {
        ImportError::Dtype {
            tensor: self.name.clone(),
            dtype,
        }
    }
}

fn wire(message: &'static str) -> impl Fn(WireError) -> ImportError {
    move |error| ImportError::Wire { message, error }
}

fn text(f: &Field<'_>, message: &'static str) -> Result<String, ImportError> {
    Ok(String::from_utf8_lossy(f.bytes().map_err(wire(message))?).into_owned())
}

fn int(f: &Field<'_>, message: &'static str) -> Result<i64, ImportError> {
    Ok(f.varint().map_err(wire(message))? as i64)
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
                m.opsets.push((domain, version));
            }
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
    for f in Reader::new(buf).map_err(wire(G))? {
        let f = f.map_err(wire(G))?;
        let b = || f.bytes().map_err(wire(G));
        match f.number {
            1 => g.nodes.push(node(b()?)?),
            5 => g.initializers.push(tensor(b()?)?),
            11 | 12 => {
                let mut name = String::new();
                for v in Reader::new(b()?).map_err(wire("ValueInfoProto"))? {
                    let v = v.map_err(wire("ValueInfoProto"))?;
                    if v.number == 1 {
                        name = text(&v, "ValueInfoProto")?;
                    }
                }
                match f.number {
                    11 => g.inputs.push(name),
                    _ => g.outputs.push(name),
                }
            }
            15 => {
                let t = sparse_name(b()?)?;
                return Err(ImportError::SparseInitializer { name: t });
            }
            _ => {}
        }
    }
    Ok(g)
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
            1 => n.inputs.push(text(&f, N)?),
            2 => n.outputs.push(text(&f, N)?),
            3 => n.name = text(&f, N)?,
            4 => n.op = text(&f, N)?,
            5 => attrs.push(f.bytes().map_err(wire(N))?),
            7 => n.domain = text(&f, N)?,
            _ => {}
        }
    }
    for a in attrs {
        let a = attr(a, &n.name)?;
        n.attrs.push(a);
    }
    Ok(n)
}

fn attr(buf: &[u8], node: &str) -> Result<Attr, ImportError> {
    const A: &str = "AttributeProto";
    let mut a = Attr::default();
    let mut refused = None;
    for f in Reader::new(buf).map_err(wire(A))? {
        let f = f.map_err(wire(A))?;
        match f.number {
            1 => a.name = text(&f, A)?,
            2 => a.f = Some(f32::from_bits(f.fixed32().map_err(wire(A))?)),
            3 => a.i = Some(int(&f, A)?),
            8 => {
                let mut v = Vec::new();
                varints(&f, &mut v).map_err(wire(A))?;
                a.ints.extend(v.into_iter().map(|x| x as i64));
            }
            6 | 11 => refused = Some(true),
            22 | 23 => refused = Some(false),
            4 | 5 | 7 | 9 | 10 | 14 | 15 | 21 => a.other = true,
            20 => match int(&f, A)? {
                5 | 10 => refused = Some(true),
                11 | 12 => refused = Some(false),
                _ => {}
            },
            _ => {}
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

fn tensor(buf: &[u8]) -> Result<Tensor, ImportError> {
    const T: &str = "TensorProto";
    let mut t = Tensor {
        name: String::new(),
        dims: Vec::new(),
        dtype: 0,
        data: Data::Ints(Vec::new()),
    };
    let (mut ints, mut floats, mut raw) = (Vec::new(), Vec::new(), None);
    let (mut external, mut segment) = (false, false);
    for f in Reader::new(buf).map_err(wire(T))? {
        let f = f.map_err(wire(T))?;
        match f.number {
            1 => {
                let mut v = Vec::new();
                varints(&f, &mut v).map_err(wire(T))?;
                t.dims.extend(v.into_iter().map(|x| x as i64));
            }
            2 => t.dtype = int(&f, T)? as i32,
            3 => segment = true,
            4 => fixed32s(&f, &mut floats).map_err(wire(T))?,
            5 | 7 => {
                let mut v = Vec::new();
                varints(&f, &mut v).map_err(wire(T))?;
                ints.extend(v.into_iter().map(|x| x as i64));
            }
            8 => t.name = text(&f, T)?,
            9 => raw = Some(f.bytes().map_err(wire(T))?.to_vec()),
            13 => external = true,
            14 => external |= int(&f, T)? == 1,
            _ => {}
        }
    }
    if external {
        return Err(ImportError::ExternalData { tensor: t.name });
    }
    if segment {
        return Err(t.bad("segmented tensors are not read"));
    }
    t.data = match (raw, ints.is_empty(), floats.is_empty()) {
        (Some(r), true, true) => Data::Raw(r),
        (None, _, true) => Data::Ints(ints),
        (None, true, false) => Data::Floats(floats),
        _ => return Err(t.bad("more than one data field")),
    };
    Ok(t)
}
