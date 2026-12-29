#![doc = "First-class bijective R4LAL-2W 4-phase dual-rail adiabatic netlist types and forward/reverse simulation."]

use std::collections::BTreeMap;
use std::fmt;

use crate::adiabatic::ClockPhase;
use crate::r4lal_verify::check_bijective_invariants;

#[doc = "Bijective R4LAL-2W reversible 4-phase standard cell primitive."]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum R4lalCellKind {
    #[doc = "1-bit dual-rail bidirectional adiabatic buffer with active downstream recovery (12 FETs)."]
    Buf,
    #[doc = "1-bit clocked dual-rail bidirectional adiabatic inverter (12 FETs)."]
    Inv,
    #[doc = "2-bit crossed dual-rail bidirectional swap stage (24 FETs)."]
    Swap,
    #[doc = "2-bit bijective CNOT `(c, t) -> (c, c ^ t)` with active reverse recovery (40 FETs)."]
    Cnot,
    #[doc = "3-bit bijective Toffoli `(c1, c2, t) -> (c1, c2, t ^ (c1 & c2))` (60 FETs)."]
    Toffoli,
    #[doc = "3-bit bijective Fredkin `(c, a, b) -> (c, c?b:a, c?a:b)` (68 FETs)."]
    Fredkin,
    #[doc = "3-bit bijective Cuccaro MAJ `(a, b, c) -> (MAJ(a,b,c), a^b, a^c)` (100 FETs)."]
    CuccaroMaj,
}

impl R4lalCellKind {
    #[doc = "All supported bijective R4LAL-2W standard cell kinds."]
    pub const ALL: [Self; 7] = [
        Self::Buf,
        Self::Inv,
        Self::Swap,
        Self::Cnot,
        Self::Toffoli,
        Self::Fredkin,
        Self::CuccaroMaj,
    ];

    #[doc = "Canonical cell name shared across SPICE `.subckt`, Verilog, and A-STA."]
    pub const fn cell_name(self) -> &'static str {
        match self {
            Self::Buf => "r4lal2w_buf",
            Self::Inv => "r4lal2w_inv",
            Self::Swap => "r4lal2w_swap",
            Self::Cnot => "r4lal2w_cnot",
            Self::Toffoli => "r4lal2w_toffoli",
            Self::Fredkin => "r4lal2w_fredkin",
            Self::CuccaroMaj => "r4lal2w_cuccaro_maj",
        }
    }

    #[doc = "Dual-rail input wire arity (equals `output_arity` because every cell is bijective)."]
    pub const fn input_arity(self) -> usize {
        match self {
            Self::Buf | Self::Inv => 1,
            Self::Swap | Self::Cnot => 2,
            Self::Toffoli | Self::Fredkin | Self::CuccaroMaj => 3,
        }
    }

    #[doc = "Dual-rail output wire arity (equals `input_arity`)."]
    pub const fn output_arity(self) -> usize {
        self.input_arity()
    }

    #[doc = "Exact MOSFET count emitted in the GF180MCU R4LAL-2W `.subckt` for this cell."]
    pub const fn transistor_count(self) -> u64 {
        match self {
            Self::Buf | Self::Inv => 12,
            Self::Swap => 24,
            Self::Cnot => 40,
            Self::Toffoli => 60,
            Self::Fredkin => 68,
            Self::CuccaroMaj => 100,
        }
    }
}

#[doc = "Phase-tagged and bit-lane-tagged dual-rail signal wire in an R4LAL-2W netlist."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct R4lalWire {
    #[doc = "Dense wire identifier."]
    pub id: usize,
    #[doc = "Assigned horizontal bit-slice lane."]
    pub bit_lane: usize,
    #[doc = "Pipeline stage index (`0` for primary inputs)."]
    pub stage: usize,
    #[doc = "Assigned 4-phase clock tag (`stage % 4`)."]
    pub phase: ClockPhase,
    #[doc = "True if this wire carries a zero-initialized or internal scratch signal."]
    pub is_ancilla: bool,
}

#[doc = "Single bijective R4LAL-2W cell instance owning disjoint `(lane, stage)` slots."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct R4lalCell {
    #[doc = "Dense cell identifier."]
    pub id: usize,
    #[doc = "Cell primitive kind."]
    pub kind: R4lalCellKind,
    #[doc = "Primary bit lane (`lanes[0]`)."]
    pub bit_lane: usize,
    #[doc = "All distinct bit lanes occupied by this cell in port order."]
    pub lanes: Vec<usize>,
    #[doc = "Pipeline stage index (`>= 1`)."]
    pub stage: usize,
    #[doc = "Clock phase (`ClockPhase::from_stage(stage)`)."]
    pub phase: ClockPhase,
    #[doc = "Input wire IDs (each at `stage - 1` on `lanes[i]`)."]
    pub inputs: Vec<usize>,
    #[doc = "Output wire IDs (each at `stage` on `lanes[i]`)."]
    pub outputs: Vec<usize>,
}

#[doc = "Wire collapse metrics comparing horizontal bit-lane abutment vs flat bottom-bus routing."]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct R4lalWireCollapse {
    #[doc = "Total dual-rail inter-stage net connections in a flat bottom-bus architecture."]
    pub flat_bus_connections: usize,
    #[doc = "Connections resolved by direct edge-to-edge same-lane abutment."]
    pub abutted_local_connections: usize,
    #[doc = "Cross-lane inter-bit connections routed in vertical channels."]
    pub cross_lane_connections: usize,
    #[doc = "Physical single-rail wires in flat bottom-bus form (`2 * flat_bus_connections`)."]
    pub flat_bus_wires: usize,
    #[doc = "Physical single-rail channel wires remaining after bit abutment (`2 * cross_lane_connections`)."]
    pub routed_channel_wires: usize,
    #[doc = "Collapse factor (`flat_bus_wires / max(1, routed_channel_wires)`)."]
    pub collapse_ratio: f64,
}

#[doc = "Per-phase and overall structural metrics for an R4LAL-2W netlist."]
#[derive(Clone, Debug, Default, PartialEq)]
pub struct R4lalMetrics {
    #[doc = "Total pipeline stages including stage 0."]
    pub stage_count: usize,
    #[doc = "Active stage depth (`stage_count.saturating_sub(1)`)."]
    pub stage_depth: usize,
    #[doc = "Total bit lanes (`vars.len() * width + scratch_bits`)."]
    pub lane_count: usize,
    #[doc = "Total dual-rail wires."]
    pub wire_count: usize,
    #[doc = "Total cells across all active stages."]
    pub cell_count: u64,
    #[doc = "Total alignment buffers inserted."]
    pub buffer_count: u64,
    #[doc = "Reduced (commuting-inverse cancelled) logical gate operations excluding alignment buffers and swaps."]
    pub useful_logic_ops: u64,
    #[doc = "Total MOSFET count across all cells plus stage-0 regenerative cores."]
    pub transistor_count: u64,
    #[doc = "Active cell count per clock phase `[Phi0, Phi1, Phi2, Phi3]`."]
    pub phase_cells: [u64; 4],
    #[doc = "MOSFET count per clock phase `[Phi0, Phi1, Phi2, Phi3]`."]
    pub phase_fets: [u64; 4],
    #[doc = "Cell count breakdown by primitive kind."]
    pub kind_counts: BTreeMap<R4lalCellKind, u64>,
    #[doc = "Bit-abutted wire collapse metrics."]
    pub wire_collapse: R4lalWireCollapse,
}

#[doc = "Lowered bijective 4-phase R4LAL-2W dual-rail netlist ready for SPICE, Verilog, and A-STA."]
#[derive(Clone, Debug, PartialEq)]
pub struct R4lalNetlist {
    #[doc = "Top-level kernel or module name."]
    pub name: String,
    #[doc = "Store variable names in declaration order."]
    pub vars: Vec<String>,
    #[doc = "Word width in bits (`1..=32`)."]
    pub width: usize,
    #[doc = "Store variable indices constrained to start at 0."]
    pub zero_vars: Vec<usize>,
    #[doc = "All dual-rail wires indexed by `id`."]
    pub wires: Vec<R4lalWire>,
    #[doc = "All cells in deterministic stage-major order."]
    pub cells: Vec<R4lalCell>,
    #[doc = "Primary store input wire IDs at stage 0."]
    pub inputs: Vec<usize>,
    #[doc = "Primary store output wire IDs at terminal stage."]
    pub outputs: Vec<usize>,
    #[doc = "Internal scratch input wire IDs at stage 0 (fixed to 0)."]
    pub scratch_inputs: Vec<usize>,
    #[doc = "Internal scratch output wire IDs at terminal stage."]
    pub scratch_outputs: Vec<usize>,
    #[doc = "True only when scratch restoration to 0 has been verified across all valid inputs."]
    pub zero_garbage: bool,
    #[doc = "Number of scratch output bits observed non-zero (or unverified) at terminal stage."]
    pub dirty_scratch_bits: usize,
    #[doc = "Verified structural and wire-collapse metrics."]
    pub metrics: R4lalMetrics,
}

#[doc = "Typed error returned during R4LAL-2W lowering, verification, or simulation."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum R4lalError {
    #[doc = "Invalid input parameter, invariant violation, or source lowering error."]
    Invalid(String),
    #[doc = "Netlist exceeded structural stage, wire, or cell bounds."]
    LimitExceeded(&'static str),
}

impl fmt::Display for R4lalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Invalid(msg) => f.write_str(msg),
            Self::LimitExceeded(kind) => write!(f, "R4LAL-2W {kind} limit exceeded"),
        }
    }
}

impl std::error::Error for R4lalError {}

fn eval_cell_forward(cell: &R4lalCell, vals: &mut [bool]) {
    match cell.kind {
        R4lalCellKind::Buf => vals[cell.outputs[0]] = vals[cell.inputs[0]],
        R4lalCellKind::Inv => vals[cell.outputs[0]] = !vals[cell.inputs[0]],
        R4lalCellKind::Swap => {
            vals[cell.outputs[0]] = vals[cell.inputs[1]];
            vals[cell.outputs[1]] = vals[cell.inputs[0]];
        }
        R4lalCellKind::Cnot => {
            let c = vals[cell.inputs[0]];
            let t = vals[cell.inputs[1]];
            vals[cell.outputs[0]] = c;
            vals[cell.outputs[1]] = c ^ t;
        }
        R4lalCellKind::Toffoli => {
            let c1 = vals[cell.inputs[0]];
            let c2 = vals[cell.inputs[1]];
            let t = vals[cell.inputs[2]];
            vals[cell.outputs[0]] = c1;
            vals[cell.outputs[1]] = c2;
            vals[cell.outputs[2]] = t ^ (c1 && c2);
        }
        R4lalCellKind::Fredkin => {
            let c = vals[cell.inputs[0]];
            let a = vals[cell.inputs[1]];
            let b = vals[cell.inputs[2]];
            vals[cell.outputs[0]] = c;
            vals[cell.outputs[1]] = if c { b } else { a };
            vals[cell.outputs[2]] = if c { a } else { b };
        }
        R4lalCellKind::CuccaroMaj => {
            let a = vals[cell.inputs[0]];
            let b = vals[cell.inputs[1]];
            let c = vals[cell.inputs[2]];
            vals[cell.outputs[0]] = (a && b) || (a && c) || (b && c);
            vals[cell.outputs[1]] = a ^ b;
            vals[cell.outputs[2]] = a ^ c;
        }
    }
}

fn eval_cell_reverse(cell: &R4lalCell, vals: &mut [bool]) {
    match cell.kind {
        R4lalCellKind::Buf => vals[cell.inputs[0]] = vals[cell.outputs[0]],
        R4lalCellKind::Inv => vals[cell.inputs[0]] = !vals[cell.outputs[0]],
        R4lalCellKind::Swap => {
            vals[cell.inputs[0]] = vals[cell.outputs[1]];
            vals[cell.inputs[1]] = vals[cell.outputs[0]];
        }
        R4lalCellKind::Cnot => {
            let c = vals[cell.outputs[0]];
            let to = vals[cell.outputs[1]];
            vals[cell.inputs[0]] = c;
            vals[cell.inputs[1]] = c ^ to;
        }
        R4lalCellKind::Toffoli => {
            let c1 = vals[cell.outputs[0]];
            let c2 = vals[cell.outputs[1]];
            let to = vals[cell.outputs[2]];
            vals[cell.inputs[0]] = c1;
            vals[cell.inputs[1]] = c2;
            vals[cell.inputs[2]] = to ^ (c1 && c2);
        }
        R4lalCellKind::Fredkin => {
            let c = vals[cell.outputs[0]];
            let ao = vals[cell.outputs[1]];
            let bo = vals[cell.outputs[2]];
            vals[cell.inputs[0]] = c;
            vals[cell.inputs[1]] = if c { bo } else { ao };
            vals[cell.inputs[2]] = if c { ao } else { bo };
        }
        R4lalCellKind::CuccaroMaj => {
            let maj = vals[cell.outputs[0]];
            let ab = vals[cell.outputs[1]];
            let ac = vals[cell.outputs[2]];
            vals[cell.inputs[0]] = maj ^ (ab && ac);
            vals[cell.inputs[1]] = maj ^ (ab && !ac);
            vals[cell.inputs[2]] = maj ^ (!ab && ac);
        }
    }
}

impl R4lalNetlist {
    #[doc = "Terminal pipeline stage index where all primary outputs are valid."]
    pub fn terminal_stage(&self) -> usize {
        self.metrics.stage_depth
    }

    #[doc = "Word bitmask for `self.width`."]
    pub fn mask(&self) -> u32 {
        if self.width >= 32 {
            u32::MAX
        } else {
            (1u32 << self.width) - 1
        }
    }

    #[doc = "Verify zero `(lane, stage)` collisions, strict phase adjacency, and fanout-1 bijectivity."]
    pub fn verify_invariants(&self) -> Result<(), R4lalError> {
        check_bijective_invariants(self)
    }

    #[doc = "Simulate forward on `store`, returning `(output_store, scratch_output_bits)`."]
    pub fn simulate_with_scratch(
        &self,
        store: &[u32],
    ) -> Result<(Vec<u32>, Vec<bool>), R4lalError> {
        if store.len() != self.vars.len() {
            return Err(R4lalError::Invalid("store variable count mismatch".into()));
        }
        let mut vals = vec![false; self.wires.len()];
        for (v, &word) in store.iter().enumerate() {
            if self.zero_vars.contains(&v) && (word & self.mask()) != 0 {
                return Err(R4lalError::Invalid(format!(
                    "zero-constrained var {} non-zero",
                    self.vars[v]
                )));
            }
            for bit in 0..self.width {
                vals[self.inputs[v * self.width + bit]] = ((word >> bit) & 1) == 1;
            }
        }
        for &sw in &self.scratch_inputs {
            vals[sw] = false;
        }
        for cell in &self.cells {
            eval_cell_forward(cell, &mut vals);
        }
        let mut out = vec![0u32; self.vars.len()];
        for (v, slot) in out.iter_mut().enumerate() {
            let mut word = 0u32;
            for bit in 0..self.width {
                if vals[self.outputs[v * self.width + bit]] {
                    word |= 1u32 << bit;
                }
            }
            *slot = word;
        }
        let scratch = self.scratch_outputs.iter().map(|&sw| vals[sw]).collect();
        Ok((out, scratch))
    }

    #[doc = "Simulate forward on `store` and fail closed if any scratch bit fails to uncompute to 0."]
    pub fn simulate(&self, store: &[u32]) -> Result<Vec<u32>, R4lalError> {
        let (out, scratch) = self.simulate_with_scratch(store)?;
        for (idx, dirty) in scratch.into_iter().enumerate() {
            if dirty {
                return Err(R4lalError::Invalid(format!(
                    "scratch ancilla {idx} (wire {}) failed to uncompute to 0",
                    self.scratch_outputs[idx]
                )));
            }
        }
        Ok(out)
    }

    #[doc = "Simulate backward from terminal `out_store` (and optional scratch bits) to stage-0 inputs."]
    pub fn simulate_reverse_with_scratch(
        &self,
        out_store: &[u32],
        scratch_out: &[bool],
    ) -> Result<(Vec<u32>, Vec<bool>), R4lalError> {
        if out_store.len() != self.vars.len() {
            return Err(R4lalError::Invalid(
                "output store variable count mismatch".into(),
            ));
        }
        if scratch_out.len() != self.scratch_outputs.len() {
            return Err(R4lalError::Invalid(
                "scratch output bit count mismatch".into(),
            ));
        }
        let mut vals = vec![false; self.wires.len()];
        for (v, &word) in out_store.iter().enumerate() {
            for bit in 0..self.width {
                vals[self.outputs[v * self.width + bit]] = ((word >> bit) & 1) == 1;
            }
        }
        for (&sw, &bit) in self.scratch_outputs.iter().zip(scratch_out) {
            vals[sw] = bit;
        }
        for cell in self.cells.iter().rev() {
            eval_cell_reverse(cell, &mut vals);
        }
        let mut restored = vec![0u32; self.vars.len()];
        for (v, slot) in restored.iter_mut().enumerate() {
            let mut word = 0u32;
            for bit in 0..self.width {
                if vals[self.inputs[v * self.width + bit]] {
                    word |= 1u32 << bit;
                }
            }
            *slot = word;
        }
        let scr_in = self.scratch_inputs.iter().map(|&sw| vals[sw]).collect();
        Ok((restored, scr_in))
    }

    #[doc = "Simulate backward from terminal `out_store` assuming clean zero scratch outputs and zero-var restoration."]
    pub fn simulate_reverse(&self, out_store: &[u32]) -> Result<Vec<u32>, R4lalError> {
        let zeros = vec![false; self.scratch_outputs.len()];
        let (restored, scr_in) = self.simulate_reverse_with_scratch(out_store, &zeros)?;
        for &v in &self.zero_vars {
            if (restored[v] & self.mask()) != 0 {
                return Err(R4lalError::Invalid(format!(
                    "reverse simulation restored non-zero zero-constrained var {}",
                    self.vars[v]
                )));
            }
        }
        for (idx, dirty) in scr_in.into_iter().enumerate() {
            if dirty {
                return Err(R4lalError::Invalid(format!(
                    "reverse simulation restored non-zero scratch input {idx}"
                )));
            }
        }
        Ok(restored)
    }
}
