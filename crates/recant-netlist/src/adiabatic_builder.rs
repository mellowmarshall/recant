#![doc = "Internal 4-phase adiabatic pipeline builder with minimal memoized dual-rail buffer insertion."]

use std::collections::HashMap;

use recant_mir::ir::{FlagOp, Instr, Module};

use crate::adiabatic::{
    AdiabaticCell, AdiabaticCellCounts, AdiabaticCellKind, AdiabaticError, AdiabaticFamily,
    AdiabaticMetrics, AdiabaticNetlist, AdiabaticStage, CellId, ClockPhase, DualRailWire,
    MAX_CELLS, MAX_STAGES, MAX_WIRES, RailId, WireId,
};

pub(crate) struct AdiabaticBuilder {
    name: String,
    family: AdiabaticFamily,
    vars: Vec<String>,
    width: usize,
    zero_vars: Vec<usize>,
    pub(crate) wires: Vec<DualRailWire>,
    pub(crate) stages: Vec<AdiabaticStage>,
    next_cell_id: usize,
    buffer_memo: HashMap<(WireId, usize), WireId>,
    inv_memo: HashMap<(WireId, usize), WireId>,
    const_false: Option<WireId>,
    const_true: Option<WireId>,
    const_wires: Vec<(WireId, bool)>,
}

impl AdiabaticBuilder {
    pub(crate) fn new(
        name: String,
        family: AdiabaticFamily,
        vars: Vec<String>,
        width: usize,
        zero_vars: Vec<usize>,
    ) -> Self {
        Self {
            name,
            family,
            vars,
            width,
            zero_vars,
            wires: Vec::new(),
            stages: vec![AdiabaticStage {
                index: 0,
                phase: ClockPhase::Phi0,
                cells: Vec::new(),
            }],
            next_cell_id: 0,
            buffer_memo: HashMap::new(),
            inv_memo: HashMap::new(),
            const_false: None,
            const_true: None,
            const_wires: Vec::new(),
        }
    }

    pub(crate) fn ensure_stage(&mut self, stage: usize) -> Result<(), AdiabaticError> {
        if stage >= MAX_STAGES {
            return Err(AdiabaticError::LimitExceeded {
                kind: "stages",
                count: stage + 1,
                limit: MAX_STAGES,
            });
        }
        while self.stages.len() <= stage {
            let idx = self.stages.len();
            self.stages.push(AdiabaticStage {
                index: idx,
                phase: ClockPhase::from_stage(idx),
                cells: Vec::new(),
            });
        }
        Ok(())
    }

    pub(crate) fn alloc_wire(
        &mut self,
        stage: usize,
        is_ancilla: bool,
    ) -> Result<WireId, AdiabaticError> {
        self.ensure_stage(stage)?;
        if self.wires.len() >= MAX_WIRES {
            return Err(AdiabaticError::LimitExceeded {
                kind: "wires",
                count: self.wires.len() + 1,
                limit: MAX_WIRES,
            });
        }
        let id = WireId(self.wires.len());
        self.wires.push(DualRailWire {
            id,
            q: RailId(2 * id.0),
            qb: RailId(2 * id.0 + 1),
            stage,
            phase: ClockPhase::from_stage(stage),
            is_ancilla,
        });
        Ok(id)
    }

    pub(crate) fn const_wire(&mut self, value: bool) -> Result<WireId, AdiabaticError> {
        let slot = if value {
            &mut self.const_true
        } else {
            &mut self.const_false
        };
        if let Some(w) = *slot {
            return Ok(w);
        }
        let w = self.alloc_wire(0, false)?;
        if value {
            self.const_true = Some(w);
        } else {
            self.const_false = Some(w);
        }
        self.const_wires.push((w, value));
        Ok(w)
    }

    pub(crate) fn push_cell(
        &mut self,
        stage: usize,
        kind: AdiabaticCellKind,
        inputs: Vec<WireId>,
        outputs: Vec<WireId>,
    ) -> Result<CellId, AdiabaticError> {
        if stage == 0 {
            return Err(AdiabaticError::StageZeroHasCells { count: 1 });
        }
        self.ensure_stage(stage)?;
        if self.next_cell_id >= MAX_CELLS {
            return Err(AdiabaticError::LimitExceeded {
                kind: "cells",
                count: self.next_cell_id + 1,
                limit: MAX_CELLS,
            });
        }
        let id = CellId(self.next_cell_id);
        for &w in &inputs {
            let ws = self.wires[w.0].stage;
            if ws + 1 != stage {
                return Err(AdiabaticError::PhaseAdjacencyViolation {
                    cell: id,
                    cell_stage: stage,
                    wire: w,
                    wire_stage: ws,
                });
            }
        }
        for &w in &outputs {
            let ws = self.wires[w.0].stage;
            if ws != stage {
                return Err(AdiabaticError::PhaseAdjacencyViolation {
                    cell: id,
                    cell_stage: stage,
                    wire: w,
                    wire_stage: ws,
                });
            }
        }
        self.next_cell_id += 1;
        let phase = ClockPhase::from_stage(stage);
        self.stages[stage].cells.push(AdiabaticCell {
            id,
            kind,
            stage,
            phase,
            inputs,
            outputs,
        });
        Ok(id)
    }

    pub(crate) fn bring_to_stage(
        &mut self,
        wire: WireId,
        target_stage: usize,
    ) -> Result<WireId, AdiabaticError> {
        let src_stage = self.wires[wire.0].stage;
        if src_stage > target_stage {
            return Err(AdiabaticError::PhaseAdjacencyViolation {
                cell: CellId(self.next_cell_id),
                cell_stage: target_stage + 1,
                wire,
                wire_stage: src_stage,
            });
        }
        if src_stage == target_stage {
            return Ok(wire);
        }
        if let Some(&cached) = self.buffer_memo.get(&(wire, target_stage)) {
            return Ok(cached);
        }
        let is_anc = self.wires[wire.0].is_ancilla;
        let mut cur = wire;
        for s in (src_stage + 1)..=target_stage {
            if let Some(&cached) = self.buffer_memo.get(&(wire, s)) {
                cur = cached;
                continue;
            }
            let next_w = self.alloc_wire(s, is_anc)?;
            self.push_cell(s, AdiabaticCellKind::Buffer, vec![cur], vec![next_w])?;
            self.buffer_memo.insert((wire, s), next_w);
            cur = next_w;
        }
        Ok(cur)
    }

    pub(crate) fn bring_bit_to_stage(
        &mut self,
        wire: WireId,
        inv: bool,
        target_stage: usize,
    ) -> Result<WireId, AdiabaticError> {
        if !inv {
            return self.bring_to_stage(wire, target_stage);
        }
        if let Some(&cached) = self.inv_memo.get(&(wire, target_stage)) {
            return Ok(cached);
        }
        if target_stage == 0 {
            return Err(AdiabaticError::StageZeroHasCells { count: 1 });
        }
        let prev = self.bring_to_stage(wire, target_stage - 1)?;
        let is_anc = self.wires[wire.0].is_ancilla;
        let out = self.alloc_wire(target_stage, is_anc)?;
        self.push_cell(target_stage, AdiabaticCellKind::Inv, vec![prev], vec![out])?;
        self.inv_memo.insert((wire, target_stage), out);
        Ok(out)
    }

    pub(crate) fn finish(
        self,
        inputs: Vec<WireId>,
        outputs: Vec<WireId>,
        scratch_inputs: Vec<WireId>,
        scratch_outputs: Vec<WireId>,
        zero_garbage: bool,
    ) -> AdiabaticNetlist {
        let mut cell_counts = AdiabaticCellCounts::default();
        let mut phase_histogram = [0u64; 4];
        let mut transistor_count = 0u64;
        for st in &self.stages {
            for cell in &st.cells {
                cell_counts.record(cell.kind);
                phase_histogram[st.phase.index()] += 1;
                transistor_count += cell.kind.transistor_count(self.family);
            }
        }
        let ancilla_wires = self.wires.iter().filter(|w| w.is_ancilla).count();
        let metrics = AdiabaticMetrics {
            stage_count: self.stages.len(),
            stage_depth: self.stages.len().saturating_sub(1),
            wire_count: self.wires.len(),
            ancilla_wires,
            cell_count: cell_counts.total(),
            buffer_count: cell_counts.buffer,
            transistor_count,
            phase_histogram,
            cell_counts,
        };
        AdiabaticNetlist {
            name: self.name,
            family: self.family,
            vars: self.vars,
            width: self.width,
            zero_vars: self.zero_vars,
            wires: self.wires,
            stages: self.stages,
            inputs,
            outputs,
            scratch_inputs,
            scratch_outputs,
            const_wires: self.const_wires,
            zero_garbage,
            metrics,
        }
    }
}

pub(crate) fn validate_width_and_zeros(
    width: usize,
    var_count: usize,
    zero: &[usize],
) -> Result<(), AdiabaticError> {
    if width == 0 || width > 32 {
        return Err(AdiabaticError::InvalidWidth { width });
    }
    for (idx, &z) in zero.iter().enumerate() {
        if z >= var_count {
            return Err(AdiabaticError::ZeroVarOutOfRange {
                index: z,
                var_count,
            });
        }
        if zero[..idx].contains(&z) {
            return Err(AdiabaticError::DuplicateZeroVar { index: z });
        }
    }
    Ok(())
}

pub(crate) fn check_module_flags(m: &Module) -> Result<(), AdiabaticError> {
    for proc in m.procs.iter().chain([&m.main]) {
        for block in &proc.blocks {
            for instr in &block.body {
                match instr {
                    Instr::Flag { op, .. } => {
                        let label = match op {
                            FlagOp::Burn => "burn",
                            FlagOp::Unburn => "unburn",
                            FlagOp::Park { .. } => "park",
                            FlagOp::Wake { .. } => "wake",
                            _ => "io_flag",
                        };
                        return Err(AdiabaticError::UnsupportedFlag { op: label });
                    }
                    Instr::Mem { .. } => return Err(AdiabaticError::UnsupportedFlag { op: "mem" }),
                    _ => {}
                }
            }
        }
    }
    Ok(())
}
