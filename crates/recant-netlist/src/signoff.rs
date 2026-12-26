//! Cross-target signoff from a single lowering and verification run.
//!
//! Optical equivalence is limited to affine circuits. Structural timing can
//! still be reported for nonlinear meshes. A pass covers the vectors and
//! eligible targets in the resource report and the requested phase budgets.

use std::fmt::Write;

use recant_mir::ir::Module;

use crate::adiabatic_emit::push_json_escaped;
use crate::equiv::{self, EquivMismatch, OpticalEligibility, Targets};
use crate::multiarch_report::{MultiArchReport, finite, markdown_text};
use crate::optical::ClementsMesh;
use crate::timing::{
    AdiabaticPhaseLoad, OpticalTiming, PhaseLoadBudget, TimingError, VerilogTiming,
    analyze_optical, analyze_verilog, verified_phase_load,
};

/// Version of the stable JSON interchange format.
pub const NETLIST_SIGNOFF_SCHEMA_VERSION: &str = "1.0.0";

/// Combined result of functional, structural and budget checks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SignoffVerdict {
    /// All applicable checks succeeded.
    Pass,
    /// Diagnostic reasons in target and phase order.
    Fail(Vec<String>),
}

/// Timing data for the same lowered targets as the resource report.
#[derive(Clone, Debug, PartialEq)]
pub struct NetlistTiming {
    /// Forward and reverse gate graph.
    pub verilog: VerilogTiming,
    /// Four power clocks.
    pub lal2: AdiabaticPhaseLoad,
    /// Eight power clocks.
    pub s2lal: AdiabaticPhaseLoad,
    /// Structural mesh timing independent of functional eligibility.
    pub optical: OpticalTiming,
}

impl NetlistTiming {
    fn analyze(targets: &Targets<'_>) -> Result<Self, TimingError> {
        let optical = match &targets.optical {
            OpticalEligibility::Eligible(mesh) => analyze_optical(mesh)?,
            OpticalEligibility::Ineligible { .. } => {
                let mesh =
                    ClementsMesh::from_circuit(&targets.circuit).map_err(TimingError::Optical)?;
                analyze_optical(&mesh)?
            }
        };
        Ok(Self {
            verilog: analyze_verilog(&targets.graph)?,
            lal2: verified_phase_load(&targets.lal2),
            s2lal: verified_phase_load(&targets.s2lal),
            optical,
        })
    }
}

/// A report remains renderable on verification or budget failure.
#[derive(Clone, Debug, PartialEq)]
pub struct NetlistSignoff {
    /// Requested top-level module, including on lowering failure.
    pub name: String,
    /// Verified resources and input coverage, or the first functional failure.
    pub equivalence: Result<MultiArchReport, EquivMismatch>,
    /// Absent when verification or timing analysis could not complete.
    pub timing: Option<NetlistTiming>,
    /// Requested inclusive limits on each family.
    pub budget: PhaseLoadBudget,
    /// Overall result, including all budget violations.
    pub verdict: SignoffVerdict,
}

/// Check the module using [`equiv::verify_module`]'s coverage policy.
/// Use [`PhaseLoadBudget::default`] for an unconstrained structural report.
pub fn build_netlist_signoff(
    module: &Module,
    width: usize,
    zero: &[usize],
    budget: PhaseLoadBudget,
) -> NetlistSignoff {
    let mut reasons = Vec::new();
    let mut timing = None;
    let equivalence = match equiv::verify_targets(module, width, zero) {
        Err(error) => {
            reasons.push(error.to_string());
            Err(error)
        }
        Ok((verification, targets)) => {
            match NetlistTiming::analyze(&targets) {
                Ok(metrics) => {
                    reasons.extend(metrics.lal2.violations(budget));
                    reasons.extend(metrics.s2lal.violations(budget));
                    timing = Some(metrics);
                }
                Err(error) => reasons.push(error.to_string()),
            }
            Ok(verification.report)
        }
    };
    NetlistSignoff {
        name: module.main.name.clone(),
        equivalence,
        timing,
        budget,
        verdict: if reasons.is_empty() {
            SignoffVerdict::Pass
        } else {
            SignoffVerdict::Fail(reasons)
        },
    }
}

fn strings(out: &mut String, items: &[impl AsRef<str>]) {
    out.push('[');
    for (index, item) in items.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        push_json_escaped(out, item.as_ref());
    }
    out.push(']');
}

fn ratio(value: Option<f64>) -> String {
    value.map(finite).unwrap_or_else(|| "null".into())
}

fn markdown_finite(value: f64) -> String {
    if value.is_finite() {
        value.to_string()
    } else {
        "unavailable".into()
    }
}

fn phase_json(out: &mut String, load: &AdiabaticPhaseLoad) {
    let _ = write!(
        out,
        "{{\"stage_depth\":{},\"min_phase_load\":{},\"max_phase_load\":{},\"imbalance_ratio\":{},\"empty_phases\":",
        load.stage_depth,
        load.min_phase_load,
        load.max_phase_load,
        ratio(load.imbalance_ratio)
    );
    strings(out, &load.empty_phases);
    out.push_str(",\"phases\":[");
    for (index, phase) in load.phases.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        out.push_str("{\"phase\":");
        push_json_escaped(out, phase.phase);
        let _ = write!(
            out,
            ",\"gate_count\":{},\"total_fets\":{}}}",
            phase.gate_count, phase.total_fets
        );
    }
    out.push_str("]}");
}

fn timing_json(out: &mut String, timing: &NetlistTiming) {
    let v = &timing.verilog;
    let _ = write!(
        out,
        "{{\"verilog\":{{\"critical_path_depth\":{},\"gate_count\":{},\"max_fanout\":{},\"mean_fanout\":{},\
         \"wire_fanout\":[",
        v.critical_path_depth,
        v.gate_count,
        v.max_fanout,
        finite(v.mean_fanout),
    );
    for (index, loads) in v.wire_fanout.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        let _ = write!(out, "{loads}");
    }
    out.push_str("],\"fanout_histogram\":{");
    for (index, (fanout, count)) in v.fanout_histogram.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        let _ = write!(out, "\"{fanout}\":{count}");
    }
    out.push_str("}},\"2LAL\":");
    phase_json(out, &timing.lal2);
    out.push_str(",\"S2LAL\":");
    phase_json(out, &timing.s2lal);
    let m = &timing.optical;
    let _ = write!(
        out,
        ",\"optical\":{{\"column_depth\":{},\"mzi_count\":{},\"beam_splitters\":{},\"phase_shifters\":{},\
         \"max_path_stages\":{},\"analytical\":{{\"status\":\"[I] UNCALIBRATED\",\
         \"propagation_latency_s\":{},\"tuning_energy_j\":{}}}}}}}",
        m.column_depth,
        m.mzi_count,
        m.beam_splitters,
        m.phase_shifters,
        m.max_path_stages,
        finite(m.propagation_latency_s),
        finite(m.tuning_energy_j)
    );
}

impl NetlistSignoff {
    fn outcome(&self) -> (&'static str, &[String]) {
        match &self.verdict {
            SignoffVerdict::Pass => ("Pass", &[]),
            SignoffVerdict::Fail(reasons) => ("Fail", reasons),
        }
    }

    /// Stable RFC 8259 JSON with explicit nulls for absent or nonfinite data.
    pub fn to_json(&self) -> String {
        let (verdict, reasons) = self.outcome();
        let mut out =
            format!("{{\"schema_version\":\"{NETLIST_SIGNOFF_SCHEMA_VERSION}\",\"name\":");
        push_json_escaped(&mut out, &self.name);
        let _ = write!(out, ",\"verdict\":\"{verdict}\",\"reasons\":");
        strings(&mut out, reasons);
        let _ = write!(
            out,
            ",\"budget\":{{\"max_imbalance_ratio\":{},\"max_phase_fets\":{}}},\"equivalence_passed\":{},\"resources\":",
            ratio(self.budget.max_imbalance_ratio),
            self.budget
                .max_phase_fets
                .map_or_else(|| "null".into(), |n| n.to_string()),
            self.equivalence.is_ok()
        );
        match &self.equivalence {
            Ok(report) => out.push_str(report.to_json().trim_end()),
            Err(_) => out.push_str("null"),
        }
        out.push_str(",\"timing\":");
        if let Some(timing) = &self.timing {
            timing_json(&mut out, timing);
        } else {
            out.push_str("null");
        }
        out.push_str("}\n");
        out
    }

    /// Human-readable summary, including eligibility and replay coverage.
    pub fn to_markdown(&self) -> String {
        let (verdict, reasons) = self.outcome();
        let mut out = format!(
            "# Netlist signoff for {}\n\n**{verdict}**\n\n",
            markdown_text(&self.name)
        );
        for reason in reasons {
            let _ = writeln!(out, "- {}", markdown_text(reason));
        }
        if !reasons.is_empty() {
            out.push('\n');
        }
        let equivalence = if self.equivalence.is_ok() {
            "Pass"
        } else {
            "Fail"
        };
        let _ = writeln!(
            out,
            "Cross-target equivalence for eligible targets — {equivalence}.\n"
        );
        if let Ok(report) = &self.equivalence {
            out.push_str(&report.to_markdown());
        }
        let Some(timing) = &self.timing else {
            return out;
        };
        let v = &timing.verilog;
        let _ = writeln!(
            out,
            "\n## Timing\n\n| Gate levels | Gates | Max fanout | Mean fanout |\n\
            |---:|---:|---:|---:|\n| {} | {} | {} | {} |\n",
            v.critical_path_depth,
            v.gate_count,
            v.max_fanout,
            markdown_finite(v.mean_fanout)
        );
        let ratio_limit = self
            .budget
            .max_imbalance_ratio
            .map_or_else(|| "unlimited".into(), markdown_finite);
        let fet_limit = self
            .budget
            .max_phase_fets
            .map_or_else(|| "unlimited".into(), |n| n.to_string());
        let _ = writeln!(
            out,
            "Power-clock limits are {fet_limit} FETs per phase and {ratio_limit} for max / min. Phase loads use stage indices modulo four for 2LAL and modulo eight for S2LAL.\n"
        );
        out.push_str("| Family | Stages | Min FETs | Max FETs | Max / min | Empty clocks |\n|---|---:|---:|---:|---:|---|\n");
        for load in [&timing.lal2, &timing.s2lal] {
            let _ = writeln!(
                out,
                "| {} | {} | {} | {} | {} | {} |",
                load.family.as_str(),
                load.stage_depth,
                load.min_phase_load,
                load.max_phase_load,
                load.imbalance_ratio
                    .map_or_else(|| "undefined".into(), markdown_finite),
                load.empty_phases.join(", ")
            );
        }
        out.push_str("\n| Family | Power clock | Gates | FET load |\n|---|---|---:|---:|\n");
        for load in [&timing.lal2, &timing.s2lal] {
            for p in &load.phases {
                let _ = writeln!(
                    out,
                    "| {} | {} | {} | {} |",
                    load.family.as_str(),
                    p.phase,
                    p.gate_count,
                    p.total_fets
                );
            }
        }
        let m = &timing.optical;
        let _ = writeln!(
            out,
            "\n| MZI columns | MZIs | Beam splitters | Phase shifters | Longest path (stages) |\n\
            |---:|---:|---:|---:|---:|\n| {} | {} | {} | {} | {} |\n",
            m.column_depth, m.mzi_count, m.beam_splitters, m.phase_shifters, m.max_path_stages
        );
        let estimate = |value: f64| {
            if value.is_finite() {
                format!("{value:.6e}")
            } else {
                "unavailable".into()
            }
        };
        let _ = writeln!(
            out,
            "[I] UNCALIBRATED optical propagation latency {} s and heater energy {} J during flight. The model assumes a group index of 4.2 and 15 mW per MZI.",
            estimate(m.propagation_latency_s),
            estimate(m.tuning_energy_j)
        );
        out
    }
}
