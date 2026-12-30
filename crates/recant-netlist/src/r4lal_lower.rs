#![doc = "Bijective R-MIR, RevCircuit, and `.rc` source lowering into collision-free 4-phase R4LAL-2W netlists."]

use recant_mir::ir::Module;
use recant_mir::lower::lower;
use recant_mir::wf;

use crate::adiabatic::{ClockPhase, MAX_CELLS, MAX_STAGES, MAX_WIRES};
use crate::adiabatic_builder::{check_module_flags, validate_width_and_zeros};
use crate::kernels::Kernel;
use crate::optical::{RevCircuit, RevGate};
use crate::optical_synth;
use crate::r4lal::{R4lalCell, R4lalCellKind, R4lalError, R4lalNetlist, R4lalWire};
use crate::r4lal_cancel::compute_useful_logic_ops;
use crate::r4lal_match::match_fused_cell;
use crate::r4lal_verify::{compute_metrics, verify_zero_garbage};

struct R4lalBuilder {
    wires: Vec<R4lalWire>,
    cells: Vec<R4lalCell>,
    stage_count: usize,
    lane_wire: Vec<usize>,
    store_bits: usize,
}

impl R4lalBuilder {
    fn new(store_bits: usize, total_bits: usize) -> Self {
        Self {
            wires: Vec::new(),
            cells: Vec::new(),
            stage_count: 1,
            lane_wire: Vec::with_capacity(total_bits),
            store_bits,
        }
    }

    fn alloc_wire(
        &mut self,
        bit_lane: usize,
        stage: usize,
        is_ancilla: bool,
    ) -> Result<usize, R4lalError> {
        if stage >= MAX_STAGES {
            return Err(R4lalError::LimitExceeded("stages"));
        }
        if self.wires.len() >= MAX_WIRES {
            return Err(R4lalError::LimitExceeded("wires"));
        }
        if stage + 1 > self.stage_count {
            self.stage_count = stage + 1;
        }
        let id = self.wires.len();
        self.wires.push(R4lalWire {
            id,
            bit_lane,
            stage,
            phase: ClockPhase::from_stage(stage),
            is_ancilla,
        });
        Ok(id)
    }

    fn push_cell(
        &mut self,
        kind: R4lalCellKind,
        lanes: Vec<usize>,
        stage: usize,
        inputs: Vec<usize>,
        outputs: Vec<usize>,
    ) -> Result<usize, R4lalError> {
        if stage == 0 || stage >= MAX_STAGES {
            return Err(R4lalError::LimitExceeded("stages"));
        }
        if self.cells.len() >= MAX_CELLS {
            return Err(R4lalError::LimitExceeded("cells"));
        }
        if lanes.len() != kind.input_arity()
            || inputs.len() != kind.input_arity()
            || outputs.len() != kind.output_arity()
        {
            return Err(R4lalError::Invalid(format!(
                "{} arity mismatch",
                kind.cell_name()
            )));
        }
        let id = self.cells.len();
        self.cells.push(R4lalCell {
            id,
            kind,
            bit_lane: lanes[0],
            lanes,
            stage,
            phase: ClockPhase::from_stage(stage),
            inputs,
            outputs,
        });
        Ok(id)
    }

    fn advance_lane_to(&mut self, lane: usize, target_stage: usize) -> Result<usize, R4lalError> {
        let mut cur = self.lane_wire[lane];
        let src = self.wires[cur].stage;
        if src > target_stage {
            return Err(R4lalError::Invalid("backward stage alignment".into()));
        }
        let is_anc = self.wires[cur].is_ancilla;
        for s in (src + 1)..=target_stage {
            let next_w = self.alloc_wire(lane, s, is_anc)?;
            self.push_cell(R4lalCellKind::Buf, vec![lane], s, vec![cur], vec![next_w])?;
            cur = next_w;
            self.lane_wire[lane] = cur;
        }
        Ok(cur)
    }

    fn emit_bijective_gate(
        &mut self,
        kind: R4lalCellKind,
        lanes: &[usize],
    ) -> Result<(), R4lalError> {
        for (idx, &l) in lanes.iter().enumerate() {
            if l >= self.lane_wire.len() {
                return Err(R4lalError::Invalid(format!("bit {l} out of range")));
            }
            if lanes[..idx].contains(&l) {
                return Err(R4lalError::Invalid(format!(
                    "{} operands alias bit {l}",
                    kind.cell_name()
                )));
            }
        }
        let st = lanes
            .iter()
            .map(|&l| self.wires[self.lane_wire[l]].stage)
            .max()
            .unwrap_or(0)
            + 1;
        let mut ins = Vec::with_capacity(lanes.len());
        for &l in lanes {
            ins.push(self.advance_lane_to(l, st - 1)?);
        }
        let mut outs = Vec::with_capacity(lanes.len());
        for &l in lanes {
            let is_anc = l >= self.store_bits || self.wires[self.lane_wire[l]].is_ancilla;
            outs.push(self.alloc_wire(l, st, is_anc)?);
        }
        self.push_cell(kind, lanes.to_vec(), st, ins, outs.clone())?;
        for (&l, out_w) in lanes.iter().zip(outs) {
            self.lane_wire[l] = out_w;
        }
        Ok(())
    }
}

#[doc = "Lower a reversible `RevCircuit` into a verified, collision-free bijective 4-phase `R4lalNetlist`."]
pub fn lower_rev_circuit_r4lal(
    circuit: &RevCircuit,
    name: &str,
) -> Result<R4lalNetlist, R4lalError> {
    validate_width_and_zeros(circuit.width, circuit.vars.len(), &circuit.zero_vars)
        .map_err(|e| R4lalError::Invalid(e.to_string()))?;
    let store_bits = circuit.store_bits();
    let mut b = R4lalBuilder::new(store_bits, circuit.total_bits);
    let mut inputs = Vec::with_capacity(store_bits);
    for v in 0..circuit.vars.len() {
        let is_anc = circuit.zero_vars.contains(&v);
        for bit in 0..circuit.width {
            let lane = v * circuit.width + bit;
            let w = b.alloc_wire(lane, 0, is_anc)?;
            b.lane_wire.push(w);
            inputs.push(w);
        }
    }
    let mut scratch_inputs = Vec::with_capacity(circuit.scratch_bits);
    for s in 0..circuit.scratch_bits {
        let w = b.alloc_wire(store_bits + s, 0, true)?;
        b.lane_wire.push(w);
        scratch_inputs.push(w);
    }

    let mut i = 0usize;
    while i < circuit.gates.len() {
        if let Some((kind, lanes, used)) = match_fused_cell(&circuit.gates[i..]) {
            b.emit_bijective_gate(kind, &lanes)?;
            i += used;
            continue;
        }
        match circuit.gates[i] {
            RevGate::OeoAbsorb { .. } => {
                return Err(R4lalError::Invalid(
                    "R4LAL-2W forbids irreversible burn/OeoAbsorb gates".into(),
                ));
            }
            RevGate::Not { target } => {
                b.emit_bijective_gate(R4lalCellKind::Inv, &[target])?;
            }
            RevGate::Swap { a, b: bb } => {
                b.emit_bijective_gate(R4lalCellKind::Swap, &[a, bb])?;
            }
            RevGate::Cnot { control, target } => {
                b.emit_bijective_gate(R4lalCellKind::Cnot, &[control, target])?;
            }
            RevGate::Toffoli {
                control1,
                control2,
                target,
            } => {
                b.emit_bijective_gate(R4lalCellKind::Toffoli, &[control1, control2, target])?;
            }
            RevGate::Fredkin { control, a, b: bb } => {
                b.emit_bijective_gate(R4lalCellKind::Fredkin, &[control, a, bb])?;
            }
        }
        i += 1;
    }

    let terminal = b.stage_count.saturating_sub(1);
    for lane in 0..circuit.total_bits {
        b.advance_lane_to(lane, terminal)?;
    }
    let outputs = b.lane_wire[..store_bits].to_vec();
    let scratch_outputs = b.lane_wire[store_bits..].to_vec();
    b.cells.sort_by_key(|c| (c.stage, c.bit_lane, c.id));
    for (idx, cell) in b.cells.iter_mut().enumerate() {
        cell.id = idx;
    }

    let useful_logic_ops = compute_useful_logic_ops(&circuit.gates);
    let metrics = compute_metrics(
        &b.wires,
        &b.cells,
        b.stage_count,
        circuit.total_bits,
        useful_logic_ops,
    );
    let mut net = R4lalNetlist {
        name: name.to_string(),
        vars: circuit.vars.clone(),
        width: circuit.width,
        zero_vars: circuit.zero_vars.clone(),
        wires: b.wires,
        cells: b.cells,
        inputs,
        outputs,
        scratch_inputs,
        scratch_outputs,
        zero_garbage: false,
        dirty_scratch_bits: 0,
        metrics,
    };
    net.verify_invariants()?;
    let (clean, dirty) = verify_zero_garbage(&net)?;
    net.zero_garbage = clean;
    net.dirty_scratch_bits = dirty;
    Ok(net)
}

#[doc = "Count polarity-aware useful logic ops of a `RevCircuit` without lowering to physical R4LAL cells."]
pub fn circuit_useful_logic_ops(circuit: &RevCircuit) -> u64 {
    compute_useful_logic_ops(&circuit.gates)
}

#[doc = "Lower an R-MIR `Module` directly into a verified bijective 4-phase `R4lalNetlist`."]
pub fn lower_module_r4lal(
    m: &Module,
    width: usize,
    zero: &[usize],
) -> Result<R4lalNetlist, R4lalError> {
    validate_width_and_zeros(width, m.vars.len(), zero)
        .map_err(|e| R4lalError::Invalid(e.to_string()))?;
    check_module_flags(m).map_err(|e| R4lalError::Invalid(e.to_string()))?;
    let (staged, direct) =
        optical_synth::synthesize_staged_and_direct(m, width, zero).map_err(R4lalError::Invalid)?;
    let direct_ops = compute_useful_logic_ops(&direct.gates);
    let mut net = lower_rev_circuit_r4lal(&staged, &m.main.name)?;
    net.metrics.raw_staged_ops = net.metrics.useful_logic_ops;
    net.metrics.useful_logic_ops = net.metrics.useful_logic_ops.min(direct_ops);
    Ok(net)
}

#[doc = "Lower a built-in `Kernel` into its R-MIR module and verified 4-phase `R4lalNetlist`."]
pub fn lower_kernel_r4lal(k: &Kernel) -> Result<(Module, R4lalNetlist), R4lalError> {
    let m = k.module().map_err(R4lalError::Invalid)?;
    let zero = k.zero_vars(&m).map_err(R4lalError::Invalid)?;
    let mut net = lower_module_r4lal(&m, k.width, &zero)?;
    net.name = k.name.to_string();
    Ok((m, net))
}

#[doc = "Compile raw `.rc` Recant source directly to a verified bijective 4-phase `R4lalNetlist`."]
pub fn lower_rc_source_r4lal(
    name: &str,
    source: &str,
    width: usize,
    zero_names: &[&str],
) -> Result<(Module, R4lalNetlist), R4lalError> {
    let prog = recant_syntax::parse_checked(source)
        .map_err(|d| R4lalError::Invalid(format!("{name}: parse failed: {d:?}")))?;
    let m =
        lower(&prog).map_err(|d| R4lalError::Invalid(format!("{name}: lower failed: {d:?}")))?;
    wf::check(&m).map_err(|e| R4lalError::Invalid(format!("{name}: wf failed: {e:?}")))?;
    let net = lower_rc_module_r4lal(name, &m, width, zero_names)?;
    Ok((m, net))
}

#[doc = "Lower a parsed `.rc` module to a netlist called `name`; `zero_names` start at zero."]
pub fn lower_rc_module_r4lal(
    name: &str,
    m: &Module,
    width: usize,
    zero_names: &[&str],
) -> Result<R4lalNetlist, R4lalError> {
    let mut zero = Vec::with_capacity(zero_names.len());
    for &zn in zero_names {
        let idx = m
            .vars
            .iter()
            .position(|v| v == zn)
            .ok_or_else(|| R4lalError::Invalid(format!("unknown zero var {zn}")))?;
        zero.push(idx);
    }
    let mut net = lower_module_r4lal(m, width, &zero)?;
    net.name = name.to_string();
    Ok(net)
}
