//! Forward-vs-reverse execution and state-restoration symmetry verification.

use crate::asm::Program;
use crate::code::Code;
use crate::machine::{Dir, Machine, Trap};
use crate::profile::{
    OpcodeClass, ProfileConfig, ProfileSymmetryReport, SymmetryMismatch, profile_run,
};

/// Profile `initial` in its current direction, reverse from the resulting
/// state, and verify exact step/opcode symmetry and bit-for-bit state restoration.
pub fn profile_round_trip(
    initial: Machine,
    code: Option<&Code>,
    config: &ProfileConfig,
) -> ProfileSymmetryReport {
    let fwd_run = profile_run(initial.clone(), code, config);
    let rev_start = fwd_run.result.machine().with_dir(initial.dir.flip());
    let bwd_run = profile_run(rev_start, code, config);

    let restored = bwd_run.result.machine();
    let fwd = fwd_run.report;
    let bwd = bwd_run.report;
    let mut mismatches = Vec::new();

    let (want_fwd_trap, want_bwd_trap) = match initial.dir {
        Dir::Forward => (Some(Trap::THalt), Some(Trap::TPc)),
        Dir::Backward => (Some(Trap::TPc), Some(Trap::THalt)),
    };
    if fwd.stop_trap != want_fwd_trap {
        mismatches.push(SymmetryMismatch {
            kind: "forward_stop".to_string(),
            detail: format!("expected {:?}, got {:?}", want_fwd_trap, fwd.stop_trap),
        });
    }
    if bwd.stop_trap != want_bwd_trap {
        mismatches.push(SymmetryMismatch {
            kind: "backward_stop".to_string(),
            detail: format!("expected {:?}, got {:?}", want_bwd_trap, bwd.stop_trap),
        });
    }

    let steps_symmetric = fwd.total_steps == bwd.total_steps;
    if !steps_symmetric {
        mismatches.push(SymmetryMismatch {
            kind: "step_count".to_string(),
            detail: format!("forward={}, backward={}", fwd.total_steps, bwd.total_steps),
        });
    }

    let histogram_symmetric = fwd.histogram == bwd.histogram;
    if !histogram_symmetric {
        let diffs: Vec<String> = OpcodeClass::ALL
            .into_iter()
            .filter_map(|c| {
                let fc = fwd.histogram.get(c);
                let bc = bwd.histogram.get(c);
                (fc != bc).then(|| format!("{}({fc}!={bc})", c.name()))
            })
            .collect();
        mismatches.push(SymmetryMismatch {
            kind: "opcode_histogram".to_string(),
            detail: diffs.join(", "),
        });
    }

    let hot_pcs_symmetric =
        fwd.hot_pcs.len() == bwd.hot_pcs.len()
            && fwd.hot_pcs.iter().zip(&bwd.hot_pcs).all(|(a, b)| {
                a.pc == b.pc && a.count == b.count && a.opcode_class == b.opcode_class
            });
    if !hot_pcs_symmetric {
        mismatches.push(SymmetryMismatch {
            kind: "hot_pcs".to_string(),
            detail: format!(
                "forward_len={}, backward_len={}",
                fwd.hot_pcs.len(),
                bwd.hot_pcs.len()
            ),
        });
    }

    let regs_restored = restored.regs == initial.regs;
    if !regs_restored {
        let diff_regs: Vec<String> = initial
            .regs
            .iter()
            .zip(&restored.regs)
            .enumerate()
            .filter(|(_, (a, b))| a != b)
            .map(|(i, (a, b))| format!("r{i}:{a:#x}!={b:#x}"))
            .take(8)
            .collect();
        mismatches.push(SymmetryMismatch {
            kind: "regs_restored".to_string(),
            detail: diff_regs.join(", "),
        });
    }

    let mem_restored = restored.mem == initial.mem;
    if !mem_restored {
        let diff_count = initial
            .mem
            .iter()
            .zip(&restored.mem)
            .filter(|(a, b)| a != b)
            .count();
        mismatches.push(SymmetryMismatch {
            kind: "mem_restored".to_string(),
            detail: format!("{diff_count} memory word(s) differ"),
        });
    }

    let park_restored = restored.park == initial.park;
    if !park_restored {
        let diff_parks: Vec<String> = initial
            .park
            .iter()
            .zip(&restored.park)
            .enumerate()
            .filter(|(_, (a, b))| a != b)
            .map(|(i, (a, b))| format!("r{i}:{a}!={b}"))
            .take(8)
            .collect();
        mismatches.push(SymmetryMismatch {
            kind: "park_restored".to_string(),
            detail: diff_parks.join(", "),
        });
    }

    let pc_br_restored = restored.pc == initial.pc && restored.br == initial.br;
    if !pc_br_restored {
        mismatches.push(SymmetryMismatch {
            kind: "pc_br_restored".to_string(),
            detail: format!(
                "initial=({}, {}), restored=({}, {})",
                initial.pc, initial.br, restored.pc, restored.br
            ),
        });
    }

    let symmetric = mismatches.is_empty();
    ProfileSymmetryReport {
        forward: fwd,
        backward: bwd,
        steps_symmetric,
        histogram_symmetric,
        hot_pcs_symmetric,
        regs_restored,
        mem_restored,
        park_restored,
        pc_br_restored,
        symmetric,
        mismatches,
    }
}

/// Profile an assembled [`Program`] forward and backward, verifying symmetry.
pub fn profile_program_round_trip(
    program: &Program,
    config: &ProfileConfig,
) -> ProfileSymmetryReport {
    let owned_cfg;
    let cfg = if config.proc_spans.is_empty() {
        owned_cfg = config
            .clone()
            .with_labels(&program.labels, program.machine.prog.len());
        &owned_cfg
    } else {
        config
    };
    profile_round_trip(program.machine.clone(), Some(program.code()), cfg)
}
