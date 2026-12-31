//! The ONNX QDQ importer (#47 slice 1, issue #934): a quantized model, as
//! ONNX Runtime's `quantize_static` writes it in QDQ format, to native
//! `.rc` source, a read-only ROM image and its layer table (crate README).
//!
//! **The contract.** The program computes one sample of the model with
//! exact ONNX QDQ integer semantics: an exact int32 accumulation (the
//! importer refuses a layer whose worst-case accumulator, over every int8
//! input, can pass i32), then ONNX Runtime 1.32.0's requantization
//! ([`requant`]). That equals ORT 1.32.0's integer kernels wherever they
//! accumulate exactly: its S8S8 `QGemm`, its VNNI and ARM paths, and, on
//! x86-64 AVX2 or AVX-512 with no VNNI, its U8S8 `QGemm` when every weight
//! lies in [-64, 64] (`quantize_static(reduce_range=True)`). With larger
//! weights that kernel's `vpmaddubsw` int16 pair sums can saturate, and ORT
//! then differs from exact arithmetic; the importer follows the exact
//! arithmetic (`data/tie_edges_ort.tsv` records both).
//!
//! [`import`] runs the stages: [`wire`] reads the protobuf encoding,
//! [`proto`] and [`tensor`] decode the ONNX messages, [`graph`] matches the
//! QDQ graph (with [`conv`] for the 1-D and 2-D `Conv`, `QLinearConv` and
//! `MaxPool` windows of #947, slice 2; and, for #968, slice 3, [`pool`] for
//! `AveragePool` and `GlobalAveragePool`, [`residual`] for the skip `Add`,
//! and the private `view` module for `Flatten`, `Reshape`, `Squeeze` and
//! `Unsqueeze`), [`requant`] builds the step tables from the ORT golden,
//! and [`emit`] writes the program and checks it through the toolchain
//! (parse, check, lowering to R-MIR, well-formedness, park flags). It uses
//! no third-party code.

pub mod attention;
pub mod conv;
pub mod emit;
mod emit_attention;
mod emit_conv;
mod emit_linear;
mod emit_multi_head;
mod emit_norm;
mod emit_pool;
mod emit_revnet;
pub mod emit_tcn;
mod emit_transformer;
pub mod graph;
pub mod linear;
pub mod norm;
mod parse_attention;
mod parse_attention_qdq;
mod parse_multi_head;
mod parse_revnet;
pub mod parse_tcn;
mod parse_transformer;
pub mod pool;
pub mod proto;
mod qparams;
pub mod requant;
pub mod residual;
pub mod rev_transformer;
pub mod revnet;
pub mod silicon;
pub mod silicon_attn;
mod silicon_attn_check;
mod silicon_attn_core;
mod silicon_attn_emit;
mod silicon_attn_heads;
mod silicon_attn_parse;
mod silicon_check;
mod silicon_emit;
mod silicon_eval;
mod silicon_revnet;
mod silicon_scale;
mod silicon_transformer_emit;
mod silicon_transformer_parse;
mod silicon_validate;
pub mod spatial_emit;
pub mod spatial_map;
pub mod spatial_partition;
pub mod tcn;
pub mod tcn_parked;
pub mod tcn_proto;
pub mod tcn_report;
pub mod tcn_roofline;
mod tcn_roofline_render;
pub mod tcn_stream;
pub mod tcn_watcher;
pub mod tensor;
pub mod transformer_parked;
mod transformer_parked_emit;
pub mod transformer_roofline;
mod transformer_roofline_render;
mod view;
mod wellformed;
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
    /// A weight, bias or reshape target of the wrong shape (a dense weight
    /// is 2-D; a convolution's is checked against its window, by name).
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
    /// A `Flatten`, `Reshape`, `Squeeze` or `Unsqueeze` whose output is not
    /// one sample of the same values.
    View {
        /// The node.
        node: String,
        /// Why.
        why: &'static str,
    },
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
    /// More than a cap of the decoder allows (`proto`, `tensor` caps).
    TooMany {
        /// What there are too many of.
        what: &'static str,
        /// The cap.
        limit: usize,
    },
    /// Two of a thing that must be unique: a graph, an initializer, an
    /// attribute of one node, an opset domain, a value.
    Duplicate {
        /// What kind of thing.
        what: &'static str,
        /// Its name.
        name: String,
    },
    /// A field the importer cannot read faithfully (model functions,
    /// training graphs, node overloads, device configurations).
    Unsupported {
        /// The field.
        field: &'static str,
    },
    /// A node with another input count than its op allows, a required
    /// input left out, or other than exactly one output.
    Arity {
        /// The node.
        node: String,
        /// Its input count.
        inputs: usize,
        /// Its output count.
        outputs: usize,
    },
    /// The graph input or output is not one sample of the chain's width.
    IoShape {
        /// The value.
        value: String,
        /// Why.
        why: &'static str,
    },
    /// A string field (a name, an op, a domain) that is not UTF-8.
    Utf8 {
        /// The message being read.
        message: &'static str,
        /// The byte offset of the field's tag in that message.
        at: usize,
    },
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
                write!(f, "{tensor}: shape {dims:?} is not the shape needed")
            }
            ImportError::Attribute {
                node,
                attribute,
                why,
            } => write!(f, "{node}: attribute {attribute}: {why}"),
            ImportError::Tensor { tensor, why } => write!(f, "tensor {tensor:?}: {why}"),
            ImportError::Graph(why) => write!(f, "not a QDQ chain: {why}"),
            ImportError::View { node, why } => write!(f, "{node}: {why}"),
            ImportError::Range { layer, lo, hi } => {
                write!(f, "layer {layer}: accumulators {lo}..={hi} pass i32")
            }
            ImportError::RomSize(n) => write!(
                f,
                "{n} ROM words pass the {}-word limit",
                emit::MAX_ROM_WORDS
            ),
            ImportError::TooMany { what, limit } => write!(f, "more than {limit} {what}"),
            ImportError::Duplicate { what, name } => write!(f, "two of {what} {name:?}"),
            ImportError::Unsupported { field } => {
                write!(f, "{field} is set, which the importer does not read")
            }
            ImportError::Arity {
                node,
                inputs,
                outputs,
            } => {
                write!(
                    f,
                    "{node}: {inputs} inputs and {outputs} outputs do not fit its op"
                )
            }
            ImportError::IoShape { value, why } => write!(f, "graph value {value:?}: {why}"),
            ImportError::Utf8 { message, at } => {
                write!(f, "{message}: the string field at byte {at} is not UTF-8")
            }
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
