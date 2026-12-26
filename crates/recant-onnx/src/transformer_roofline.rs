//! Model parameters, measured residency and static R-MIR cost projections.
//! Logical parameters include implicit zero biases in the matched model.
//! Derived thresholds and softmax tables contribute only to ROM bytes.

use crate::ImportError;
use crate::attention::MultiHeadAttention;
use crate::emit::{Layout, Rom};
use crate::linear::LinearLayer;
use crate::transformer_parked::{Model, TransformerLifecycle, TransformerParkPolicy};
use recant_mir::cost::WORD_BITS;
use recant_mir::cost_report::{self, ArchCostProjection, ReportProvenance};
use recant_mir::ir::Module;
use recant_mir::target::TargetArch;

pub use crate::transformer_roofline_render::{comparison_json, comparison_markdown};

/// One verified stack or standalone multi-head attention configuration.
#[derive(Clone, Debug, PartialEq)]
pub struct TransformerRoofline {
    /// Caller-editable display name.
    pub name: String,
    /// Weight allocation scheme.
    pub policy: TransformerParkPolicy,
    /// Number of tokens in the sample.
    pub tokens: usize,
    /// Feature width of a single stream.
    pub width: usize,
    /// Head count per layer in execution order, including heterogeneous stacks.
    pub heads_per_layer: Vec<usize>,
    /// All projection coefficients and biases, plus normalization gains and offsets.
    pub parameter_count: usize,
    /// Signed eight-bit Q/K/V/O and feed-forward coefficients before folding.
    pub total_weight_bits: u64,
    /// Signed 32-bit projection biases.
    pub bias_bits: u64,
    /// Floating point gains and offsets baked into normalization tables.
    pub normalization_bits: u64,
    /// Capacity of the 32-bit weight bank in bytes.
    pub parked_storage_bytes: usize,
    /// Peak awake weight bytes during computation.
    pub active_weight_bytes: usize,
    /// Immutable backing store, including derived tables.
    pub rom_bytes: usize,
    /// Hidden buffers, score rows and scalar temporaries, excluding the bank.
    pub ancilla_words: usize,
    /// Static instructions across main and every procedure, excluding block links.
    pub instruction_count: usize,
    /// Static basic blocks across the module.
    pub block_count: usize,
    /// Forward and backward verification and weight telemetry.
    pub lifecycle: TransformerLifecycle,
    /// Worst-case main costs for the three reversible targets.
    pub projections: Vec<ArchCostProjection>,
    /// Analytical provenance from the compiler.
    pub provenance: ReportProvenance,
}

impl TransformerRoofline {
    pub(crate) fn project(
        model: Model<'_>,
        policy: TransformerParkPolicy,
        module: &Module,
        layout: &Layout,
        rom: &Rom,
        lifecycle: TransformerLifecycle,
    ) -> Result<Self, ImportError> {
        let report = cost_report::report(module);
        let mut projections = Vec::new();
        for arch in [
            TargetArch::PisaT,
            TargetArch::Adiabatic2Lal,
            TargetArch::OpticalMzi,
        ] {
            let p = report
                .main
                .arch_projection(arch)
                .ok_or_else(|| ImportError::Emit(format!("missing bounded {arch} projection")))?;
            projections.push(p.clone());
        }
        let mut heads_per_layer = Vec::new();
        let (mut weights, mut biases, mut affine) = (0, 0, 0);
        let mut count = |layer: &MultiHeadAttention, ffn: &[LinearLayer]| {
            heads_per_layer.push(layer.num_heads);
            for l in layer.qkv.iter().chain([&layer.wo]).chain(ffn) {
                weights += l.w.len();
                biases += l.bias.len();
            }
        };
        let (name, tokens, width) = match model {
            Model::Stack(net) => {
                for block in &net.blocks {
                    count(&block.attention, &block.ffn);
                    for n in [&block.norm1, &block.norm2] {
                        affine += n.gain.len() + n.bias.len();
                    }
                }
                ("Reversible Transformer", net.tokens, net.width)
            }
            Model::Attention(layer) => {
                count(layer, &[]);
                ("Multi-head attention", layer.attn.seq_len, layer.wo.k)
            }
        };
        let mut block_count = 0;
        let mut instruction_count = 0;
        for block in module
            .procs
            .iter()
            .chain([&module.main])
            .flat_map(|p| &p.blocks)
        {
            block_count += 1;
            instruction_count += block.body.len();
        }
        Ok(Self {
            name: name.into(),
            policy,
            tokens,
            width,
            heads_per_layer,
            parameter_count: weights + biases + affine,
            total_weight_bits: weights as u64 * 8,
            bias_bits: biases as u64 * WORD_BITS,
            normalization_bits: affine as u64 * WORD_BITS,
            parked_storage_bytes: lifecycle.parked_weight_words * size_of::<u32>(),
            active_weight_bytes: lifecycle.active_weight_words * size_of::<u32>(),
            rom_bytes: rom.words.len() * size_of::<u32>(),
            ancilla_words: layout.hidden.len() + layout.scratch.len(),
            instruction_count,
            block_count,
            lifecycle,
            projections,
            provenance: report.provenance,
        })
    }
}
