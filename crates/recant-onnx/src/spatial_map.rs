#![doc = "Edition 2028 spatial inference plans. Each directed FIFO holds one complete tensor burst. The checked communication trace moves port words, while the parked R-MIR program supplies the arithmetic and residency measurements."]

mod compute;
mod graph;
pub mod render;
pub mod roofline;

use crate::rev_transformer::RevTransformer;
use crate::tcn::TcnStreamSpec;
use crate::tcn_parked::{ParkedWeightConfig, lower_tcn_parked};
use crate::tcn_roofline::TcnRoofline;
use crate::tcn_stream::TCN_RMIR_FUEL;
use crate::tcn_watcher::{WatcherSpec, lower_watcher};
use crate::transformer_parked::{TransformerParkPolicy, lower_transformer_parked};
use compute::Work;
pub(crate) use graph::Graph;
use recant_mir::spatial::{LinkKind, SpatialProgram};
use recant_mir::target::TargetArch;

/// Analytical assumptions attached to every comparison.
pub const PROVENANCE: &str = "[I] UNCALIBRATED analytical compute, retention, optical and link projections. No hardware measurements.";

/// Surface architecture. Electrical variants share the MIR adiabatic profile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arch {
    /// Two-level adiabatic logic.
    TwoLal,
    /// Split-level adiabatic logic.
    S2Lal,
    /// Rotary clock, modeled with the adiabatic proxy.
    Rtwo,
    /// Passive linear mesh.
    OpticalMzi,
}

impl Arch {
    /// Edition 2028 spelling.
    pub const fn name(self) -> &'static str {
        match self {
            Self::TwoLal => "2lal",
            Self::S2Lal => "s2lal",
            Self::Rtwo => "rtwo",
            Self::OpticalMzi => "optical",
        }
    }

    fn target(self) -> TargetArch {
        match self {
            Self::OpticalMzi => TargetArch::OpticalMzi,
            _ => TargetArch::Adiabatic2Lal,
        }
    }

    fn period_ps(self) -> u64 {
        match self {
            Self::OpticalMzi => 50,
            _ => 100,
        }
    }
}

/// Placement and uniform channel fabric for a skeleton.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mapping {
    /// Convolution and QKV accumulators.
    pub linear: Arch,
    /// All other operations, including requantization and park control.
    pub electrical: Arch,
    /// The comparison sweeps all four fabrics independently of this choice.
    pub link: LinkKind,
}

impl Default for Mapping {
    fn default() -> Self {
        Self {
            linear: Arch::OpticalMzi,
            electrical: Arch::S2Lal,
            link: LinkKind::OpticalWdm,
        }
    }
}

/// Operation assigned to a region, in MIR declaration order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// Padded input windows.
    Input,
    /// Linear causal convolution.
    Convolution,
    /// Requantization, optional residual and ReLU.
    ResidualRelu,
    /// Pool, dense head, argmax and optional priority arbitration.
    Watcher,
    /// Pre-attention normalization and routing of both streams.
    Normalize,
    /// Linear query, key and value accumulators.
    Qkv,
    /// Requantization, scores, softmax, context and output projection.
    Attention,
    /// Reversible coupling including normalization and the fused ReLU.
    ReversibleFfn,
    /// Issues bank schedule descriptors to resident weight users.
    WeightController,
    /// Sole external horizon.
    Output,
}

/// A validated mapping. Only the display name is editable.
#[derive(Clone, Debug)]
pub struct SpatialAiPlan {
    /// Display label, never interpolated into source identifiers.
    pub name: String,
    mapping: Mapping,
    stages: Vec<Stage>,
    program: SpatialProgram,
    work: Work,
}

impl SpatialAiPlan {
    /// Checked, finite SPSC port transfers for one inference.
    pub fn program(&self) -> &SpatialProgram {
        &self.program
    }

    /// Region roles, indexed by the dense MIR region IDs.
    pub fn stages(&self) -> &[Stage] {
        &self.stages
    }

    /// Place one classifier on its initial padded window.
    pub fn for_tcn(
        spec: &TcnStreamSpec,
        config: ParkedWeightConfig,
        mapping: Mapping,
    ) -> Result<Self, String> {
        let parked = lower_tcn_parked(spec, &config).map_err(|e| e.to_string())?;
        let report = TcnRoofline::from_classifier(&parked).map_err(|e| e.to_string())?;
        let p = &parked.program;
        let fill = spec.layers[0].requant.input_zero();
        let start = p.layout.store(&vec![fill; p.layout.input.len()], &p.rom);
        let graph = Graph::classifiers(&[spec], mapping)?;
        let work = Work::classifier(report, config, &parked.module, &start, graph.macs, mapping)?;
        graph.finish(spec.name.clone(), work)
    }

    /// Place one shared bank, independent convolution chains and one enum arbiter.
    pub fn for_watcher(
        spec: &WatcherSpec,
        config: ParkedWeightConfig,
        mapping: Mapping,
    ) -> Result<Self, String> {
        let p = lower_watcher(spec, &config).map_err(|e| e.to_string())?;
        let report = TcnRoofline::from_watcher(spec, &p).map_err(|e| e.to_string())?;
        let name = report.models.join(" + ");
        let models: Vec<_> = spec.classifiers.iter().map(|c| &c.model).collect();
        let graph = Graph::classifiers(&models, mapping)?;
        let work = Work::classifier(
            report,
            config,
            &p.module,
            &p.initial_store,
            graph.macs,
            mapping,
        )?;
        graph.finish(name, work)
    }

    /// Place a verified stack using its token-major pair of signed streams.
    pub fn for_transformer(
        net: &RevTransformer,
        policy: TransformerParkPolicy,
        input: &[i32],
        mapping: Mapping,
    ) -> Result<Self, String> {
        let p = lower_transformer_parked(net, policy, input).map_err(|e| e.to_string())?;
        let graph = Graph::transformer(net, mapping)?;
        let start = p.layout.store(input, &p.rom);
        let r = p.report;
        let w = r.lifecycle;
        let work = Work {
            parameters: r.parameter_count,
            policy: policy.as_str(),
            words: w.parked_weight_words,
            duty: w.park_duty_cycle_frac,
            ..Work::default()
        }
        .measure(&p.module, &start, graph.macs, mapping)?;
        let heads = r
            .heads_per_layer
            .iter()
            .map(usize::to_string)
            .collect::<Vec<_>>()
            .join(", ");
        graph.finish(format!("{} (heads per layer {heads})", r.name), work)
    }
}
