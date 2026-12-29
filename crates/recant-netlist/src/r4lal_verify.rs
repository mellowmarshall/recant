#![doc = "Verification, commuting useful-op cancellation, and structural metrics for bijective R4LAL-2W netlists."]

use std::collections::{BTreeMap, BTreeSet};

use crate::adiabatic::ClockPhase;
use crate::gates::{Bit, Graph, MAX_NODES};
use crate::optical::RevGate;
use crate::r4lal::{
    R4lalCell, R4lalCellKind, R4lalError, R4lalMetrics, R4lalNetlist, R4lalWire, R4lalWireCollapse,
};

const MAX_EXHAUSTIVE_FREE_BITS: usize = 12;

fn xor_controls_and_target(g: RevGate) -> Option<([Option<usize>; 2], usize)> {
    match g {
        RevGate::Not { target } => Some(([None, None], target)),
        RevGate::Cnot { control, target } => Some(([Some(control), None], target)),
        RevGate::Toffoli {
            control1,
            control2,
            target,
        } => Some(([Some(control1), Some(control2)], target)),
        RevGate::Swap { .. } | RevGate::Fredkin { .. } | RevGate::OeoAbsorb { .. } => None,
    }
}

fn gate_all_and_write_bits(g: RevGate) -> ([Option<usize>; 3], [Option<usize>; 2]) {
    match g {
        RevGate::Not { target } | RevGate::OeoAbsorb { target } => {
            ([Some(target), None, None], [Some(target), None])
        }
        RevGate::Swap { a, b } => ([Some(a), Some(b), None], [Some(a), Some(b)]),
        RevGate::Cnot { control, target } => {
            ([Some(control), Some(target), None], [Some(target), None])
        }
        RevGate::Toffoli {
            control1,
            control2,
            target,
        } => (
            [Some(control1), Some(control2), Some(target)],
            [Some(target), None],
        ),
        RevGate::Fredkin { control, a, b } => {
            ([Some(control), Some(a), Some(b)], [Some(a), Some(b)])
        }
    }
}

fn gates_commute(a: RevGate, b: RevGate) -> bool {
    if let (Some((ca, ta)), Some((cb, tb))) =
        (xor_controls_and_target(a), xor_controls_and_target(b))
    {
        let a_writes_b_ctrl = cb.into_iter().flatten().any(|x| x == ta);
        let b_writes_a_ctrl = ca.into_iter().flatten().any(|x| x == tb);
        return !a_writes_b_ctrl && !b_writes_a_ctrl;
    }
    let (all_a, wr_a) = gate_all_and_write_bits(a);
    let (all_b, wr_b) = gate_all_and_write_bits(b);
    let a_hits_b = wr_a
        .into_iter()
        .flatten()
        .any(|w| all_b.into_iter().flatten().any(|x| w == x));
    let b_hits_a = wr_b
        .into_iter()
        .flatten()
        .any(|w| all_a.into_iter().flatten().any(|x| w == x));
    !a_hits_b && !b_hits_a
}

fn same_self_inverse(a: RevGate, b: RevGate) -> bool {
    match (a, b) {
        (RevGate::Swap { a: a1, b: b1 }, RevGate::Swap { a: a2, b: b2 }) => {
            (a1 == a2 && b1 == b2) || (a1 == b2 && b1 == a2)
        }
        (
            RevGate::Cnot {
                control: c1,
                target: t1,
            },
            RevGate::Cnot {
                control: c2,
                target: t2,
            },
        ) => c1 == c2 && t1 == t2,
        (
            RevGate::Toffoli {
                control1: a1,
                control2: b1,
                target: t1,
            },
            RevGate::Toffoli {
                control1: a2,
                control2: b2,
                target: t2,
            },
        ) => t1 == t2 && ((a1 == a2 && b1 == b2) || (a1 == b2 && b1 == a2)),
        (
            RevGate::Fredkin {
                control: c1,
                a: a1,
                b: b1,
            },
            RevGate::Fredkin {
                control: c2,
                a: a2,
                b: b2,
            },
        ) => c1 == c2 && ((a1 == a2 && b1 == b2) || (a1 == b2 && b1 == a2)),
        _ => false,
    }
}

#[doc = "Logic gates left after commuting inverses cancel. Complements are dual-rail wire swaps, so they neither count nor block a cancellation."]
pub(crate) fn compute_useful_logic_ops(gates: &[RevGate]) -> u64 {
    let logic = |g: &&RevGate| !matches!(g, RevGate::Not { .. });
    let mut cur: Vec<RevGate> = gates.iter().filter(logic).copied().collect();
    loop {
        let mut next: Vec<RevGate> = Vec::with_capacity(cur.len());
        let mut changed = false;
        for g in cur {
            let mut cancelled = None;
            for idx in (0..next.len()).rev() {
                if same_self_inverse(next[idx], g) {
                    cancelled = Some(idx);
                    break;
                }
                if !gates_commute(next[idx], g) {
                    break;
                }
            }
            if let Some(idx) = cancelled {
                next.remove(idx);
                changed = true;
            } else {
                next.push(g);
            }
        }
        cur = next;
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

#[doc = "`a ∧ b` with one operand order, so swapped Toffoli controls share a node."]
fn and_in_order(graph: &mut Graph, a: Bit, b: Bit) -> Bit {
    let key = |bit| match bit {
        Bit::Const(value) => (0, value),
        Bit::Node { id, inv } => (id + 1, inv),
    };
    if key(b) < key(a) {
        graph.and(b, a)
    } else {
        graph.and(a, b)
    }
}

fn prove_scratch_outputs(net: &R4lalNetlist) -> Result<(bool, usize), R4lalError> {
    let mut graph = Graph::default();
    let zero = Bit::Const(false);
    let mut bits = vec![None; net.wires.len()];
    for (i, &w) in net.inputs.iter().enumerate() {
        let var = i / net.width;
        bits[w] = Some(if net.zero_vars.contains(&var) {
            zero
        } else {
            graph.input(var, i % net.width)
        });
    }
    for &w in &net.scratch_inputs {
        bits[w] = Some(zero);
    }
    for cell in &net.cells {
        let mut inputs = [zero; 3];
        for (slot, &w) in inputs.iter_mut().zip(&cell.inputs) {
            *slot = bits[w].ok_or_else(|| R4lalError::Invalid(format!("undriven wire {w}")))?;
        }
        let [a, b, c] = inputs;
        let outputs = match cell.kind {
            R4lalCellKind::Buf => inputs,
            R4lalCellKind::Inv => [!a, zero, zero],
            R4lalCellKind::Swap => [b, a, zero],
            R4lalCellKind::Cnot => [a, graph.xor(b, a), zero],
            R4lalCellKind::Toffoli => {
                let enabled = and_in_order(&mut graph, a, b);
                [a, b, graph.xor(c, enabled)]
            }
            R4lalCellKind::CuccaroMaj => {
                let ab = graph.xor(b, a);
                let ac = graph.xor(c, a);
                let carry = and_in_order(&mut graph, ab, ac);
                [graph.xor(a, carry), ab, ac]
            }
            R4lalCellKind::Fredkin => {
                let diff = graph.xor(c, b);
                let toggle = and_in_order(&mut graph, a, diff);
                let left = graph.xor(b, toggle);
                [a, left, graph.xor(diff, left)]
            }
            R4lalCellKind::CuccaroUma => {
                let carry = and_in_order(&mut graph, b, c);
                let first = graph.xor(a, carry);
                let last = graph.xor(c, first);
                [first, graph.xor(b, last), last]
            }
            R4lalCellKind::Mux => {
                let diff = graph.xor(c, b);
                let toggle = and_in_order(&mut graph, a, diff);
                [a, graph.xor(b, toggle), diff]
            }
        };
        for (&w, bit) in cell.outputs.iter().zip(outputs) {
            bits[w] = Some(bit);
        }
        if graph.nodes.len() > MAX_NODES {
            return Err(R4lalError::LimitExceeded("scratch proof nodes"));
        }
    }
    let unknown = net
        .scratch_outputs
        .iter()
        .filter(|&&w| bits[w] != Some(zero))
        .count();
    Ok((unknown == 0, unknown))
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
