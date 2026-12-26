//! Cross-target functional equivalence for compiled R-MIR.
//!
//! The Verilog check executes the underlying bit graph, including its
//! separately expanded inverse. R-MIR reverses full 32-bit words before
//! projecting the reference output to the hardware width.
//! The gate check executes the synthesized
//! reversible primitives in both orders. Each CMOS pipeline is checked
//! for phase adjacency before dual-rail simulation. Optical comparison
//! covers affine gate sequences in the dual-rail basis model, including
//! electro-optically controlled CNOTs. It checks both coherent and fresh
//! basis inverses. Seeded coverage is evidence only for the sampled inputs.

mod diagnostic;
pub(crate) mod gates;
mod retiming;
mod vectors;

pub use diagnostic::{EquivMismatch, Target};
pub use retiming::verify_retiming;
pub use vectors::Coverage;

use std::num::NonZeroUsize;

use recant_mir::ir::{Dir, Module};
use recant_mir::wf::Checked;

use crate::adiabatic::{AdiabaticFamily, AdiabaticNetlist};
use crate::adiabatic_lower::lower_rev_circuit;
use crate::adiabatic_sim::{eval_backward_words, eval_forward_words};
use crate::adiabatic_verify::{self, AdiabaticReport};
use crate::kernels::{checked, interpret};
use crate::multiarch_report::{CmosResources, GateResources, MultiArchReport, OpticalResources};
use crate::netlist::Netlist;
use crate::optical::{ClementsMesh, RevCircuit, RevGate};
use crate::optical_sim::simulate_roundtrip;
use crate::optical_synth::synthesize_with_netlist;
use crate::schedule::schedule;
use crate::verilog::from_schedule;
use vectors::Vectors;

/// Optical data exists only for a circuit in the supported comparison domain.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OpticalEligibility<T = OpticalResources> {
    /// A reversible affine circuit in the dual-rail basis.
    Eligible(T),
    /// Optical comparison was excluded before simulation.
    Ineligible {
        /// Gate or non-unitary operation responsible.
        reason: String,
    },
}

/// Structural output and verified comparison metrics for the same module.
#[derive(Debug, Clone, PartialEq)]
pub struct Verification {
    /// Wave-free structural Verilog emitted from the scheduled bit graph.
    pub verilog: String,
    /// Counts, coverage, and optical eligibility.
    pub report: MultiArchReport,
}

/// Exhaust all inputs up to eight free bits, otherwise check 64 seeded stores.
pub fn verify_module(
    module: &Module,
    width: usize,
    zero: &[usize],
) -> Result<Verification, EquivMismatch> {
    Ok(verify_targets(module, width, zero)?.0)
}

pub(crate) fn verify_targets<'a>(
    module: &'a Module,
    width: usize,
    zero: &[usize],
) -> Result<(Verification, Targets<'a>), EquivMismatch> {
    let targets = Targets::lower(module, width, zero)?;
    let vectors = Vectors::automatic(&targets.circuit);
    Ok((targets.verify(vectors)?, targets))
}

/// Replay a chosen seed and nonempty sample size at any word width.
pub fn verify_seeded(
    module: &Module,
    width: usize,
    zero: &[usize],
    seed: u64,
    count: NonZeroUsize,
) -> Result<Verification, EquivMismatch> {
    Targets::lower(module, width, zero)?.verify(Vectors {
        coverage: Coverage::Seeded(seed),
        count: count.get(),
    })
}

pub(crate) struct Targets<'a> {
    reference: Checked<'a>,
    pub(crate) graph: Netlist,
    pub(crate) circuit: RevCircuit,
    pub(crate) lal2: AdiabaticNetlist,
    pub(crate) s2lal: AdiabaticNetlist,
    pub(crate) optical: OpticalEligibility<ClementsMesh>,
}

fn lowering(target: Target) -> impl FnOnce(String) -> EquivMismatch {
    move |reason| EquivMismatch::Lowering { target, reason }
}

fn optical(circuit: &RevCircuit) -> Result<OpticalEligibility<ClementsMesh>, EquivMismatch> {
    for (index, gate) in circuit.gates.iter().enumerate() {
        let why = match gate {
            RevGate::Not { .. } | RevGate::Swap { .. } | RevGate::Cnot { .. } => continue,
            RevGate::Toffoli { .. } => "nonlinear Toffoli",
            RevGate::Fredkin { .. } => "nonlinear Fredkin",
            RevGate::OeoAbsorb { .. } => "non-unitary absorption",
        };
        return Ok(OpticalEligibility::Ineligible {
            reason: format!("{why} at gate {index}"),
        });
    }
    ClementsMesh::from_circuit(circuit)
        .map(OpticalEligibility::Eligible)
        .map_err(lowering(Target::Optical))
}

fn timing(net: &AdiabaticNetlist) -> Result<AdiabaticReport, EquivMismatch> {
    adiabatic_verify::verify(net).map_err(|violation| EquivMismatch::Timing {
        family: net.family,
        violation,
    })
}

impl<'a> Targets<'a> {
    fn lower(module: &'a Module, width: usize, zero: &[usize]) -> Result<Self, EquivMismatch> {
        let reference = checked(module).map_err(lowering(Target::Reference))?;
        let (circuit, graph) = synthesize_with_netlist(module, width, zero)
            .map_err(lowering(Target::Gates))?
            .ok_or_else(|| EquivMismatch::NonReversible {
                optical: OpticalEligibility::Ineligible {
                    reason: "non-unitary burn or unburn prevents reversible comparison".into(),
                },
            })?;
        let pipeline = |family| {
            lower_rev_circuit(&circuit, family, &module.main.name)
                .map_err(|e| lowering(Target::Adiabatic(family))(e.to_string()))
        };
        Ok(Self {
            reference,
            graph,
            lal2: pipeline(AdiabaticFamily::Lal2)?,
            s2lal: pipeline(AdiabaticFamily::S2lal)?,
            optical: optical(&circuit)?,
            circuit,
        })
    }

    fn verify(&self, vectors: Vectors) -> Result<Verification, EquivMismatch> {
        let lal2 = timing(&self.lal2)?;
        let s2lal = timing(&self.s2lal)?;
        let name = &self.reference.module().main.name;
        let (verilog, _) = from_schedule(&self.graph, &schedule(&self.graph), name)
            .map_err(lowering(Target::Verilog))?;
        let mut min_fidelity = 1.0_f64;
        let mut max_amp_error = 0.0_f64;
        for input in vectors.stores(&self.circuit) {
            let expected = self.verify_store(&input)?;
            if let OpticalEligibility::Eligible(mesh) = &self.optical {
                let trace = simulate_roundtrip(mesh, &input)
                    .map_err(simulation(Target::Optical, &input))?;
                compare(
                    Target::Optical,
                    Dir::Forward,
                    &input,
                    &expected,
                    &trace.forward,
                )?;
                compare(
                    Target::Optical,
                    Dir::Backward,
                    &input,
                    &input,
                    &trace.coherent,
                )?;
                compare(Target::Optical, Dir::Backward, &input, &input, &trace.basis)?;
                min_fidelity = min_fidelity.min(trace.fidelity);
                max_amp_error = max_amp_error.max(trace.amp_err);
            }
        }
        let optical = match &self.optical {
            OpticalEligibility::Eligible(mesh) => OpticalEligibility::Eligible(OpticalResources {
                modes: mesh.metrics.waveguide_count,
                mzis: mesh.metrics.mzi_count,
                depth: mesh.metrics.optical_depth,
                min_fidelity,
                max_amp_error,
            }),
            OpticalEligibility::Ineligible { reason } => OpticalEligibility::Ineligible {
                reason: reason.clone(),
            },
        };
        let report = MultiArchReport {
            name: name.clone(),
            width: self.circuit.width,
            vectors: vectors.count,
            coverage: vectors.coverage,
            gates: GateResources::new(&self.circuit, &verilog),
            lal2: CmosResources::new(&self.lal2, lal2),
            s2lal: CmosResources::new(&self.s2lal, s2lal),
            optical,
        };
        Ok(Verification { verilog, report })
    }

    fn verify_store(&self, input: &[u32]) -> Result<Vec<u32>, EquivMismatch> {
        let mut expected = interpret(&self.reference, Dir::Forward, input)
            .map_err(simulation(Target::Reference, input))?;
        let back = interpret(&self.reference, Dir::Backward, &expected)
            .map_err(simulation(Target::Reference, input))?;
        compare(Target::Reference, Dir::Backward, input, input, &back)?;
        for word in &mut expected {
            *word &= self.graph.mask();
        }
        let vals = self.graph.values(input);
        let mid = self.graph.words(&self.graph.mid, &vals);
        let end = self.graph.words(&self.graph.end, &vals);
        compare(Target::Verilog, Dir::Forward, input, &expected, &mid)?;
        compare(Target::Verilog, Dir::Backward, input, input, &end)?;
        let (mid, end) = gates::run(&self.circuit, &self.lal2, input)
            .map_err(simulation(Target::Gates, input))?;
        compare(Target::Gates, Dir::Forward, input, &expected, &mid)?;
        compare(Target::Gates, Dir::Backward, input, input, &end)?;
        for net in [&self.lal2, &self.s2lal] {
            let target = Target::Adiabatic(net.family);
            let error =
                |e: crate::adiabatic::AdiabaticError| simulation(target, input)(e.to_string());
            let mid = eval_forward_words(net, input).map_err(error)?;
            compare(target, Dir::Forward, input, &expected, &mid)?;
            let end = eval_backward_words(net, &mid).map_err(error)?;
            compare(target, Dir::Backward, input, input, &end)?;
        }
        Ok(expected)
    }
}

fn simulation(target: Target, input: &[u32]) -> impl FnOnce(String) -> EquivMismatch {
    move |reason| EquivMismatch::Simulation {
        target,
        input: input.to_vec(),
        reason,
    }
}

fn compare(
    target: Target,
    direction: Dir,
    input: &[u32],
    expected: &[u32],
    observed: &[u32],
) -> Result<(), EquivMismatch> {
    if expected != observed {
        return Err(EquivMismatch::Bits {
            target,
            direction,
            input: input.to_vec(),
            expected: expected.to_vec(),
            observed: observed.to_vec(),
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests;
