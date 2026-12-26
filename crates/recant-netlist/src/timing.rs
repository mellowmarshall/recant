//! Gate delay in levels, power-clock loading and Clements propagation.
//!
//! Logical CMOS validation still uses four tags for both families. Power
//! clocks index the full stage number, so S2LAL separates successive groups
//! of four stages on two distinct sets of supply rails.

use std::collections::BTreeMap;
use std::fmt;

use recant_spice::lal2_chain::Op;

use crate::adiabatic::{AdiabaticError, AdiabaticFamily, AdiabaticNetlist};
use crate::adiabatic_verify;
use crate::gates::{Bit, Gate};
use crate::netlist::Netlist;
use crate::optical::{ClementsMesh, MZI_PITCH_CM, MziKind};

/// A structural failure prevents reporting a misleading depth or load.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TimingError {
    /// At least one component of the gate graph is cyclic.
    CombinationalCycle,
    /// Malformed gate, wire reference or port.
    InvalidGraph(String),
    /// Failed stage, connectivity or metrics check.
    Adiabatic(AdiabaticError),
    /// Malformed optical column or rail.
    Optical(String),
}

impl fmt::Display for TimingError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::CombinationalCycle => write!(f, "combinational cycle"),
            Self::InvalidGraph(reason) => write!(f, "gate graph: {reason}"),
            Self::Adiabatic(error) => error.fmt(f),
            Self::Optical(reason) => write!(f, "optical mesh: {reason}"),
        }
    }
}

impl std::error::Error for TimingError {}

/// Unbuffered bit graph underlying the structural Verilog.
#[derive(Clone, Debug, PartialEq)]
pub struct VerilogTiming {
    /// Longest path to a forward or restored output. Rail swaps are free.
    pub critical_path_depth: usize,
    /// All operation nodes in the graph, excluding primary inputs.
    pub gate_count: usize,
    /// Gate input pins plus exposed output bits, indexed by graph node.
    pub wire_fanout: Vec<usize>,
    /// Number of wires at each fanout, including unused wires.
    pub fanout_histogram: BTreeMap<usize, usize>,
    /// Greatest number of loads on a single wire.
    pub max_fanout: usize,
    /// Mean over all node outputs, zero for a constant graph.
    pub mean_fanout: f64,
}

/// Compute levels with a topological traversal, independently of node order.
/// Check even components that do not reach any output for cycles.
pub fn analyze_verilog(net: &Netlist) -> Result<VerilogTiming, TimingError> {
    let nodes = &net.graph.nodes;
    let mut readers = vec![Vec::new(); nodes.len()];
    let mut pending = vec![0usize; nodes.len()];
    let mut depth = vec![0usize; nodes.len()];
    let mut ready = Vec::new();
    let mut gate_count = 0;
    let missing = |id: usize| TimingError::InvalidGraph(format!("unknown wire {id}"));
    for (i, node) in nodes.iter().enumerate() {
        match &node.gate {
            Gate::Input { var, bit } => {
                if *var >= net.vars.len() || *bit >= net.width {
                    return Err(TimingError::InvalidGraph(format!("invalid input {i}")));
                }
            }
            Gate::Op { op, ins } => {
                if matches!(op, Op::Select(_)) || ins.len() != op.arity() {
                    return Err(TimingError::InvalidGraph(format!("invalid gate {i}")));
                }
                gate_count += 1;
                depth[i] = 1;
                for &pin in ins {
                    if let Bit::Node { id, .. } = pin {
                        readers.get_mut(id).ok_or_else(|| missing(id))?.push(i);
                        pending[i] += 1;
                    }
                }
            }
        }
        if pending[i] == 0 {
            ready.push(i);
        }
    }
    let mut visited = 0;
    while let Some(source) = ready.pop() {
        visited += 1;
        for &sink in &readers[source] {
            depth[sink] = depth[sink].max(depth[source] + 1);
            pending[sink] -= 1;
            if pending[sink] == 0 {
                ready.push(sink);
            }
        }
    }
    if visited != nodes.len() {
        return Err(TimingError::CombinationalCycle);
    }
    let mut wire_fanout: Vec<_> = readers.iter().map(Vec::len).collect();
    let mut critical_path_depth = 0;
    for output in net.outputs() {
        if let Bit::Node { id, .. } = output {
            *wire_fanout.get_mut(id).ok_or_else(|| missing(id))? += 1;
            critical_path_depth = critical_path_depth.max(depth[id]);
        }
    }
    let mut fanout_histogram = BTreeMap::new();
    for &loads in &wire_fanout {
        *fanout_histogram.entry(loads).or_default() += 1;
    }
    Ok(VerilogTiming {
        critical_path_depth,
        gate_count,
        max_fanout: wire_fanout.iter().copied().max().unwrap_or(0),
        mean_fanout: wire_fanout.iter().sum::<usize>() as f64 / nodes.len().max(1) as f64,
        wire_fanout,
        fanout_histogram,
    })
}

pub(crate) fn power_clocks(family: AdiabaticFamily) -> &'static [&'static str] {
    match family {
        AdiabaticFamily::Lal2 => &["ph1", "ph2", "ph3", "ph4"],
        AdiabaticFamily::S2lal => &["ph1", "ph2", "ph3", "ph4", "ph5", "ph6", "ph7", "ph8"],
    }
}

/// One physical power-clock load.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PhaseLoad {
    /// Supply pin in the verification harness.
    pub phase: &'static str,
    /// Cells assigned to this phase, including rail swaps.
    pub gate_count: u64,
    /// NMOS plus PMOS devices, one unit of capacitive load per device.
    pub total_fets: u64,
}

/// Supply loading and balance across an entire pipeline.
#[derive(Clone, Debug, PartialEq)]
pub struct AdiabaticPhaseLoad {
    /// Clock and cell library.
    pub family: AdiabaticFamily,
    /// Active stages excluding the primary input stage.
    pub stage_depth: usize,
    /// All power clocks in order, starting with stage zero on ph1.
    pub phases: Vec<PhaseLoad>,
    /// Least FET load, including unused phases.
    pub min_phase_load: u64,
    /// Greatest FET load.
    pub max_phase_load: u64,
    /// Supplies with zero devices, including wiring-only phases.
    pub empty_phases: Vec<&'static str>,
    /// Largest divided by smallest load, undefined for a zero minimum.
    pub imbalance_ratio: Option<f64>,
}

/// Inclusive limits applied independently to each CMOS family.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PhaseLoadBudget {
    /// Finite and at least one. A zero-load phase fails a requested limit.
    pub max_imbalance_ratio: Option<f64>,
    /// Maximum transistor load allowed on any power clock.
    pub max_phase_fets: Option<u64>,
}

impl AdiabaticPhaseLoad {
    /// List all invalid or exceeded limits in deterministic order.
    pub fn violations(&self, budget: PhaseLoadBudget) -> Vec<String> {
        let family = self.family.as_str();
        let mut reasons = Vec::new();
        if let Some(limit) = budget.max_imbalance_ratio {
            if !limit.is_finite() || limit < 1.0 {
                reasons.push(format!("{family} needs a finite imbalance limit >= 1"));
            } else if let Some(ratio) = self.imbalance_ratio {
                if !ratio.is_finite() || ratio > limit {
                    reasons.push(format!("{family} imbalance {ratio} exceeds {limit}"));
                }
            } else {
                reasons.push(format!(
                    "{family} imbalance undefined with empty phases {}",
                    self.empty_phases.join(", ")
                ));
            }
        }
        if let Some(limit) = budget.max_phase_fets {
            for phase in &self.phases {
                if phase.total_fets > limit {
                    reasons.push(format!(
                        "{family} {} load {} FETs exceeds {limit}",
                        phase.phase, phase.total_fets
                    ));
                }
            }
        }
        reasons
    }
}

/// Validate the logical pipeline before assigning physical power clocks.
pub fn analyze_adiabatic(net: &AdiabaticNetlist) -> Result<AdiabaticPhaseLoad, TimingError> {
    adiabatic_verify::verify(net).map_err(TimingError::Adiabatic)?;
    Ok(verified_phase_load(net))
}

pub(crate) fn verified_phase_load(net: &AdiabaticNetlist) -> AdiabaticPhaseLoad {
    let clocks = power_clocks(net.family);
    let mut phases: Vec<_> = clocks
        .iter()
        .map(|&phase| PhaseLoad {
            phase,
            gate_count: 0,
            total_fets: 0,
        })
        .collect();
    for stage in &net.stages {
        let load = &mut phases[stage.index % clocks.len()];
        for cell in &stage.cells {
            load.gate_count += 1;
            load.total_fets += cell.kind.transistor_count(net.family);
        }
    }
    let loads = phases.iter().map(|p| p.total_fets);
    let min_phase_load = loads.clone().min().unwrap_or(0);
    let max_phase_load = loads.max().unwrap_or(0);
    let empty_phases = phases
        .iter()
        .filter(|p| p.total_fets == 0)
        .map(|p| p.phase)
        .collect();
    AdiabaticPhaseLoad {
        family: net.family,
        stage_depth: net.terminal_stage(),
        phases,
        min_phase_load,
        max_phase_load,
        empty_phases,
        imbalance_ratio: (min_phase_load != 0)
            .then(|| max_phase_load as f64 / min_phase_load as f64),
    }
}

/// Optical structure and silicon propagation estimates, excluding conversion.
#[derive(Clone, Debug, PartialEq)]
pub struct OpticalTiming {
    /// Cascaded columns containing at least one MZI.
    pub column_depth: usize,
    /// Occupied MZI sites.
    pub mzi_count: usize,
    /// Two directional couplers per populated MZI.
    pub beam_splitters: usize,
    /// Internal theta and external phi per populated MZI.
    pub phase_shifters: usize,
    /// Longest optical path through coupled ports, in MZI stages.
    pub max_path_stages: usize,
    /// [I] UNCALIBRATED time of flight across all active columns, seconds.
    pub propagation_latency_s: f64,
    /// [I] UNCALIBRATED heater energy over that flight time, joules.
    pub tuning_energy_j: f64,
}

/// Follow optical paths across disjoint cells. Static swaps cross the paths,
/// controlled couplers admit either route, and O-E-O re-injection starts a
/// fresh path. Control wires do not carry the optical field between cells.
/// The analytical proxy uses the silicon preset (group index 4.2 and
/// 15 mW tuning power per MZI) and the mesh scheduler's column pitch.
pub fn analyze_optical(mesh: &ClementsMesh) -> Result<OpticalTiming, TimingError> {
    let mut paths = BTreeMap::new();
    let mut column_depth = 0;
    let mut mzi_count = 0;
    let mut max_path_stages = 0;
    for (index, column) in mesh.columns.iter().enumerate() {
        let invalid = || TimingError::Optical(format!("invalid column {index}"));
        if column.index != index {
            return Err(invalid());
        }
        let mut used = std::collections::BTreeSet::new();
        column_depth += usize::from(!column.mzis.is_empty());
        mzi_count += column.mzis.len();
        for cell in &column.mzis {
            let (a, b) = (cell.rail_a, cell.rail_b);
            if cell.column != index
                || a / 2 >= mesh.total_bits
                || b / 2 >= mesh.total_bits
                || !used.insert(a)
                || !used.insert(b)
                || !cell.theta.is_finite()
                || !cell.phi.is_finite()
                || cell
                    .control
                    .is_some_and(|c| c >= mesh.total_bits || c == a / 2 || c == b / 2)
            {
                return Err(invalid());
            }
            let left = paths.get(&a).copied().unwrap_or(0) + 1;
            let right = paths.get(&b).copied().unwrap_or(0) + 1;
            let longest = left.max(right);
            max_path_stages = max_path_stages.max(longest);
            let (out_a, out_b) = match cell.kind {
                MziKind::Not | MziKind::Swap => (right, left),
                _ => (longest, longest),
            };
            paths.insert(a, out_a);
            paths.insert(b, out_b);
        }
        for sink in &column.absorbers {
            let rail = sink.bit.checked_mul(2).ok_or_else(invalid)?;
            if sink.column != index
                || sink.bit >= mesh.total_bits
                || !used.insert(rail)
                || !used.insert(rail + 1)
            {
                return Err(invalid());
            }
            paths.remove(&rail);
            paths.remove(&(rail + 1));
        }
    }
    let propagation_latency_s = column_depth as f64 * MZI_PITCH_CM * 0.01 * 4.2 / 299_792_458.0;
    Ok(OpticalTiming {
        column_depth,
        mzi_count,
        beam_splitters: 2 * mzi_count,
        phase_shifters: 2 * mzi_count,
        max_path_stages,
        propagation_latency_s,
        tuning_energy_j: mzi_count as f64 * 0.015 * propagation_latency_s,
    })
}
