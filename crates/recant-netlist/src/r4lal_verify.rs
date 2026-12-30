#![doc = "Verification, commuting useful-op cancellation, and structural metrics for bijective R4LAL-2W netlists."]

use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::adiabatic::ClockPhase;
use crate::optical::RevGate;
use crate::r4lal::{
    R4lalCell, R4lalCellKind, R4lalError, R4lalMetrics, R4lalNetlist, R4lalWire, R4lalWireCollapse,
};
use crate::r4lal_scratch::prove_scratch_outputs;

const MAX_EXHAUSTIVE_FREE_BITS: usize = 12;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum CanonGate {
    Cnot(usize, usize),
    Toffoli(usize, usize, usize),
    Swap(usize, usize),
    Fredkin(usize, usize, usize),
}

fn canon_self_inverse(g: RevGate) -> Option<CanonGate> {
    match g {
        RevGate::Cnot { control, target } => Some(CanonGate::Cnot(control, target)),
        RevGate::Toffoli {
            control1,
            control2,
            target,
        } => Some(CanonGate::Toffoli(
            control1.min(control2),
            control1.max(control2),
            target,
        )),
        RevGate::Swap { a, b } => Some(CanonGate::Swap(a.min(b), a.max(b))),
        RevGate::Fredkin { control, a, b } => Some(CanonGate::Fredkin(control, a.min(b), a.max(b))),
        RevGate::Not { .. } | RevGate::OeoAbsorb { .. } => None,
    }
}

fn top_live(stack: &mut Vec<usize>, next: &[Option<RevGate>]) -> Option<usize> {
    while let Some(&idx) = stack.last() {
        if next[idx].is_some() {
            return Some(idx);
        }
        stack.pop();
    }
    None
}

fn gate_max_wire(g: RevGate) -> usize {
    match g {
        RevGate::Not { target } | RevGate::OeoAbsorb { target } => target,
        RevGate::Swap { a, b } => a.max(b),
        RevGate::Cnot { control, target } => control.max(target),
        RevGate::Toffoli {
            control1,
            control2,
            target,
        } => control1.max(control2).max(target),
        RevGate::Fredkin { control, a, b } => control.max(a).max(b),
    }
}

#[doc = "Logic gates left after commuting inverses cancel. Complements are dual-rail wire swaps, so they neither count nor block a cancellation."]
pub(crate) fn compute_useful_logic_ops(gates: &[RevGate]) -> u64 {
    let logic = |g: &&RevGate| !matches!(g, RevGate::Not { .. });
    let mut cur: Vec<RevGate> = gates.iter().filter(logic).copied().collect();
    if cur.is_empty() {
        return 0;
    }
    let max_wire = cur.iter().map(|&g| gate_max_wire(g)).max().unwrap_or(0) + 1;
    let mut writes: Vec<Vec<usize>> = vec![Vec::new(); max_wire];
    let mut ctrl_or_nonxor: Vec<Vec<usize>> = vec![Vec::new(); max_wire];
    let mut any: Vec<Vec<usize>> = vec![Vec::new(); max_wire];
    let mut by_gate: HashMap<CanonGate, Vec<usize>> = HashMap::new();
    loop {
        for v in &mut writes {
            v.clear();
        }
        for v in &mut ctrl_or_nonxor {
            v.clear();
        }
        for v in &mut any {
            v.clear();
        }
        by_gate.clear();
        let mut next: Vec<Option<RevGate>> = Vec::with_capacity(cur.len());
        let mut changed = false;
        for g in cur {
            let blocker = match g {
                RevGate::Cnot { control, target } => top_live(&mut writes[control], &next)
                    .max(top_live(&mut ctrl_or_nonxor[target], &next)),
                RevGate::Toffoli {
                    control1,
                    control2,
                    target,
                } => top_live(&mut writes[control1], &next)
                    .max(top_live(&mut writes[control2], &next))
                    .max(top_live(&mut ctrl_or_nonxor[target], &next)),
                RevGate::Swap { a, b } => {
                    top_live(&mut any[a], &next).max(top_live(&mut any[b], &next))
                }
                RevGate::Fredkin { control, a, b } => top_live(&mut writes[control], &next)
                    .max(top_live(&mut any[a], &next))
                    .max(top_live(&mut any[b], &next)),
                RevGate::Not { .. } | RevGate::OeoAbsorb { .. } => None,
            };
            let cancelled = canon_self_inverse(g).and_then(|key| {
                let stack = by_gate.get_mut(&key)?;
                let k = top_live(stack, &next)?;
                if blocker.is_none_or(|b| k >= b) {
                    stack.pop();
                    Some(k)
                } else {
                    None
                }
            });
            if let Some(idx) = cancelled {
                next[idx] = None;
                changed = true;
            } else {
                let idx = next.len();
                next.push(Some(g));
                if let Some(key) = canon_self_inverse(g) {
                    by_gate.entry(key).or_default().push(idx);
                }
                match g {
                    RevGate::Cnot { control, target } => {
                        writes[target].push(idx);
                        ctrl_or_nonxor[control].push(idx);
                        any[control].push(idx);
                        any[target].push(idx);
                    }
                    RevGate::Toffoli {
                        control1,
                        control2,
                        target,
                    } => {
                        writes[target].push(idx);
                        ctrl_or_nonxor[control1].push(idx);
                        ctrl_or_nonxor[control2].push(idx);
                        any[control1].push(idx);
                        any[control2].push(idx);
                        any[target].push(idx);
                    }
                    RevGate::Swap { a, b } => {
                        writes[a].push(idx);
                        writes[b].push(idx);
                        ctrl_or_nonxor[a].push(idx);
                        ctrl_or_nonxor[b].push(idx);
                        any[a].push(idx);
                        any[b].push(idx);
                    }
                    RevGate::Fredkin { control, a, b } => {
                        writes[a].push(idx);
                        writes[b].push(idx);
                        ctrl_or_nonxor[control].push(idx);
                        ctrl_or_nonxor[a].push(idx);
                        ctrl_or_nonxor[b].push(idx);
                        any[control].push(idx);
                        any[a].push(idx);
                        any[b].push(idx);
                    }
                    RevGate::OeoAbsorb { target } => {
                        writes[target].push(idx);
                        ctrl_or_nonxor[target].push(idx);
                        any[target].push(idx);
                    }
                    RevGate::Not { .. } => {}
                }
            }
        }
        cur = next.into_iter().flatten().collect();
        if !changed {
            break;
        }
    }
    cur.into_iter()
        .filter(|g| !matches!(g, RevGate::Swap { .. } | RevGate::OeoAbsorb { .. }))
        .count() as u64
}

pub(crate) fn compute_metrics(
    wires: &[R4lalWire],
    cells: &[R4lalCell],
    stage_count: usize,
    lane_count: usize,
    useful_logic_ops: u64,
) -> R4lalMetrics {
    let mut phase_cells = [0u64; 4];
    let mut phase_fets = [0u64; 4];
    let mut kind_counts: BTreeMap<R4lalCellKind, u64> = BTreeMap::new();
    let stage0_core_fets = (lane_count as u64) * 4;
    phase_fets[0] += stage0_core_fets;
    let mut transistor_count = stage0_core_fets;
    let mut buffer_count = 0u64;
    let mut flat_bus_connections = 0usize;
    let mut abutted_local_connections = 0usize;
    let mut cross_lane_connections = 0usize;

    for cell in cells {
        let p = cell.phase.index();
        let fets = cell.kind.transistor_count();
        phase_cells[p] += 1;
        phase_fets[p] += fets;
        transistor_count += fets;
        if cell.kind == R4lalCellKind::Buf {
            buffer_count += 1;
        }
        *kind_counts.entry(cell.kind).or_insert(0) += 1;
        for &in_w in &cell.inputs {
            flat_bus_connections += 1;
            let src = &wires[in_w];
            if src.bit_lane == cell.bit_lane && src.stage + 1 == cell.stage {
                abutted_local_connections += 1;
            } else {
                cross_lane_connections += 1;
            }
        }
    }

    let flat_bus_wires = flat_bus_connections * 2;
    let routed_channel_wires = cross_lane_connections * 2;
    let collapse_ratio = if flat_bus_wires == 0 {
        1.0
    } else {
        flat_bus_wires as f64 / routed_channel_wires.max(1) as f64
    };

    R4lalMetrics {
        stage_count,
        stage_depth: stage_count.saturating_sub(1),
        lane_count,
        wire_count: wires.len(),
        cell_count: cells.len() as u64,
        buffer_count,
        useful_logic_ops,
        transistor_count,
        phase_cells,
        phase_fets,
        kind_counts,
        wire_collapse: R4lalWireCollapse {
            flat_bus_connections,
            abutted_local_connections,
            cross_lane_connections,
            flat_bus_wires,
            routed_channel_wires,
            collapse_ratio,
        },
    }
}

pub(crate) fn verify_zero_garbage(net: &R4lalNetlist) -> Result<(bool, usize), R4lalError> {
    if net.scratch_outputs.is_empty() {
        return Ok((true, 0));
    }
    let mut free_positions = Vec::new();
    for v in 0..net.vars.len() {
        if !net.zero_vars.contains(&v) {
            if free_positions.len() + net.width > MAX_EXHAUSTIVE_FREE_BITS {
                return prove_scratch_outputs(net);
            }
            for b in 0..net.width {
                free_positions.push((v, b));
            }
        }
    }
    let mut dirty_mask = vec![false; net.scratch_outputs.len()];
    let total = 1usize << free_positions.len();
    let mut store = vec![0u32; net.vars.len()];
    for pat in 0..total {
        store.fill(0);
        for (bit_idx, &(v, b)) in free_positions.iter().enumerate() {
            if ((pat >> bit_idx) & 1) == 1 {
                store[v] |= 1u32 << b;
            }
        }
        let (_, scr) = net.simulate_with_scratch(&store)?;
        for (slot, val) in dirty_mask.iter_mut().zip(scr) {
            *slot |= val;
        }
    }
    let dirty_count = dirty_mask.into_iter().filter(|&d| d).count();
    Ok((dirty_count == 0, dirty_count))
}

pub(crate) fn check_bijective_invariants(net: &R4lalNetlist) -> Result<(), R4lalError> {
    if net.width == 0 || net.width > 32 {
        return Err(R4lalError::Invalid(format!("invalid width {}", net.width)));
    }
    let store_bits = net
        .vars
        .len()
        .checked_mul(net.width)
        .ok_or_else(|| R4lalError::Invalid("store_bits overflow".into()))?;
    if net.inputs.len() != store_bits || net.outputs.len() != store_bits {
        return Err(R4lalError::Invalid(
            "primary input/output wire count mismatch".into(),
        ));
    }
    if net.scratch_inputs.len() != net.scratch_outputs.len() {
        return Err(R4lalError::Invalid(
            "scratch input/output wire count mismatch".into(),
        ));
    }
    if store_bits == 0 && net.scratch_inputs.is_empty() {
        return Err(R4lalError::Invalid("netlist has zero signal ports".into()));
    }
    let mut wire_slots = BTreeSet::new();
    let mut max_stage = 0usize;
    for (idx, w) in net.wires.iter().enumerate() {
        if w.id != idx || w.phase != ClockPhase::from_stage(w.stage) {
            return Err(R4lalError::Invalid(format!(
                "wire {} id/phase mismatch",
                w.id
            )));
        }
        max_stage = max_stage.max(w.stage);
        if !wire_slots.insert((w.bit_lane, w.stage)) {
            return Err(R4lalError::Invalid(format!(
                "duplicate wire at (lane={}, stage={})",
                w.bit_lane, w.stage
            )));
        }
    }
    if net.terminal_stage() != max_stage {
        return Err(R4lalError::Invalid(format!(
            "terminal_stage {} != max wire stage {max_stage}",
            net.terminal_stage()
        )));
    }
    let mut seen_in = BTreeSet::new();
    for &w in net.inputs.iter().chain(&net.scratch_inputs) {
        let wire = net
            .wires
            .get(w)
            .ok_or_else(|| R4lalError::Invalid(format!("bad input wire {w}")))?;
        if wire.stage != 0 || !seen_in.insert(w) {
            return Err(R4lalError::Invalid(format!(
                "duplicate or non-stage-0 input wire {w}"
            )));
        }
    }
    let mut seen_out = BTreeSet::new();
    for &w in net.outputs.iter().chain(&net.scratch_outputs) {
        let wire = net
            .wires
            .get(w)
            .ok_or_else(|| R4lalError::Invalid(format!("bad output wire {w}")))?;
        if wire.stage != max_stage || !seen_out.insert(w) {
            return Err(R4lalError::Invalid(format!(
                "duplicate or non-terminal output wire {w}"
            )));
        }
    }
    let mut cell_slots = BTreeSet::new();
    let mut fanout = vec![0usize; net.wires.len()];
    let mut driven = vec![0usize; net.wires.len()];
    for (idx, c) in net.cells.iter().enumerate() {
        if c.id != idx || c.stage == 0 || c.phase != ClockPhase::from_stage(c.stage) {
            return Err(R4lalError::Invalid(format!(
                "cell {} invalid id/stage/phase",
                c.id
            )));
        }
        if c.lanes.len() != c.kind.input_arity()
            || c.inputs.len() != c.kind.input_arity()
            || c.outputs.len() != c.kind.output_arity()
            || c.outputs.is_empty()
        {
            return Err(R4lalError::Invalid(format!("cell {} arity mismatch", c.id)));
        }
        if c.bit_lane != c.lanes[0] {
            return Err(R4lalError::Invalid(format!(
                "cell {} primary bit_lane mismatch",
                c.id
            )));
        }
        let mut cell_outs = BTreeSet::new();
        for ((&lane, &in_w), &out_w) in c.lanes.iter().zip(&c.inputs).zip(&c.outputs) {
            if !cell_outs.insert(out_w) || !cell_slots.insert((lane, c.stage)) {
                return Err(R4lalError::Invalid(format!(
                    "duplicate output or placement collision at (lane={lane}, stage={})",
                    c.stage
                )));
            }
            let wi = net
                .wires
                .get(in_w)
                .ok_or_else(|| R4lalError::Invalid(format!("bad input wire {in_w}")))?;
            let wo = net
                .wires
                .get(out_w)
                .ok_or_else(|| R4lalError::Invalid(format!("bad output wire {out_w}")))?;
            if wi.stage + 1 != c.stage || wi.bit_lane != lane {
                return Err(R4lalError::Invalid(format!(
                    "cell {} input wire {in_w} lane/stage mismatch",
                    c.id
                )));
            }
            if wo.stage != c.stage || wo.bit_lane != lane {
                return Err(R4lalError::Invalid(format!(
                    "cell {} output wire {out_w} lane/stage mismatch",
                    c.id
                )));
            }
            fanout[in_w] += 1;
            driven[out_w] += 1;
        }
    }
    for w in &net.wires {
        if w.stage < max_stage && fanout[w.id] != 1 {
            return Err(R4lalError::Invalid(format!(
                "wire {} at stage {} has fanout {} (bijective R4LAL-2W requires 1)",
                w.id, w.stage, fanout[w.id]
            )));
        }
        if w.stage > 0 && driven[w.id] != 1 {
            return Err(R4lalError::Invalid(format!(
                "wire {} at stage {} has {} drivers (expected 1)",
                w.id, w.stage, driven[w.id]
            )));
        }
    }
    Ok(())
}
