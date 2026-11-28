//! The ONNX QDQ importer (#47 slice 1, issue #934): a quantized model, as
//! ONNX Runtime's `quantize_static` writes it in QDQ format, to native
//! `.rc` source, a read-only ROM image and its layer table, bit-exact
//! against ONNX Runtime 1.32.0's integer kernels (crate README).
//!
//! [`import`] runs the stages: [`wire`] reads the protobuf encoding,
//! [`proto`] decodes the ONNX messages, [`graph`] matches the QDQ chain,
//! [`requant`] builds the step tables from the ORT golden, and [`emit`]
//! writes the program and checks it through the toolchain (parse, check,
//! lowering to R-MIR, well-formedness, park flags). It uses no third-party
//! code.

pub mod emit;
pub mod graph;
pub mod proto;
pub mod requant;
pub mod wire;

use emit::{Layout, Rom};
use graph::Net;
use wire::WireError;

/// An imported model.
#[derive(Clone, Debug, PartialEq)]
pub struct Imported {
    /// The `.rc` source.
    pub source: String,
    /// The ROM image: the data memory of every run.
    pub rom: Rom,
    /// The store layout.
    pub layout: Layout,
    /// The layer table and the input and output quantization.
    pub net: Net,
}

/// Why a model is refused.
#[derive(Clone, Debug, PartialEq)]
pub enum ImportError {
    /// The bytes are not a well-formed protobuf message.
    Wire {
        /// The message being read.
        message: &'static str,
        /// What is wrong.
        error: WireError,
    },
    /// The model has no graph.
    NoGraph,
    /// The `ai.onnx` opset is absent (0) or older than 13.
    Opset(i64),
    /// A tensor's data lies outside the file.
    ExternalData {
        /// The tensor.
        tensor: String,
    },
    /// A node has a graph-valued attribute (a subgraph).
    Subgraph {
        /// The node.
        node: String,
        /// The attribute.
        attribute: String,
    },
    /// The graph has a sparse initializer or sparse attribute.
    SparseInitializer {
        /// Its name.
        name: String,
    },
    /// A node of a domain other than `ai.onnx`.
    Domain {
        /// The node.
        node: String,
        /// Its domain.
        domain: String,
    },
    /// An op the matcher does not know.
    Op {
        /// The node.
        node: String,
        /// Its op type.
        op: String,
    },
    /// A tensor of a data type the chain does not allow there.
    Dtype {
        /// The tensor.
        tensor: String,
        /// Its `TensorProto.DataType`.
        dtype: i32,
    },
    /// A scale or zero point with more than one element.
    PerChannel {
        /// The tensor.
        tensor: String,
        /// Its element count.
        len: usize,
    },
    /// A weight, bias or reshape target of the wrong shape.
    Shape {
        /// The tensor.
        tensor: String,
        /// Its dims.
        dims: Vec<i64>,
    },
    /// An attribute value the chain does not allow.
    Attribute {
        /// The node.
        node: String,
        /// The attribute.
        attribute: String,
        /// Why.
        why: &'static str,
    },
    /// A tensor whose data cannot be read.
    Tensor {
        /// The tensor.
        tensor: String,
        /// Why.
        why: &'static str,
    },
    /// The graph is not a QDQ chain.
    Graph(String),
    /// A layer's accumulators or folded biases can pass i32.
    Range {
        /// The layer.
        layer: usize,
        /// The least value.
        lo: i64,
        /// The greatest value.
        hi: i64,
    },
    /// The ROM would pass [`emit::MAX_ROM_WORDS`] words.
    RomSize(usize),
    /// The emitted program fails the toolchain's checks (a bug).
    Emit(String),
}

impl std::fmt::Display for ImportError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ImportError::Wire { message, error } => write!(f, "malformed {message}: {error}"),
            ImportError::NoGraph => write!(f, "the model has no graph"),
            ImportError::Opset(v) => write!(f, "ai.onnx opset {v}: 13 or newer is read"),
            ImportError::ExternalData { tensor } => {
                write!(f, "tensor {tensor:?}: external data is refused")
            }
            ImportError::Subgraph { node, attribute } => {
                write!(
                    f,
                    "{node}: attribute {attribute:?} holds a subgraph, which is refused"
                )
            }
            ImportError::SparseInitializer { name } => {
                write!(f, "{name:?}: sparse tensors are refused")
            }
            ImportError::Domain { node, domain } => {
                write!(f, "{node}: domain {domain:?} is not ai.onnx")
            }
            ImportError::Op { node, op } => write!(f, "{node}: op {op} is not supported"),
            ImportError::Dtype { tensor, dtype } => {
                write!(f, "{tensor}: data type {dtype} is not allowed here")
            }
            ImportError::PerChannel { tensor, len } => {
                write!(
                    f,
                    "{tensor}: {len} elements; only per-tensor quantization is read"
                )
            }
            ImportError::Shape { tensor, dims } => {
                write!(f, "{tensor}: shape {dims:?} is not 2-D as needed")
            }
            ImportError::Attribute {
                node,
                attribute,
                why,
            } => write!(f, "{node}: attribute {attribute}: {why}"),
            ImportError::Tensor { tensor, why } => write!(f, "tensor {tensor:?}: {why}"),
            ImportError::Graph(why) => write!(f, "not a QDQ chain: {why}"),
            ImportError::Range { layer, lo, hi } => {
                write!(f, "layer {layer}: accumulators {lo}..={hi} pass i32")
            }
            ImportError::RomSize(n) => write!(
                f,
                "{n} ROM words pass the {}-word limit",
                emit::MAX_ROM_WORDS
            ),
            ImportError::Emit(why) => write!(f, "emitted program refused: {why}"),
        }
    }
}

impl std::error::Error for ImportError {}

/// Import the ONNX model `bytes`.
pub fn import(bytes: &[u8]) -> Result<Imported, ImportError> {
    let model = proto::model(bytes)?;
    let net = graph::lower(&model)?;
    let rom = emit::rom(&net)?;
    let layout = emit::layout(&net);
    let source = emit::source(&net, &rom, &layout);
    emit::verify(&source)?;
    Ok(Imported {
        source,
        rom,
        layout,
        net,
    })
}
