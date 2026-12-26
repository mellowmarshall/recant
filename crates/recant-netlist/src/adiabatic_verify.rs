#![doc = "4-phase clock-timing, dual-rail consistency, driver-uniqueness, and metrics verifier for `AdiabaticNetlist`."]

use std::collections::{HashMap, HashSet};

use crate::adiabatic::{
    AdiabaticCellCounts, AdiabaticError, AdiabaticFamily, AdiabaticNetlist, CellId, ClockPhase,
    MAX_CELLS, MAX_STAGES, MAX_WIRES, RailId, WireId,
};

#[doc = "Verified structural and resource summary produced by `verify`."]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AdiabaticReport {
    #[doc = "Adiabatic CMOS family (`Lal2` or `S2lal`)."]
    pub family: AdiabaticFamily,
    #[doc = "Total pipeline stages including stage 0."]
    pub stages: usize,
    #[doc = "Active clock-phase depth (`stages - 1`)."]
    pub depth: usize,
    #[doc = "Total dual-rail wires."]
    pub wires: usize,
    #[doc = "Total ancilla and scratch dual-rail wires."]
    pub ancilla_wires: usize,
    #[doc = "Total adiabatic cells across all active stages."]
    pub cells: u64,
    #[doc = "Total dual-rail `Buffer` cells."]
    pub buffers: u64,
    #[doc = "Verified MOSFET count for `family`."]
    pub transistors: u64,
    #[doc = "Verified per-phase cell histogram `[Phi0, Phi1, Phi2, Phi3]`."]
    pub phase_histogram: [u64; 4],
    #[doc = "Verified per-kind cell count breakdown."]
    pub cell_counts: AdiabaticCellCounts,
    #[doc = "Zero-garbage flag carried by the netlist."]
    pub zero_garbage: bool,
    #[doc = "True once every output wire is proven reachable at the terminal stage."]
    pub all_outputs_reachable: bool,
}

fn check_metrics(
    net: &AdiabaticNetlist,
    ancilla_wires: usize,
    cell_counts: AdiabaticCellCounts,
    phase_histogram: [u64; 4],
    transistor_count: u64,
) -> Result<(), AdiabaticError> {
    let m = &net.metrics;
    let pairs: [(&'static str, u64, u64); 7] = [
        ("stage_count", net.stages.len() as u64, m.stage_count as u64),
        (
            "stage_depth",
            net.terminal_stage() as u64,
            m.stage_depth as u64,
        ),
        ("wire_count", net.wires.len() as u64, m.wire_count as u64),
        (
            "ancilla_wires",
            ancilla_wires as u64,
            m.ancilla_wires as u64,
        ),
        ("cell_count", cell_counts.total(), m.cell_count),
        ("buffer_count", cell_counts.buffer, m.buffer_count),
        ("transistor_count", transistor_count, m.transistor_count),
    ];
    for (field, expected, found) in pairs {
        if expected != found {
            return Err(AdiabaticError::MetricsMismatch {
                field,
                expected,
                found,
            });
        }
    }
    for (phase, (&expected, &found)) in phase_histogram.iter().zip(&m.phase_histogram).enumerate() {
        if expected != found {
            let field = match phase {
                0 => "phase_histogram[0]",
                1 => "phase_histogram[1]",
                2 => "phase_histogram[2]",
                _ => "phase_histogram[3]",
            };
            return Err(AdiabaticError::MetricsMismatch {
                field,
                expected,
                found,
            });
        }
    }
    if m.cell_counts != cell_counts {
        return Err(AdiabaticError::MetricsMismatch {
            field: "cell_counts",
            expected: cell_counts.total(),
            found: m.cell_counts.total(),
        });
    }
    Ok(())
}

#[doc = "Verify strict 4-phase adjacency, dual-rail complement consistency, driver uniqueness, reachability, and transistor/phase totals."]
pub fn verify(net: &AdiabaticNetlist) -> Result<AdiabaticReport, AdiabaticError> {
    if net.width == 0 || net.width > 32 {
        return Err(AdiabaticError::InvalidWidth { width: net.width });
    }
    for (idx, &z) in net.zero_vars.iter().enumerate() {
        if z >= net.vars.len() {
            return Err(AdiabaticError::ZeroVarOutOfRange {
                index: z,
                var_count: net.vars.len(),
            });
        }
        if net.zero_vars[..idx].contains(&z) {
            return Err(AdiabaticError::DuplicateZeroVar { index: z });
        }
    }
    if net.stages.is_empty() {
        return Err(AdiabaticError::EmptyNetlist);
    }
    if net.stages.len() > MAX_STAGES {
        return Err(AdiabaticError::LimitExceeded {
            kind: "stages",
            count: net.stages.len(),
            limit: MAX_STAGES,
        });
    }
    if net.wires.len() > MAX_WIRES {
        return Err(AdiabaticError::LimitExceeded {
            kind: "wires",
            count: net.wires.len(),
            limit: MAX_WIRES,
        });
    }

    let mut rail_owner: HashMap<RailId, WireId> = HashMap::with_capacity(net.wires.len() * 2);
    let mut ancilla_wires = 0usize;
    for (idx, w) in net.wires.iter().enumerate() {
        let expected_id = WireId(idx);
        if w.id != expected_id {
            return Err(AdiabaticError::WireIdMismatch {
                expected: expected_id,
                found: w.id,
            });
        }
        if w.stage >= net.stages.len() {
            return Err(AdiabaticError::WirePhaseMismatch {
                wire: w.id,
                stage: w.stage,
                expected: ClockPhase::from_stage(w.stage),
                found: w.phase,
            });
        }
        let expected_phase = ClockPhase::from_stage(w.stage);
        if w.phase != expected_phase {
            return Err(AdiabaticError::WirePhaseMismatch {
                wire: w.id,
                stage: w.stage,
                expected: expected_phase,
                found: w.phase,
            });
        }
        if w.q == w.qb {
            return Err(AdiabaticError::RailShort {
                wire: w.id,
                rail: w.q,
            });
        }
        if let Some(first_wire) = rail_owner.insert(w.q, w.id) {
            return Err(AdiabaticError::DuplicateRail {
                rail: w.q,
                first_wire,
                second_wire: w.id,
            });
        }
        if let Some(first_wire) = rail_owner.insert(w.qb, w.id) {
            return Err(AdiabaticError::DuplicateRail {
                rail: w.qb,
                first_wire,
                second_wire: w.id,
            });
        }
        if w.is_ancilla {
            ancilla_wires += 1;
        }
    }

    let mut stage0_sources: HashSet<WireId> = HashSet::new();
    let expected_store_bits = net.vars.len() * net.width;
    if net.inputs.len() != expected_store_bits {
        return Err(AdiabaticError::InputLengthMismatch {
            expected: expected_store_bits,
            found: net.inputs.len(),
        });
    }
    if net.outputs.len() != expected_store_bits {
        return Err(AdiabaticError::InputLengthMismatch {
            expected: expected_store_bits,
            found: net.outputs.len(),
        });
    }

    let check_stage0 = |w: WireId,
                        port_kind: &'static str,
                        seen: &mut HashSet<WireId>|
     -> Result<(), AdiabaticError> {
        let meta = net.wire(w).ok_or(AdiabaticError::WireOutOfRange {
            wire: w,
            wire_count: net.wires.len(),
        })?;
        if meta.stage != 0 {
            return Err(AdiabaticError::InputStageMismatch {
                wire: w,
                stage: meta.stage,
            });
        }
        if !seen.insert(w) {
            return Err(AdiabaticError::DuplicatePortWire { port_kind, wire: w });
        }
        Ok(())
    };
    for &w in &net.inputs {
        check_stage0(w, "input", &mut stage0_sources)?;
    }
    for &w in &net.scratch_inputs {
        check_stage0(w, "scratch_input", &mut stage0_sources)?;
    }
    for &(w, _) in &net.const_wires {
        check_stage0(w, "const", &mut stage0_sources)?;
    }

    let mut drivers: Vec<Option<CellId>> = vec![None; net.wires.len()];
    let mut seen_cells: HashSet<CellId> = HashSet::new();
    let mut reachable = vec![false; net.wires.len()];
    for &w in &stage0_sources {
        reachable[w.0] = true;
    }

    let mut cell_counts = AdiabaticCellCounts::default();
    let mut phase_histogram = [0u64; 4];
    let mut transistor_count = 0u64;
    let mut total_cells = 0usize;

    for (s, stage) in net.stages.iter().enumerate() {
        if stage.index != s {
            return Err(AdiabaticError::StageIndexMismatch {
                expected: s,
                found: stage.index,
            });
        }
        let expected_phase = ClockPhase::from_stage(s);
        if stage.phase != expected_phase {
            return Err(AdiabaticError::StagePhaseMismatch {
                stage: s,
                expected: expected_phase,
                found: stage.phase,
            });
        }
        if s == 0 && !stage.cells.is_empty() {
            return Err(AdiabaticError::StageZeroHasCells {
                count: stage.cells.len(),
            });
        }
        for cell in &stage.cells {
            total_cells += 1;
            if total_cells > MAX_CELLS {
                return Err(AdiabaticError::LimitExceeded {
                    kind: "cells",
                    count: total_cells,
                    limit: MAX_CELLS,
                });
            }
            if !seen_cells.insert(cell.id) {
                return Err(AdiabaticError::DuplicateCellId { cell: cell.id });
            }
            if cell.stage != s {
                return Err(AdiabaticError::CellStageMismatch {
                    cell: cell.id,
                    stage: s,
                    found_stage: cell.stage,
                });
            }
            if cell.phase != expected_phase {
                return Err(AdiabaticError::CellPhaseMismatch {
                    cell: cell.id,
                    expected: expected_phase,
                    found: cell.phase,
                });
            }
            if cell.inputs.len() != cell.kind.input_arity() {
                return Err(AdiabaticError::CellArityMismatch {
                    cell: cell.id,
                    kind: cell.kind,
                    is_output: false,
                    expected: cell.kind.input_arity(),
                    found: cell.inputs.len(),
                });
            }
            if cell.outputs.len() != cell.kind.output_arity() {
                return Err(AdiabaticError::CellArityMismatch {
                    cell: cell.id,
                    kind: cell.kind,
                    is_output: true,
                    expected: cell.kind.output_arity(),
                    found: cell.outputs.len(),
                });
            }
            let mut all_inputs_reachable = true;
            for &in_w in &cell.inputs {
                let meta = net.wire(in_w).ok_or(AdiabaticError::WireOutOfRange {
                    wire: in_w,
                    wire_count: net.wires.len(),
                })?;
                if meta.stage + 1 != s || meta.phase != expected_phase.prev() {
                    return Err(AdiabaticError::PhaseAdjacencyViolation {
                        cell: cell.id,
                        cell_stage: s,
                        wire: in_w,
                        wire_stage: meta.stage,
                    });
                }
                if !reachable[in_w.0] {
                    all_inputs_reachable = false;
                }
            }
            for &out_w in &cell.outputs {
                let meta = net.wire(out_w).ok_or(AdiabaticError::WireOutOfRange {
                    wire: out_w,
                    wire_count: net.wires.len(),
                })?;
                if meta.stage != s {
                    return Err(AdiabaticError::PhaseAdjacencyViolation {
                        cell: cell.id,
                        cell_stage: s,
                        wire: out_w,
                        wire_stage: meta.stage,
                    });
                }
                if drivers[out_w.0].replace(cell.id).is_some() {
                    return Err(AdiabaticError::DuplicateDriver { wire: out_w });
                }
                if all_inputs_reachable {
                    reachable[out_w.0] = true;
                }
            }
            cell_counts.record(cell.kind);
            phase_histogram[expected_phase.index()] += 1;
            transistor_count += cell.kind.transistor_count(net.family);
        }
    }

    for w in &net.wires {
        if w.stage == 0 {
            if !stage0_sources.contains(&w.id) {
                return Err(AdiabaticError::UndrivenWire {
                    wire: w.id,
                    stage: 0,
                });
            }
        } else if drivers[w.id.0].is_none() {
            return Err(AdiabaticError::UndrivenWire {
                wire: w.id,
                stage: w.stage,
            });
        }
    }

    let terminal = net.terminal_stage();
    let mut seen_outputs: HashSet<WireId> = HashSet::new();
    let check_terminal = |w: WireId,
                          port_kind: &'static str,
                          seen: &mut HashSet<WireId>|
     -> Result<(), AdiabaticError> {
        let meta = net.wire(w).ok_or(AdiabaticError::WireOutOfRange {
            wire: w,
            wire_count: net.wires.len(),
        })?;
        if meta.stage != terminal || !reachable[w.0] {
            return Err(AdiabaticError::OutputNotAtTerminalStage {
                wire: w,
                stage: meta.stage,
                terminal,
            });
        }
        if !seen.insert(w) {
            return Err(AdiabaticError::DuplicatePortWire { port_kind, wire: w });
        }
        Ok(())
    };
    for &w in &net.outputs {
        check_terminal(w, "output", &mut seen_outputs)?;
    }
    for &w in &net.scratch_outputs {
        check_terminal(w, "scratch_output", &mut seen_outputs)?;
    }

    check_metrics(
        net,
        ancilla_wires,
        cell_counts,
        phase_histogram,
        transistor_count,
    )?;

    Ok(AdiabaticReport {
        family: net.family,
        stages: net.stages.len(),
        depth: terminal,
        wires: net.wires.len(),
        ancilla_wires,
        cells: cell_counts.total(),
        buffers: cell_counts.buffer,
        transistors: transistor_count,
        phase_histogram,
        cell_counts,
        zero_garbage: net.zero_garbage,
        all_outputs_reachable: true,
    })
}
