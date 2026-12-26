#![doc = "4-phase pipelined dual-rail adiabatic CMOS lowering from `Netlist`, `RevCircuit`, and R-MIR `Module`."]

use std::collections::HashSet;

use recant_mir::ir::Module;
use recant_spice::lal2_chain::Op;

use crate::adiabatic::{
    AdiabaticCellKind, AdiabaticError, AdiabaticFamily, AdiabaticNetlist, WireId,
};
use crate::adiabatic_builder::{AdiabaticBuilder, check_module_flags, validate_width_and_zeros};
use crate::gates::{Bit, Gate};
use crate::kernels::Kernel;
use crate::netlist::Netlist;
use crate::optical::{RevCircuit, RevGate};
use crate::optical_synth;

#[doc = "Lower an existing reversible `Netlist` into a 4-phase pipelined dual-rail `AdiabaticNetlist`."]
pub fn lower_netlist(
    net: &Netlist,
    family: AdiabaticFamily,
    name: &str,
) -> Result<AdiabaticNetlist, AdiabaticError> {
    if net.width == 0 || net.width > 32 {
        return Err(AdiabaticError::InvalidWidth { width: net.width });
    }
    if net.start.len() != net.vars.len() || net.mid.len() != net.vars.len() {
        return Err(AdiabaticError::LoweringFailed {
            message: "netlist start/mid word count does not match declared variables".into(),
        });
    }
    let mut zero_vars = Vec::new();
    for (v, word) in net.start.iter().enumerate() {
        if word.len() != net.width || net.mid[v].len() != net.width {
            return Err(AdiabaticError::LoweringFailed {
                message: format!("word width mismatch on variable {}", net.vars[v]),
            });
        }
        if word.iter().all(|b| matches!(b, Bit::Const(false))) {
            zero_vars.push(v);
        }
    }
    let mut builder = AdiabaticBuilder::new(
        name.to_string(),
        family,
        net.vars.clone(),
        net.width,
        zero_vars.clone(),
    );
    let mut inputs = Vec::with_capacity(net.vars.len() * net.width);
    for v in 0..net.vars.len() {
        let is_anc = zero_vars.contains(&v);
        for _ in 0..net.width {
            inputs.push(builder.alloc_wire(0, is_anc)?);
        }
    }
    let roots: Vec<Bit> = net.mid.iter().flatten().copied().collect();
    let live = net.graph.live(&roots);
    let mut used_pos = vec![false; net.graph.nodes.len()];
    let mut used_neg = vec![false; net.graph.nodes.len()];
    for (id, node) in net.graph.nodes.iter().enumerate() {
        if !live[id] {
            continue;
        }
        if let Gate::Op { ins, .. } = &node.gate {
            for &b in ins {
                if let Bit::Node { id: src, inv } = b {
                    if inv {
                        used_neg[src] = true;
                    } else {
                        used_pos[src] = true;
                    }
                }
            }
        }
    }
    for &b in &roots {
        if let Bit::Node { id: src, inv } = b {
            if inv {
                used_neg[src] = true;
            } else {
                used_pos[src] = true;
            }
        }
    }

    let mut node_wire: Vec<Option<WireId>> = vec![None; net.graph.nodes.len()];
    let mut node_inverted = vec![false; net.graph.nodes.len()];
    for (id, node) in net.graph.nodes.iter().enumerate() {
        if !live[id] {
            continue;
        }
        match &node.gate {
            Gate::Input { var, bit } => {
                if *var >= net.vars.len() || *bit >= net.width {
                    return Err(AdiabaticError::LoweringFailed {
                        message: format!("input gate ({var}, {bit}) out of bounds"),
                    });
                }
                node_wire[id] = Some(inputs[*var * net.width + *bit]);
            }
            Gate::Op { op, ins } => {
                let mut resolved = Vec::with_capacity(ins.len());
                let mut stage = 1usize;
                for &b in ins {
                    let (w, eff_inv) = match b {
                        Bit::Const(val) => (builder.const_wire(val)?, false),
                        Bit::Node { id: src, inv } => {
                            let sw =
                                node_wire[src].ok_or_else(|| AdiabaticError::LoweringFailed {
                                    message: format!("non-topological node reference {src}"),
                                })?;
                            (sw, inv ^ node_inverted[src])
                        }
                    };
                    let need = builder.wires[w.0].stage + 1 + usize::from(eff_inv);
                    stage = stage.max(need);
                    resolved.push((w, eff_inv));
                }
                let mut op_ins = Vec::with_capacity(resolved.len());
                for (w, eff_inv) in resolved {
                    op_ins.push(builder.bring_bit_to_stage(w, eff_inv, stage - 1)?);
                }
                let kind = match op {
                    Op::Buf => AdiabaticCellKind::Buffer,
                    Op::And => {
                        if used_neg[id] && !used_pos[id] {
                            node_inverted[id] = true;
                            AdiabaticCellKind::NandNor
                        } else {
                            AdiabaticCellKind::AndOr
                        }
                    }
                    Op::Xor => AdiabaticCellKind::XorXnor,
                    Op::Mux => AdiabaticCellKind::Mux2,
                    Op::Select(_) => {
                        return Err(AdiabaticError::LoweringFailed {
                            message: "Op::Select is not supported in 4-phase adiabatic netlists"
                                .into(),
                        });
                    }
                };
                let out = builder.alloc_wire(stage, false)?;
                builder.push_cell(stage, kind, op_ins, vec![out])?;
                node_wire[id] = Some(out);
            }
        }
    }

    let mut root_specs = Vec::with_capacity(roots.len());
    let mut terminal = builder.stages.len() - 1;
    for &b in &roots {
        let (w, eff_inv) = match b {
            Bit::Const(val) => (builder.const_wire(val)?, false),
            Bit::Node { id: src, inv } => {
                let sw = node_wire[src].ok_or_else(|| AdiabaticError::LoweringFailed {
                    message: format!("missing lowered wire for output node {src}"),
                })?;
                (sw, inv ^ node_inverted[src])
            }
        };
        let min_stage = builder.wires[w.0].stage + usize::from(eff_inv);
        terminal = terminal.max(min_stage);
        root_specs.push((w, eff_inv));
    }

    let mut direct_at_terminal = HashSet::new();
    let mut needs_extra_stage = false;
    for &(w, eff_inv) in &root_specs {
        if !eff_inv && builder.wires[w.0].stage == terminal && !direct_at_terminal.insert(w) {
            needs_extra_stage = true;
            break;
        }
    }
    if needs_extra_stage {
        terminal += 1;
    }

    let mut used_outputs = HashSet::new();
    let mut outputs = Vec::with_capacity(root_specs.len());
    for (w, eff_inv) in root_specs {
        let out_w = if !eff_inv {
            let candidate = builder.bring_to_stage(w, terminal)?;
            if used_outputs.insert(candidate) {
                candidate
            } else {
                let prev = builder.bring_to_stage(w, terminal - 1)?;
                let unique = builder.alloc_wire(terminal, builder.wires[w.0].is_ancilla)?;
                builder.push_cell(
                    terminal,
                    AdiabaticCellKind::Buffer,
                    vec![prev],
                    vec![unique],
                )?;
                used_outputs.insert(unique);
                unique
            }
        } else {
            let candidate = builder.bring_bit_to_stage(w, true, terminal)?;
            if used_outputs.insert(candidate) {
                candidate
            } else {
                let prev = builder.bring_to_stage(w, terminal - 1)?;
                let unique = builder.alloc_wire(terminal, builder.wires[w.0].is_ancilla)?;
                builder.push_cell(terminal, AdiabaticCellKind::Inv, vec![prev], vec![unique])?;
                used_outputs.insert(unique);
                unique
            }
        };
        outputs.push(out_w);
    }

    Ok(builder.finish(inputs, outputs, Vec::new(), Vec::new(), true))
}

#[doc = "Lower a reversible `RevCircuit` into a 4-phase pipelined dual-rail `AdiabaticNetlist`."]
pub fn lower_rev_circuit(
    circuit: &RevCircuit,
    family: AdiabaticFamily,
    name: &str,
) -> Result<AdiabaticNetlist, AdiabaticError> {
    validate_width_and_zeros(circuit.width, circuit.vars.len(), &circuit.zero_vars)?;
    let mut builder = AdiabaticBuilder::new(
        name.to_string(),
        family,
        circuit.vars.clone(),
        circuit.width,
        circuit.zero_vars.clone(),
    );
    let store_bits = circuit.store_bits();
    let mut lane_wire = Vec::with_capacity(circuit.total_bits);
    let mut inputs = Vec::with_capacity(store_bits);
    for v in 0..circuit.vars.len() {
        let is_anc = circuit.zero_vars.contains(&v);
        for _ in 0..circuit.width {
            let w = builder.alloc_wire(0, is_anc)?;
            lane_wire.push(w);
            inputs.push(w);
        }
    }
    let mut scratch_inputs = Vec::with_capacity(circuit.scratch_bits);
    for _ in 0..circuit.scratch_bits {
        let w = builder.alloc_wire(0, true)?;
        lane_wire.push(w);
        scratch_inputs.push(w);
    }

    let check_bit = |bit: usize| -> Result<(), AdiabaticError> {
        if bit >= circuit.total_bits {
            return Err(AdiabaticError::LoweringFailed {
                message: format!(
                    "reversible bit {bit} out of range (0..{})",
                    circuit.total_bits
                ),
            });
        }
        Ok(())
    };

    for &gate in &circuit.gates {
        match gate {
            RevGate::OeoAbsorb { .. } => {
                return Err(AdiabaticError::UnsupportedFlag { op: "burn" });
            }
            RevGate::Not { target } => {
                check_bit(target)?;
                let inp = lane_wire[target];
                let stage = builder.wires[inp.0].stage + 1;
                let out = builder.alloc_wire(stage, target >= store_bits)?;
                builder.push_cell(stage, AdiabaticCellKind::Inv, vec![inp], vec![out])?;
                lane_wire[target] = out;
            }
            RevGate::Swap { a, b } => {
                check_bit(a)?;
                check_bit(b)?;
                lane_wire.swap(a, b);
            }
            RevGate::Cnot { control, target } => {
                check_bit(control)?;
                check_bit(target)?;
                if control == target {
                    return Err(AdiabaticError::LoweringFailed {
                        message: format!("cnot control {control} aliases target"),
                    });
                }
                let s = builder.wires[lane_wire[control].0]
                    .stage
                    .max(builder.wires[lane_wire[target].0].stage)
                    + 1;
                let c_in = builder.bring_to_stage(lane_wire[control], s - 1)?;
                let t_in = builder.bring_to_stage(lane_wire[target], s - 1)?;
                let out = builder.alloc_wire(s, target >= store_bits)?;
                builder.push_cell(s, AdiabaticCellKind::XorXnor, vec![c_in, t_in], vec![out])?;
                lane_wire[target] = out;
            }
            RevGate::Toffoli {
                control1,
                control2,
                target,
            } => {
                check_bit(control1)?;
                check_bit(control2)?;
                check_bit(target)?;
                if control1 == control2 || control1 == target || control2 == target {
                    return Err(AdiabaticError::LoweringFailed {
                        message: format!(
                            "toffoli bits ({control1}, {control2}, {target}) must be distinct"
                        ),
                    });
                }
                let s = builder.wires[lane_wire[control1].0]
                    .stage
                    .max(builder.wires[lane_wire[control2].0].stage)
                    .max(builder.wires[lane_wire[target].0].stage)
                    + 1;
                let c1_in = builder.bring_to_stage(lane_wire[control1], s - 1)?;
                let c2_in = builder.bring_to_stage(lane_wire[control2], s - 1)?;
                let prod = builder.alloc_wire(s, true)?;
                builder.push_cell(s, AdiabaticCellKind::AndOr, vec![c1_in, c2_in], vec![prod])?;
                let t_mid = builder.bring_to_stage(lane_wire[target], s)?;
                let t_out = builder.alloc_wire(s + 1, target >= store_bits)?;
                builder.push_cell(
                    s + 1,
                    AdiabaticCellKind::XorXnor,
                    vec![t_mid, prod],
                    vec![t_out],
                )?;
                lane_wire[target] = t_out;
            }
            RevGate::Fredkin { control, a, b } => {
                check_bit(control)?;
                check_bit(a)?;
                check_bit(b)?;
                if control == a || control == b || a == b {
                    return Err(AdiabaticError::LoweringFailed {
                        message: format!("fredkin bits ({control}, {a}, {b}) must be distinct"),
                    });
                }
                let s = builder.wires[lane_wire[control].0]
                    .stage
                    .max(builder.wires[lane_wire[a].0].stage)
                    .max(builder.wires[lane_wire[b].0].stage)
                    + 1;
                let c_in = builder.bring_to_stage(lane_wire[control], s - 1)?;
                let a_in = builder.bring_to_stage(lane_wire[a], s - 1)?;
                let b_in = builder.bring_to_stage(lane_wire[b], s - 1)?;
                let co = builder.alloc_wire(s, control >= store_bits)?;
                let ao = builder.alloc_wire(s, a >= store_bits)?;
                let bo = builder.alloc_wire(s, b >= store_bits)?;
                builder.push_cell(
                    s,
                    AdiabaticCellKind::Fredkin,
                    vec![c_in, a_in, b_in],
                    vec![co, ao, bo],
                )?;
                lane_wire[control] = co;
                lane_wire[a] = ao;
                lane_wire[b] = bo;
            }
        }
    }

    let terminal = builder.stages.len() - 1;
    let mut outputs = Vec::with_capacity(store_bits);
    for &w in &lane_wire[..store_bits] {
        outputs.push(builder.bring_to_stage(w, terminal)?);
    }
    let mut scratch_outputs = Vec::with_capacity(circuit.scratch_bits);
    for &w in &lane_wire[store_bits..] {
        scratch_outputs.push(builder.bring_to_stage(w, terminal)?);
    }

    Ok(builder.finish(inputs, outputs, scratch_inputs, scratch_outputs, true))
}

#[doc = "Lower an R-MIR `Module` directly into a 4-phase dual-rail `AdiabaticNetlist`, failing closed on `burn` and `park`/`wake`."]
pub fn lower_module(
    m: &Module,
    width: usize,
    zero: &[usize],
    family: AdiabaticFamily,
) -> Result<AdiabaticNetlist, AdiabaticError> {
    validate_width_and_zeros(width, m.vars.len(), zero)?;
    check_module_flags(m)?;
    let circuit = optical_synth::synthesize_module(m, width, zero)
        .map_err(|message| AdiabaticError::LoweringFailed { message })?;
    lower_rev_circuit(&circuit, family, &m.main.name)
}

#[doc = "Lower a built-in `recant-netlist` `Kernel` into its R-MIR module and 4-phase `AdiabaticNetlist`."]
pub fn lower_kernel(
    k: &Kernel,
    family: AdiabaticFamily,
) -> Result<(Module, AdiabaticNetlist), AdiabaticError> {
    let m = k
        .module()
        .map_err(|message| AdiabaticError::LoweringFailed { message })?;
    let zero = k
        .zero_vars(&m)
        .map_err(|message| AdiabaticError::LoweringFailed { message })?;
    let mut adiabatic = lower_module(&m, k.width, &zero, family)?;
    adiabatic.name = k.name.to_string();
    Ok((m, adiabatic))
}
