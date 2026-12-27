//! Self-contained Edition 2028 inference. Kernels take signed bytes in
//! sign-extended u32 words. The source embeds the model's parameters and
//! needs only the input words and otherwise zero-initialized storage.

mod attention;
pub(crate) mod circuit;
pub(crate) mod kernels;
pub mod report;
pub(crate) mod tcn;
pub(crate) mod transformer;
mod verify;

use crate::rev_transformer::RevTransformer;
use crate::spatial_map::{Graph, Mapping};
use crate::tcn::TcnStreamSpec;
use circuit::Circuit;
use recant_mir::ir::Module;
use std::ops::Range;

pub use verify::{Backward, Verification};

/// Uniform physical mapping, FIFO depth in words and output policy.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Config {
    /// Linear and electrical targets and the fabric for every channel.
    pub mapping: Mapping,
    /// A tensor larger than this capacity is split into bounded bursts.
    pub capacity: usize,
    /// Commit the result to the external stream instead of receiving it.
    pub commit: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            mapping: Mapping::default(),
            capacity: 2,
            commit: false,
        }
    }
}

#[derive(Clone, Copy)]
enum Model<'a> {
    Tcn(&'a TcnStreamSpec),
    Transformer(&'a RevTransformer),
}

/// Source and its checked lowering, reusable across input vectors.
pub struct Program<'a> {
    source: String,
    module: Module,
    model: Model<'a>,
    config: Config,
    input: Range<usize>,
    output: Range<usize>,
    receipts: Range<usize>,
    counters: Vec<(usize, u32)>,
    memory_words: usize,
    regions: usize,
    profiles: Vec<recant_mir::spatial::cost::LinkCost>,
    pushes: Vec<Option<usize>>,
}

impl Program<'_> {
    /// A complete program, with no imports or external ROM.
    pub fn source(&self) -> &str {
        &self.source
    }

    /// R-MIR lowered directly from the generated source.
    pub fn module(&self) -> &Module {
        &self.module
    }

    /// Input positions in the store in NCL or token-major order.
    pub fn input(&self) -> Range<usize> {
        self.input.clone()
    }

    /// Result positions in the store, empty when committing externally.
    pub fn output(&self) -> Range<usize> {
        self.output.clone()
    }

    /// Declared memory after the scalar store, initially all zero.
    pub fn memory_words(&self) -> usize {
        self.memory_words
    }
}

/// Emit causal convolutions, residuals, pooling, logits and signed argmax.
pub fn emit_tcn(spec: &TcnStreamSpec, config: Config) -> Result<Program<'_>, String> {
    spec.validate().map_err(|e| e.to_string())?;
    let graph = Graph::classifiers(&[spec], config.mapping)?;
    let mut circuit = Circuit::new(graph, config)?;
    tcn::build(&mut circuit, spec)?;
    circuit.finish(Model::Tcn(spec), spec.in_channels * spec.window_len, 1)
}

/// Emit both coupling updates of every pre-normalized transformer block.
pub fn emit_transformer(net: &RevTransformer, config: Config) -> Result<Program<'_>, String> {
    net.validate().map_err(|e| e.to_string())?;
    let mut circuit = Circuit::new(Graph::transformer(net, config.mapping)?, config)?;
    let words = 2 * net.tokens * net.width;
    transformer::build(&mut circuit, net)?;
    circuit.finish(Model::Transformer(net), words, words)
}
