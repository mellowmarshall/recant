#![doc = "Analytical storage, erasure horizon and target costs per classification."]

use crate::tcn::{TcnError, TcnStreamSpec, ceil_log2};
use crate::tcn_parked::{ParkedTcnProgram, ParkedWeightConfig, WeightLifecycle, lower_tcn_parked};
use crate::tcn_watcher::{WatcherProgram, WatcherSpec, lower_watcher};
use recant_mir::cost::WORD_BITS;
use recant_mir::cost_report::{self, ArchCostProjection, ReportProvenance};
use recant_mir::ir::Module;
use recant_mir::target::TargetArch;

/// One step observes one frame and exports one dense enum. The host may
/// discard both at the horizon. Internal class proposals are uncomputed.
#[derive(Clone, Debug, PartialEq)]
pub struct TcnRoofline {
    /// Classifier IDs in input order.
    pub models: Vec<String>,
    /// Output labels in wire order, highest priority first for watchers.
    pub outputs: Vec<String>,
    /// Number of original coefficients and biases before ROM folding.
    pub parameter_count: usize,
    /// Original signed eight-bit coefficients.
    pub total_weight_bits: u64,
    /// Original signed 32-bit biases.
    pub bias_bits: u64,
    /// Physical capacity of the resident coefficient bank.
    pub parked_storage_bits: u64,
    /// Bank capacity in bytes.
    pub parked_storage_bytes: u64,
    /// Read-only backing store including tables, shifted weights and folded biases.
    pub rom_bytes: usize,
    /// Non-bank workspace excluding input windows and the single output word.
    pub active_scratch_words: usize,
    /// Discarding one oldest frame from the shared stream.
    pub input_horizon_bits: u64,
    /// Discarding the sole class or action ID.
    pub output_horizon_bits: u64,
    /// Sum of the two host boundaries. Audited internal burn is zero.
    pub total_erasure_bits_per_step: u64,
    /// Hypothetical full parameter overwrite plus the same two boundaries.
    pub irreversible_baseline_bits: u64,
    /// Whole-module charge audit and padded-window park telemetry.
    pub lifecycle: WeightLifecycle,
    /// Worst-case static main projections in canonical target order.
    pub projections: Vec<ArchCostProjection>,
    /// Analytical model provenance from R-MIR.
    pub provenance: ReportProvenance,
}

impl TcnRoofline {
    /// Project one parked classifier.
    pub fn for_tcn(spec: &TcnStreamSpec, config: &ParkedWeightConfig) -> Result<Self, TcnError> {
        Self::from_classifier(&lower_tcn_parked(spec, config)?)
    }

    pub(crate) fn from_classifier(parked: &ParkedTcnProgram) -> Result<Self, TcnError> {
        let spec = &parked.program.spec;
        Self::project(
            &[spec],
            spec.class_labels.clone(),
            &parked.module,
            parked.program.rom.words.len(),
            parked.lifecycle.clone(),
        )
    }

    /// Project the combined step, including all priorities, assertions and uncomputation.
    pub fn for_watcher(spec: &WatcherSpec, config: &ParkedWeightConfig) -> Result<Self, TcnError> {
        Self::from_watcher(spec, &lower_watcher(spec, config)?)
    }

    pub(crate) fn from_watcher(
        spec: &WatcherSpec,
        program: &WatcherProgram,
    ) -> Result<Self, TcnError> {
        let models: Vec<_> = spec.classifiers.iter().map(|c| &c.model).collect();
        Self::project(
            &models,
            spec.priority.iter().map(|a| format!("{a:?}")).collect(),
            &program.module,
            program.initial_store.len() - program.module.vars.len(),
            program.lifecycle.clone(),
        )
    }

    fn project(
        models: &[&TcnStreamSpec],
        outputs: Vec<String>,
        module: &Module,
        rom_words: usize,
        lifecycle: WeightLifecycle,
    ) -> Result<Self, TcnError> {
        let report = cost_report::report(module);
        let mut projections = Vec::with_capacity(TargetArch::ALL.len());
        for arch in TargetArch::ALL {
            let projection = report
                .main
                .arch_projection(arch)
                .ok_or_else(|| TcnError::Emit(format!("missing bounded {arch} projection")))?;
            projections.push(projection.clone());
        }
        let mut weights = 0;
        let mut biases = 0;
        let mut inputs = 0;
        for model in models {
            inputs += model.in_channels * model.window_len;
            for layer in &model.layers {
                weights += layer.weights.len();
                biases += layer.biases.len();
            }
            weights += model.head.weights.len();
            biases += model.head.biases.len();
        }
        let total_weight_bits = weights as u64 * 8;
        let bias_bits = biases as u64 * WORD_BITS;
        let parked_storage_bits = lifecycle.parked_weight_words as u64 * WORD_BITS;
        let input_horizon_bits = models[0].in_channels as u64 * 8;
        let output_horizon_bits = ceil_log2(outputs.len());
        let total_erasure_bits_per_step = input_horizon_bits + output_horizon_bits;
        Ok(Self {
            models: models.iter().map(|m| m.name.clone()).collect(),
            outputs,
            parameter_count: weights + biases,
            total_weight_bits,
            bias_bits,
            parked_storage_bits,
            parked_storage_bytes: parked_storage_bits / 8,
            rom_bytes: rom_words * size_of::<u32>(),
            active_scratch_words: module.vars.len() - inputs - 1 - lifecycle.parked_weight_words,
            input_horizon_bits,
            output_horizon_bits,
            total_erasure_bits_per_step,
            irreversible_baseline_bits: total_erasure_bits_per_step + total_weight_bits + bias_bits,
            lifecycle,
            projections,
            provenance: report.provenance,
        })
    }
}
