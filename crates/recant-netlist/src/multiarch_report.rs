//! Deterministic structural counts and analytical proxies for one verified module.
//!
//! Both CMOS simulators use complementary Boolean pairs. The family cell
//! tables already price 2LAL's two physical rails and S2LAL's four (two
//! symbols with complementary rails). A routing-only inversion costs no
//! transistors. The rail count is a unit-load capacitance proxy, excluding
//! clocks and supplies. It does not predict physical capacitance or energy.

use std::fmt::Write;

use recant_mir::ir::Module;

use crate::adiabatic::{AdiabaticFamily, AdiabaticNetlist};
use crate::adiabatic_emit::{push_json_escaped, to_spice};
use crate::adiabatic_verify::AdiabaticReport;
use crate::equiv::{
    Coverage, EquivMismatch, OpticalEligibility, gates::logical_depth, verify_module,
};
use crate::optical::{RevCircuit, RevGateCounts};

/// Verify the module and return just the comparison report.
pub fn generate(
    module: &Module,
    width: usize,
    zero: &[usize],
) -> Result<MultiArchReport, EquivMismatch> {
    Ok(verify_module(module, width, zero)?.report)
}

/// Reversible logical circuit and its companion scheduled Verilog emission.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GateResources {
    /// Primitive counts for the forward computation including scratch cleanup.
    pub counts: RevGateCounts,
    /// Zero-initialized store bits plus scratch bits.
    pub ancilla_wires: usize,
    /// Earliest disjoint-wire schedule, one layer per primitive.
    pub depth: usize,
    /// All lines in the structural emission.
    pub verilog_lines: usize,
    /// Module definitions, including the cell library.
    pub verilog_modules: usize,
}

impl GateResources {
    pub(crate) fn new(circuit: &RevCircuit, verilog: &str) -> Self {
        Self {
            counts: circuit.gate_counts,
            ancilla_wires: circuit.ancilla_bits,
            depth: logical_depth(circuit),
            verilog_lines: verilog.lines().count(),
            verilog_modules: verilog
                .lines()
                .filter(|line| line.starts_with("module "))
                .count(),
        }
    }
}

/// Four-phase resource counts for one family.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CmosResources {
    /// Recounted cells, transistors, stages, wires and phase histogram.
    pub verified: AdiabaticReport,
    /// Physical signal nodes assuming one unit of load per rail.
    pub switching_nodes: usize,
    /// Top-level definitions in the emitted SPICE deck.
    pub spice_subcircuits: usize,
    /// Subcircuit instances in that deck.
    pub spice_instances: usize,
}

impl CmosResources {
    pub(crate) fn new(net: &AdiabaticNetlist, verified: AdiabaticReport) -> Self {
        let spice = to_spice(net);
        let rails = match verified.family {
            AdiabaticFamily::Lal2 => 2,
            AdiabaticFamily::S2lal => 4,
        };
        Self {
            switching_nodes: rails * verified.wires,
            spice_subcircuits: spice
                .lines()
                .filter(|line| line.starts_with(".subckt "))
                .count(),
            spice_instances: spice.lines().filter(|line| line.starts_with('X')).count(),
            verified,
        }
    }

    /// Phase balance means adjacent phases and aligned, reachable terminal
    /// outputs. Phase populations need not be equal.
    pub fn phase_balance_verified(&self) -> bool {
        self.verified.all_outputs_reachable
            && self.verified.phase_histogram.iter().sum::<u64>() == self.verified.cells
    }

    fn json(&self, out: &mut String) {
        let v = self.verified;
        let [a, b, c, d] = v.phase_histogram;
        let _ = write!(
            out,
            "{{\"transistors\":{},\"stages\":{},\"depth\":{},\"cells\":{},\"logical_wires\":{},\
            \"phase_histogram\":[{a},{b},{c},{d}],\"phase_balance_verified\":{},\
            \"switching_node_proxy\":{},\"spice_subcircuits\":{},\"spice_instances\":{}}}",
            v.transistors,
            v.stages,
            v.depth,
            v.cells,
            v.wires,
            self.phase_balance_verified(),
            self.switching_nodes,
            self.spice_subcircuits,
            self.spice_instances
        );
    }
}

/// Ideal Clements mesh counts and numerical round-trip quality.
#[derive(Clone, Debug, PartialEq)]
pub struct OpticalResources {
    /// Optical modes N, including both rails of every ancilla.
    pub modes: usize,
    /// Scheduled 2x2 interferometers.
    pub mzis: usize,
    /// Cascaded MZI columns.
    pub depth: usize,
    /// Minimum normalized squared overlap of each input with its coherent
    /// inverse after forward propagation. This is a sampled state fidelity.
    pub min_fidelity: f64,
    /// Largest absolute field error over all input rails and vectors.
    pub max_amp_error: f64,
}

/// Comparable resource metrics and the input coverage supporting them.
#[derive(Clone, Debug, PartialEq)]
pub struct MultiArchReport {
    /// Top-level module.
    pub name: String,
    /// Bits per store word.
    pub width: usize,
    /// Number of forward and reverse cases per included target.
    pub vectors: usize,
    /// Enumeration or seed for replay.
    pub coverage: Coverage,
    /// Reversible logic and Verilog.
    pub gates: GateResources,
    /// Dual-rail 2LAL device model.
    pub lal2: CmosResources,
    /// Quad-rail S2LAL device model.
    pub s2lal: CmosResources,
    /// Optical metrics or a reason for exclusion.
    pub optical: OpticalEligibility,
}

pub(crate) fn finite(value: f64) -> String {
    if value.is_finite() {
        value.to_string()
    } else {
        "null".into()
    }
}

pub(crate) fn markdown_text(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('|', "&#124;")
        .replace(['\r', '\n'], " ")
}

impl MultiArchReport {
    /// Stable RFC 8259 JSON. Nonfinite metrics are represented by null.
    pub fn to_json(&self) -> String {
        let mut out = String::from("{\"name\":");
        push_json_escaped(&mut out, &self.name);
        let _ = write!(
            out,
            ",\"width\":{},\"vectors\":{},\"coverage\":",
            self.width, self.vectors
        );
        match self.coverage {
            Coverage::Exhaustive => out.push_str("\"exhaustive\""),
            Coverage::Seeded(seed) => {
                let _ = write!(out, "\"seeded\",\"seed\":\"{seed}\"");
            }
        }
        let g = &self.gates;
        let c = g.counts;
        let _ = write!(
            out,
            ",\"structural\":{{\"gates\":{{\"total\":{},\"toffoli\":{},\"cnot\":{},\"not\":{},\
            \"swap\":{},\"fredkin\":{},\"ancilla_wires\":{},\"logical_depth\":{},\
            \"verilog_lines\":{},\"verilog_modules\":{}}},\"2LAL_dual_rail\":",
            c.total(),
            c.toffoli,
            c.cnot,
            c.not,
            c.swap,
            c.fredkin,
            g.ancilla_wires,
            g.depth,
            g.verilog_lines,
            g.verilog_modules
        );
        self.lal2.json(&mut out);
        out.push_str(",\"S2LAL_quad_rail\":");
        self.s2lal.json(&mut out);
        out.push_str(",\"optical\":{");
        match &self.optical {
            OpticalEligibility::Ineligible { reason } => {
                out.push_str("\"eligible\":false,\"reason\":");
                push_json_escaped(&mut out, reason);
            }
            OpticalEligibility::Eligible(m) => {
                let _ = write!(
                    out,
                    "\"eligible\":true,\"modes\":{},\"mzis\":{},\"depth\":{},\
                    \"simulated_min_roundtrip_fidelity\":{},\"max_amplitude_error\":{}",
                    m.modes,
                    m.mzis,
                    m.depth,
                    finite(m.min_fidelity),
                    finite(m.max_amp_error)
                );
            }
        }
        out.push_str("}},\"analytical\":{\"switching_node_proxy\":\"one unit load per physical signal rail\"}}\n");
        out
    }

    /// Side-by-side Markdown with structural, analytical, and simulation labels.
    pub fn to_markdown(&self) -> String {
        let g = &self.gates;
        let c = g.counts;
        let (a, b) = (&self.lal2, &self.s2lal);
        let (x, y) = (a.verified, b.verified);
        let coverage = match self.coverage {
            Coverage::Exhaustive => "exhaustive".into(),
            Coverage::Seeded(seed) => format!("seed {seed}"),
        };
        let mut out = format!(
            "## Hardware resources for {}\n\n{}-bit words, {} forward and reverse vectors ({coverage}).\n\n\
             | Structural metric | Gates / Verilog | 2LAL dual-rail | S2LAL quad-rail | Clements MZI |\n\
             |---|---:|---:|---:|---:|\n",
            markdown_text(&self.name),
            self.width,
            self.vectors
        );
        let optical_depth = match &self.optical {
            OpticalEligibility::Eligible(m) => m.depth.to_string(),
            OpticalEligibility::Ineligible { .. } => "—".into(),
        };
        let _ = writeln!(
            out,
            "| Depth (logical layers / active stages / columns) | {} | {} | {} | {optical_depth} |",
            g.depth, x.depth, y.depth
        );
        let _ = writeln!(out, "| Reversible gates | {} | — | — | — |", c.total());
        let _ = writeln!(
            out,
            "| Toffoli / CNOT / NOT / SWAP / Fredkin | {} / {} / {} / {} / {} | — | — | — |",
            c.toffoli, c.cnot, c.not, c.swap, c.fredkin
        );
        let _ = writeln!(out, "| Ancilla wires | {} | — | — | — |", g.ancilla_wires);
        let _ = writeln!(
            out,
            "| Verilog lines / modules | {} / {} | — | — | — |",
            g.verilog_lines, g.verilog_modules
        );
        let _ = writeln!(
            out,
            "| Transistors | — | {} | {} | — |",
            x.transistors, y.transistors
        );
        let _ = writeln!(
            out,
            "| Stages including input | — | {} | {} | — |",
            x.stages, y.stages
        );
        let _ = writeln!(
            out,
            "| Cells / logical wires | — | {} / {} | {} / {} | — |",
            x.cells, x.wires, y.cells, y.wires
        );
        let _ = writeln!(
            out,
            "| Cells by phase 0–3 | — | {:?} | {:?} | — |",
            x.phase_histogram, y.phase_histogram
        );
        let _ = writeln!(
            out,
            "| Phase balance verified | — | {} | {} | — |",
            a.phase_balance_verified(),
            b.phase_balance_verified()
        );
        let _ = writeln!(
            out,
            "| SPICE subcircuits / instances | — | {} / {} | {} / {} | — |",
            a.spice_subcircuits, a.spice_instances, b.spice_subcircuits, b.spice_instances
        );
        let _ = writeln!(
            out,
            "| Switching nodes (analytical proxy) | — | {} | {} | — |",
            a.switching_nodes, b.switching_nodes
        );
        match &self.optical {
            OpticalEligibility::Eligible(m) => {
                let _ = writeln!(
                    out,
                    "| Eligible modes N / MZIs | — | — | — | {} / {} |",
                    m.modes, m.mzis
                );
                let _ = writeln!(
                    out,
                    "\nSimulated minimum optical round-trip fidelity {} with maximum amplitude error {}.",
                    finite(m.min_fidelity),
                    finite(m.max_amp_error)
                );
            }
            OpticalEligibility::Ineligible { reason } => {
                let _ = writeln!(
                    out,
                    "\nOptical comparison ineligible due to {}.",
                    markdown_text(reason)
                );
            }
        }
        out.push_str("\nThe analytical capacitance proxy assigns one unit load per physical signal rail. Phase balance checks adjacent stages and aligned outputs.\n");
        out
    }
}
