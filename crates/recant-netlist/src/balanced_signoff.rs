//! Differential evidence for a pair of physical schedules.
//!
//! A pass covers exact retiming, the supplied stores in both directions
//! and the structure of both simulation inputs. Electrical estimates are
//! uncalibrated. No simulator is invoked by this module.

mod digest;
#[cfg(test)]
mod tests;
mod workloads;

use crate::adiabatic::AdiabaticNetlist;
use crate::adiabatic_emit::sanitize_spice_ident;
use crate::balanced_spice::{emit_balanced_spice, validate_balanced_spice};
use crate::balanced_verilog::{
    DifferentialBench, emit_balanced_verilog, validate_balanced_verilog,
};
use crate::phase_balance::{PhaseBalanceReport, schedule_phase_balanced};
use crate::physical_spec::{PhysicalTarget, PhysicalTargetSpec, Waveform};
use crate::signoff::SignoffVerdict;
use crate::spice_harness::SpiceHarnessConfig;
use crate::verilog::is_top_module_name;

/// Immutable schedules with verified timing, connectivity, resource counts,
/// output expressions and physical evidence. The name is a design label.
pub struct BalancedPair<'a> {
    pub(crate) name: String,
    pub(crate) baseline: &'a AdiabaticNetlist,
    pub(crate) balanced: &'a AdiabaticNetlist,
    pub(crate) phases: usize,
    pub(crate) waveform: Waveform,
}

impl<'a> BalancedPair<'a> {
    /// Recheck the report even when the caller obtained it from the scheduler.
    pub fn new(
        name: &str,
        baseline: &'a AdiabaticNetlist,
        balanced: &'a AdiabaticNetlist,
        report: &PhaseBalanceReport,
    ) -> Result<Self, String> {
        report.check_pair(baseline, balanced)?;
        let spec = report.spec;
        if spec.waveform == Waveform::TrapezoidalAdiabatic
            && [
                spec.eval_fraction,
                spec.hold_fraction,
                spec.recover_fraction,
            ] != [1.0 / spec.phase_count as f64; 3]
        {
            return Err("each trapezoid interval must span one phase slot".into());
        }
        if baseline.inputs.is_empty() || !baseline.zero_garbage {
            return Err("comparison requires a nonempty reversible store".into());
        }
        for net in [baseline, balanced] {
            let mut used = vec![false; net.wires.len()];
            for w in net.outputs.iter().chain(&net.scratch_outputs).chain(
                net.stages
                    .iter()
                    .flat_map(|s| &s.cells)
                    .flat_map(|c| &c.inputs),
            ) {
                used[w.0] = true;
            }
            if net.wires.iter().any(|w| w.stage > 0 && !used[w.id.0]) {
                return Err("unconnected cell output".into());
            }
        }
        let mut name = sanitize_spice_ident(name);
        if !is_top_module_name(&name) {
            name.insert_str(0, "dut_");
        }
        Ok(Self {
            name,
            baseline,
            balanced,
            phases: spec.phase_count,
            waveform: spec.waveform,
        })
    }

    pub(crate) fn designs(&self) -> [(&'static str, &'static str, &AdiabaticNetlist); 2] {
        [
            ("baseline", "base", self.baseline),
            ("balanced", "bal", self.balanced),
        ]
    }
}

/// Measured sizes and content fingerprints of one validated text file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArtifactSummary {
    /// Physical lines including headers and test harness.
    pub lines: usize,
    /// Pipeline cell instances, including alignment buffers, excluding harness instances.
    pub instances: usize,
    /// Lowercase hexadecimal SHA-256 over the exact UTF-8 bytes.
    pub sha256: String,
    /// FNV-1a over the same bytes.
    pub fnv1a: u64,
}

impl ArtifactSummary {
    fn measure(text: &str, prefix: &str) -> Self {
        Self {
            lines: text.lines().count(),
            instances: text.lines().filter(|l| l.starts_with(prefix)).count(),
            sha256: digest::sha256(text.as_bytes()),
            fnv1a: text.bytes().fold(0xcbf29ce484222325, |hash, b| {
                (hash ^ u64::from(b)).wrapping_mul(0x100000001b3)
            }),
        }
    }
}

/// Validated file contents for offline simulation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ComparisonFiles {
    /// Two clocked pipelines and their differential testbench.
    pub verilog: String,
    /// Self-contained comparison deck.
    pub spice: String,
}

/// Evidence retained only after successful structural validation.
#[derive(Clone, Debug, PartialEq)]
pub struct BalancedEvidence {
    /// Original and retimed physical loads, counts and latency in phase steps.
    pub balance: PhaseBalanceReport,
    /// Effective transient settings for the isolated clock banks.
    pub transient: SpiceHarnessConfig,
    /// Paired structural Verilog and testbench.
    pub verilog: ArtifactSummary,
    /// Paired SPICE comparison deck.
    pub spice: ArtifactSummary,
}

/// One kernel and target. A failure remains renderable.
#[derive(Clone, Debug, PartialEq)]
pub struct BalancedSignoff {
    /// Unescaped workload name.
    pub name: String,
    /// Requested physical clock target.
    pub target: PhysicalTarget,
    /// Number of workload vectors.
    pub vectors: usize,
    /// Outcome and any diagnostic reasons.
    pub verdict: SignoffVerdict,
    /// Physical and artifact measurements for a successful pair.
    pub evidence: Option<BalancedEvidence>,
}

/// Reports in workload and physical target order.
#[derive(Clone, Debug, PartialEq)]
pub struct BalancedSignoffPack {
    /// All requested comparisons, including failures.
    pub comparisons: Vec<BalancedSignoff>,
}

fn compare(
    name: &str,
    baseline: &AdiabaticNetlist,
    spec: &PhysicalTargetSpec,
    vectors: &[Vec<u32>],
    cfg: SpiceHarnessConfig,
    reference: Option<&[Vec<u32>]>,
) -> Result<(BalancedEvidence, ComparisonFiles), String> {
    cfg.validate()?;
    let (balanced, balance) = schedule_phase_balanced(baseline, spec)?;
    let pair = BalancedPair::new(name, baseline, &balanced, &balance)?;
    let bench = DifferentialBench::new(&pair, vectors)?;
    if let Some(expected) = reference {
        bench.check_reference(expected)?;
    }
    let verilog = emit_balanced_verilog(&bench)?;
    validate_balanced_verilog(&bench, &verilog)?;
    let spice = emit_balanced_spice(&pair, cfg)?;
    validate_balanced_spice(&pair, cfg, &spice)?;
    let evidence = BalancedEvidence {
        balance,
        transient: pair.transient(cfg)?,
        verilog: ArtifactSummary::measure(&verilog, "  `"),
        spice: ArtifactSummary::measure(&spice, "X_s"),
    };
    Ok((evidence, ComparisonFiles { verilog, spice }))
}

impl BalancedSignoff {
    fn failure(name: &str, target: PhysicalTarget, vectors: usize, reason: String) -> Self {
        Self {
            name: name.into(),
            target,
            vectors,
            verdict: SignoffVerdict::Fail(vec![reason]),
            evidence: None,
        }
    }
}

/// Schedule and check an arbitrary workload. Only passing pairs release files.
pub fn build_balanced_signoff(
    name: &str,
    baseline: &AdiabaticNetlist,
    spec: &PhysicalTargetSpec,
    vectors: &[Vec<u32>],
    cfg: SpiceHarnessConfig,
) -> (BalancedSignoff, Option<ComparisonFiles>) {
    run(name, baseline, spec, vectors, cfg, None)
}

fn run(
    name: &str,
    baseline: &AdiabaticNetlist,
    spec: &PhysicalTargetSpec,
    vectors: &[Vec<u32>],
    cfg: SpiceHarnessConfig,
    reference: Option<&[Vec<u32>]>,
) -> (BalancedSignoff, Option<ComparisonFiles>) {
    match compare(name, baseline, spec, vectors, cfg, reference) {
        Ok((evidence, files)) => (
            BalancedSignoff {
                name: name.into(),
                target: spec.target,
                vectors: vectors.len(),
                verdict: SignoffVerdict::Pass,
                evidence: Some(evidence),
            },
            Some(files),
        ),
        Err(reason) => (
            BalancedSignoff::failure(name, spec.target, vectors.len(), reason),
            None,
        ),
    }
}

/// Run all four workloads on all three active targets. Consume one pair of
/// files at a time so the pack need only retain the evidence. The FFT
/// reuses one scalar Q15 datapath for each component of every butterfly.
/// All three stages of each example run are checked against full R-MIR
/// forward and inverse traces.
pub fn balanced_signoff_pack(
    cfg: SpiceHarnessConfig,
    mut consume: impl FnMut(&BalancedSignoff, &ComparisonFiles),
) -> BalancedSignoffPack {
    use PhysicalTarget::*;
    let mut comparisons = Vec::new();
    for name in ["adder", "complex_butterfly", "fft8_q15", "fir"] {
        for target in [
            Adiabatic2Lal4Phase,
            AdiabaticS2Lal8Phase,
            RtwoResonantMesh8Tap,
        ] {
            let spec = PhysicalTargetSpec::new(target);
            let report = match cfg
                .validate()
                .and_then(|()| workloads::lower(name, spec.family().unwrap()))
            {
                Ok(work) => {
                    let (report, files) = run(
                        name,
                        &work.net,
                        &spec,
                        &work.inputs,
                        cfg,
                        Some(&work.expected),
                    );
                    if let Some(files) = files {
                        consume(&report, &files);
                    }
                    report
                }
                Err(e) => BalancedSignoff::failure(name, target, 0, e),
            };
            comparisons.push(report);
        }
    }
    BalancedSignoffPack { comparisons }
}
