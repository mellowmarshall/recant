//! Execution drivers for lockstep, endpoint, and fast-vs-reference trace diffing.

use crate::asm::Program;
use crate::code::Code;
use crate::machine::{Machine, Res, Trap};
use crate::step::{run_code_counted, run_counted, step};
use crate::trace_diff::{
    CycleDivergence, DiffField, ReverseRoundtripSummary, TRACE_DIFF_SCHEMA_VERSION,
    TraceDiffConfig, TraceDiffMode, TraceDiffReport,
};
use crate::trace_diff_compare::{CompareMask, compare_machines, compute_speedup, step_one};

/// Compare two machines step-by-step in lockstep, pinpointing the exact first
/// diverging cycle and field(s).
pub fn diff_lockstep(
    mut left: Machine,
    left_code: Option<&Code>,
    mut right: Machine,
    right_code: Option<&Code>,
    config: &TraceDiffConfig,
) -> TraceDiffReport {
    let mask = CompareMask {
        compare_pc_br: true,
        compare_dir: true,
        arch_regs: None,
        arch_mem_len: None,
        max_fields: config.max_fields,
    };
    let (init_diffs, init_trunc) = compare_machines(&left, None, &right, None, &mask);
    if !init_diffs.is_empty() {
        return TraceDiffReport {
            schema_version: TRACE_DIFF_SCHEMA_VERSION.to_string(),
            mode: TraceDiffMode::Lockstep,
            left_label: config.left_label.clone(),
            right_label: config.right_label.clone(),
            equivalent: false,
            left_steps: 0,
            right_steps: 0,
            step_delta: 0,
            speedup_ratio: 1.0,
            left_trap: None,
            right_trap: None,
            first_divergence: Some(CycleDivergence {
                cycle: 0,
                left_pc: left.pc,
                right_pc: right.pc,
                fields: init_diffs,
                truncated: init_trunc,
            }),
            endpoint_diffs: Vec::new(),
            endpoint_diffs_truncated: false,
            reverse_roundtrip: None,
        };
    }

    let mut left_steps = 0u64;
    let mut right_steps = 0u64;
    let mut attempted = 0u64;
    let mut left_trap = None;
    let mut right_trap = None;
    let mut first_divergence = None;

    for cycle in 1..=config.step_limit {
        let lt = step_one(&mut left, left_code);
        let rt = step_one(&mut right, right_code);
        attempted += 2;
        if lt.is_none() {
            left_steps += 1;
        }
        if rt.is_none() {
            right_steps += 1;
        }
        left_trap = lt;
        right_trap = rt;
        let (diffs, truncated) = compare_machines(&left, lt, &right, rt, &mask);
        if !diffs.is_empty() {
            first_divergence = Some(CycleDivergence {
                cycle,
                left_pc: left.pc,
                right_pc: right.pc,
                fields: diffs,
                truncated,
            });
            break;
        }
        if lt.is_some() {
            break;
        }
    }

    recant_meter::charge(recant_meter::Unit::Emu, attempted);

    TraceDiffReport {
        schema_version: TRACE_DIFF_SCHEMA_VERSION.to_string(),
        mode: TraceDiffMode::Lockstep,
        left_label: config.left_label.clone(),
        right_label: config.right_label.clone(),
        equivalent: first_divergence.is_none(),
        left_steps,
        right_steps,
        step_delta: i128::from(right_steps) - i128::from(left_steps),
        speedup_ratio: compute_speedup(left_steps, right_steps),
        left_trap,
        right_trap,
        first_divergence,
        endpoint_diffs: Vec::new(),
        endpoint_diffs_truncated: false,
        reverse_roundtrip: None,
    }
}

/// Convenience wrapper for [`diff_lockstep`] on two assembled [`Program`]s.
pub fn diff_lockstep_programs(
    left: &Program,
    right: &Program,
    config: &TraceDiffConfig,
) -> TraceDiffReport {
    diff_lockstep(
        left.machine.clone(),
        Some(left.code()),
        right.machine.clone(),
        Some(right.code()),
        config,
    )
}

fn run_endpoint_side(m: Machine, code: Option<&Code>, limit: u64) -> (Machine, u64, Option<Trap>) {
    let (res, attempted) = match code {
        Some(c) if c.is_of_prog(&m.prog) => run_code_counted(limit, Res::Run(m), c),
        _ => run_counted(limit, Res::Run(m)),
    };
    match res {
        Res::Run(done) => (done, attempted, None),
        Res::Stop(trap, done) => (done, attempted.saturating_sub(1), Some(trap)),
    }
}

fn check_reverse_side(
    initial: &Machine,
    end: &Machine,
    fwd_steps: u64,
    code: Option<&Code>,
    max_fields: usize,
) -> (bool, Option<Trap>, Vec<DiffField>) {
    let rev_start = end.with_dir(initial.dir.flip());
    let (res, _) = match code {
        Some(c) if c.is_of_prog(&rev_start.prog) => {
            run_code_counted(fwd_steps, Res::Run(rev_start), c)
        }
        _ => run_counted(fwd_steps, Res::Run(rev_start)),
    };
    let (mut restored, back_trap) = match res {
        Res::Run(m) => (m, None),
        Res::Stop(t, m) => (m, Some(t)),
    };
    restored.dir = initial.dir;
    let mask = CompareMask {
        compare_pc_br: true,
        compare_dir: true,
        arch_regs: None,
        arch_mem_len: None,
        max_fields,
    };
    let (diffs, _) = compare_machines(initial, None, &restored, back_trap, &mask);
    (back_trap.is_none() && diffs.is_empty(), back_trap, diffs)
}

/// Compare two executions at their endpoints (and optionally verify reverse
/// round-trip restoration on both sides).
pub fn diff_endpoints(
    left: Machine,
    left_code: Option<&Code>,
    right: Machine,
    right_code: Option<&Code>,
    config: &TraceDiffConfig,
) -> TraceDiffReport {
    let init_left = left.clone();
    let init_right = right.clone();
    let (end_left, left_steps, left_trap) = run_endpoint_side(left, left_code, config.step_limit);
    let (end_right, right_steps, right_trap) =
        run_endpoint_side(right, right_code, config.step_limit);

    let mask = CompareMask {
        compare_pc_br: config.compare_pc_br,
        compare_dir: true,
        arch_regs: config.arch_regs.as_deref(),
        arch_mem_len: config.arch_mem_len,
        max_fields: config.max_fields,
    };
    let (endpoint_diffs, endpoint_diffs_truncated) =
        compare_machines(&end_left, left_trap, &end_right, right_trap, &mask);

    let reverse_roundtrip = config.check_reverse_roundtrip.then(|| {
        let (left_restored, left_backward_trap, left_diffs) = check_reverse_side(
            &init_left,
            &end_left,
            left_steps,
            left_code,
            config.max_fields,
        );
        let (right_restored, right_backward_trap, right_diffs) = check_reverse_side(
            &init_right,
            &end_right,
            right_steps,
            right_code,
            config.max_fields,
        );
        ReverseRoundtripSummary {
            left_restored,
            right_restored,
            left_backward_trap,
            right_backward_trap,
            left_diffs,
            right_diffs,
        }
    });

    let roundtrip_ok = reverse_roundtrip
        .as_ref()
        .is_none_or(|rt| rt.left_restored && rt.right_restored);
    let equivalent = endpoint_diffs.is_empty() && roundtrip_ok;

    TraceDiffReport {
        schema_version: TRACE_DIFF_SCHEMA_VERSION.to_string(),
        mode: TraceDiffMode::Endpoints,
        left_label: config.left_label.clone(),
        right_label: config.right_label.clone(),
        equivalent,
        left_steps,
        right_steps,
        step_delta: i128::from(right_steps) - i128::from(left_steps),
        speedup_ratio: compute_speedup(left_steps, right_steps),
        left_trap,
        right_trap,
        first_divergence: None,
        endpoint_diffs,
        endpoint_diffs_truncated,
        reverse_roundtrip,
    }
}

/// Convenience wrapper for [`diff_endpoints`] on two assembled [`Program`]s.
pub fn diff_endpoints_programs(
    left: &Program,
    right: &Program,
    config: &TraceDiffConfig,
) -> TraceDiffReport {
    diff_endpoints(
        left.machine.clone(),
        Some(left.code()),
        right.machine.clone(),
        Some(right.code()),
        config,
    )
}

/// Compare the fast compiled bytecode VM (`run_code_counted`) against the
/// reference word-by-word interpreter (`step::step`) on `program`.
pub fn diff_fast_vs_reference(program: &Program, config: &TraceDiffConfig) -> TraceDiffReport {
    let mut ref_m = program.machine.clone();
    let mut ref_steps = 0u64;
    let mut ref_attempted = 0u64;
    let mut ref_trap = None;
    for _ in 0..config.step_limit {
        ref_attempted += 1;
        match step(&mut ref_m) {
            Ok(()) => ref_steps += 1,
            Err(t) => {
                ref_trap = Some(t);
                break;
            }
        }
    }
    recant_meter::charge(recant_meter::Unit::Emu, ref_attempted);

    let (fast_m, fast_steps, fast_trap) = run_endpoint_side(
        program.machine.clone(),
        Some(program.code()),
        config.step_limit,
    );
    let mask = CompareMask {
        compare_pc_br: true,
        compare_dir: true,
        arch_regs: None,
        arch_mem_len: None,
        max_fields: config.max_fields,
    };
    let (endpoint_diffs, endpoint_diffs_truncated) =
        compare_machines(&ref_m, ref_trap, &fast_m, fast_trap, &mask);

    TraceDiffReport {
        schema_version: TRACE_DIFF_SCHEMA_VERSION.to_string(),
        mode: TraceDiffMode::Endpoints,
        left_label: "reference_step".to_string(),
        right_label: "fast_vm".to_string(),
        equivalent: endpoint_diffs.is_empty() && ref_steps == fast_steps,
        left_steps: ref_steps,
        right_steps: fast_steps,
        step_delta: i128::from(fast_steps) - i128::from(ref_steps),
        speedup_ratio: compute_speedup(ref_steps, fast_steps),
        left_trap: ref_trap,
        right_trap: fast_trap,
        first_divergence: None,
        endpoint_diffs,
        endpoint_diffs_truncated,
        reverse_roundtrip: None,
    }
}
