use crate::adiabatic::{
    AdiabaticCell, AdiabaticCellKind as Kind, AdiabaticError, AdiabaticNetlist, WireId,
};
use crate::adiabatic_builder::AdiabaticBuilder;
use std::collections::HashSet;

pub(super) struct Graph<'a> {
    pub net: &'a AdiabaticNetlist,
    pub cells: Vec<AdiabaticCell>,
    pub ports: Vec<WireId>,
    pub undo: Vec<Option<usize>>,
}

impl<'a> Graph<'a> {
    pub fn new(net: &'a AdiabaticNetlist) -> Self {
        let mut root: Vec<_> = net.wires.iter().map(|w| w.id).collect();
        let mut cells = Vec::new();
        let mut driver = vec![None; root.len()];
        for c in net.stages.iter().flat_map(|s| &s.cells) {
            if c.kind == Kind::Buffer {
                root[c.outputs[0].0] = root[c.inputs[0].0];
            } else {
                let mut gate = c.clone();
                for w in &mut gate.inputs {
                    *w = root[w.0];
                }
                for w in &gate.outputs {
                    driver[w.0] = Some(cells.len());
                }
                cells.push(gate);
            }
        }
        let ports = net
            .outputs
            .iter()
            .chain(&net.scratch_outputs)
            .map(|w| root[w.0])
            .collect();
        let mut undo = vec![None; cells.len()];
        for (i, gate) in cells.iter().enumerate() {
            if gate.kind != Kind::XorXnor || !net.wires[gate.outputs[0].0].is_ancilla {
                continue;
            }
            for k in 0..2 {
                if let Some(j) = driver[gate.inputs[k].0]
                    && cells[j].kind == Kind::XorXnor
                    && cells[j].inputs.contains(&gate.inputs[1 - k])
                {
                    undo[j] = Some(i);
                }
            }
        }
        Self {
            net,
            cells,
            ports,
            undo,
        }
    }

    pub fn build(
        &self,
        stages: &[usize],
        depth: usize,
    ) -> Result<AdiabaticNetlist, AdiabaticError> {
        let n = self.net;
        let mut builder = AdiabaticBuilder::new(
            n.name.clone(),
            n.family,
            n.vars.clone(),
            n.width,
            n.zero_vars.clone(),
        );
        builder.ensure_stage(depth)?;
        let mut wires = vec![WireId(0); n.wires.len()];
        for w in n.inputs.iter().chain(&n.scratch_inputs) {
            wires[w.0] = builder.alloc_wire(0, n.wires[w.0].is_ancilla)?;
        }
        for &(w, bit) in &n.const_wires {
            wires[w.0] = builder.const_wire(bit)?;
        }
        for (cell, &stage) in self.cells.iter().zip(stages) {
            let mut ins = Vec::with_capacity(cell.inputs.len());
            for w in &cell.inputs {
                ins.push(builder.bring_to_stage(wires[w.0], stage - 1)?);
            }
            let mut outs = Vec::with_capacity(cell.outputs.len());
            for w in &cell.outputs {
                wires[w.0] = builder.alloc_wire(stage, n.wires[w.0].is_ancilla)?;
                outs.push(wires[w.0]);
            }
            builder.push_cell(stage, cell.kind, ins, outs)?;
        }
        let mut outputs = Vec::with_capacity(self.ports.len());
        let mut seen = HashSet::new();
        for &port in &self.ports {
            let w = wires[port.0];
            outputs.push(if seen.insert(w) {
                builder.bring_to_stage(w, depth)?
            } else {
                let prev = builder.bring_to_stage(w, depth - 1)?;
                let out = builder.alloc_wire(depth, n.wires[port.0].is_ancilla)?;
                builder.push_cell(depth, Kind::Buffer, vec![prev], vec![out])?;
                out
            });
        }
        let scratch = outputs.split_off(n.outputs.len());
        let map = |ws: &[WireId]| ws.iter().map(|w| wires[w.0]).collect();
        Ok(builder.finish(
            map(&n.inputs),
            outputs,
            map(&n.scratch_inputs),
            scratch,
            n.zero_garbage,
        ))
    }
}
