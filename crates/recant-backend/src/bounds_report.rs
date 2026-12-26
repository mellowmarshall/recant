//! Code-size telemetry and execution-parity reporting comparing
//! [`crate::bounds_guard::BoundsGuardMode::PerAccess`] against
//! [`crate::bounds_guard::BoundsGuardMode::SharedPerProc`].

use std::collections::{HashMap, HashSet};

use crate::bounds_guard::{SharedGuardStats, lower_shared_bounds_guards_with_stats};
use crate::metrics::collect_metrics;
use crate::{Compiled, Error, compile_mem_under};
use recant_emu::machine::{Dir, Res, Trap};
use recant_emu::step::run_code_quiet;
use recant_mir::wf::Checked;

/// Canonical JSON schema version emitted by [`BoundsGuardReport::to_json`].
pub const BOUNDS_GUARD_SCHEMA_VERSION: &str = "1.0.0";

/// Per-procedure comparison between `PerAccess` and `SharedPerProc` lowering.
#[derive(Clone, Debug, PartialEq)]
pub struct ProcBoundsSummary {
    /// Procedure assembly prefix (`main`, `p0`, `p0_inv`, ...).
    pub name: String,
    /// Guarded memory accesses in this procedure.
    pub guarded_accesses: usize,
    /// Guarded accesses lowered through shared helpers.
    pub shared_accesses: usize,
    /// Static instruction count under `PerAccess`.
    pub per_access_insns: usize,
    /// Static instruction count under `SharedPerProc`.
    pub shared_per_proc_insns: usize,
    /// Static instructions saved (`per_access_insns - shared_per_proc_insns`).
    pub insns_saved: usize,
    /// Finite percentage instruction savings (`0.0..=100.0`).
    pub savings_pct: f64,
    /// Trap stub PCs inside this procedure under `PerAccess`.
    pub per_access_stubs: usize,
    /// Trap stub PCs inside this procedure under `SharedPerProc`.
    pub shared_per_proc_stubs: usize,
    /// Number of shared helpers emitted for this procedure.
    pub helper_count: usize,
}

/// Forward, reverse round-trip, and OOB-trap parity check results.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BoundsParityCheck {
    /// Number of in-bounds stores verified forward and backward.
    pub checked_in_bounds: usize,
    /// Number of out-of-bounds stores verified for exact trap parity.
    pub checked_oob: usize,
    /// Whether forward execution produced bit-identical states on every case.
    pub forward_parity: bool,
    /// Whether backward execution from halted/trapped states restored initial state.
    pub reverse_roundtrip_parity: bool,
    /// Whether out-of-bounds runs produced identical traps and `core_stop` results.
    pub oob_trap_parity: bool,
    /// Overall parity verdict (`true` iff every check succeeded with zero details).
    pub all_passed: bool,
    /// Diagnostic messages describing any failed parity check (empty on pass).
    pub details: Vec<String>,
}

/// Code-size and parity comparison report for shared bounds-guard lowering.
#[derive(Clone, Debug, PartialEq)]
pub struct BoundsGuardReport {
    /// Canonical JSON schema version (`BOUNDS_GUARD_SCHEMA_VERSION`).
    pub schema_version: String,
    /// Program data memory capacity (`msize`).
    pub msize: u32,
    /// Total static instructions under `PerAccess`.
    pub per_access_instructions: usize,
    /// Total static instructions under `SharedPerProc`.
    pub shared_per_proc_instructions: usize,
    /// Static instructions saved (`per_access - shared`).
    pub instructions_saved: usize,
    /// Static code bytes saved (`instructions_saved * 4`).
    pub code_bytes_saved: usize,
    /// Finite percentage static instruction savings (`0.0..=100.0`).
    pub savings_pct: f64,
    /// Total trap-stub PCs under `PerAccess`.
    pub per_access_stub_count: usize,
    /// Total trap-stub PCs under `SharedPerProc`.
    pub shared_per_proc_stub_count: usize,
    /// Total shared helpers emitted across all procedures.
    pub shared_helper_count: usize,
    /// Total guarded memory accesses across all procedures.
    pub total_guarded_accesses: usize,
    /// Total guarded memory accesses routed through shared helpers.
    pub total_shared_accesses: usize,
    /// Per-procedure breakdown in emission order.
    pub procs: Vec<ProcBoundsSummary>,
    /// Optional runtime parity verification summary.
    pub parity: Option<BoundsParityCheck>,
}

fn pct_saved(saved: usize, baseline: usize) -> f64 {
    if baseline == 0 {
        return 0.0;
    }
    let val = (saved as f64) * 100.0 / (baseline as f64);
    if val.is_finite() { val } else { 0.0 }
}

fn count_stubs_in_range(stubs: &HashSet<u32>, start: u32, end: u32) -> usize {
    stubs.iter().filter(|&&pc| pc >= start && pc < end).count()
}

fn build_report(
    msize: u32,
    per_access: &Compiled,
    shared: &Compiled,
    stats: &SharedGuardStats,
    parity: Option<BoundsParityCheck>,
) -> BoundsGuardReport {
    let base_metrics = collect_metrics(per_access);
    let shared_metrics = collect_metrics(shared);
    let base_stubs = per_access.stubs();
    let shared_stubs = shared.stubs();
    let stat_by_name: HashMap<&str, (usize, usize, usize)> = stats
        .per_proc
        .iter()
        .map(|p| {
            (
                p.name.as_str(),
                (p.guarded_accesses, p.shared_accesses, p.helper_count),
            )
        })
        .collect();
    let shared_proc_by_name: HashMap<&str, (usize, u32, u32)> = shared_metrics
        .procs
        .iter()
        .map(|p| (p.name.as_str(), (p.instruction_count, p.start_pc, p.end_pc)))
        .collect();

    let mut procs = Vec::with_capacity(base_metrics.procs.len());
    for bp in &base_metrics.procs {
        let (sp_insns, sp_start, sp_end) = shared_proc_by_name
            .get(bp.name.as_str())
            .copied()
            .unwrap_or((bp.instruction_count, bp.start_pc, bp.end_pc));
        let (guarded_accesses, shared_accesses, helper_count) = stat_by_name
            .get(bp.name.as_str())
            .copied()
            .unwrap_or((0, 0, 0));
        let insns_saved = bp.instruction_count.saturating_sub(sp_insns);
        procs.push(ProcBoundsSummary {
            name: bp.name.clone(),
            guarded_accesses,
            shared_accesses,
            per_access_insns: bp.instruction_count,
            shared_per_proc_insns: sp_insns,
            insns_saved,
            savings_pct: pct_saved(insns_saved, bp.instruction_count),
            per_access_stubs: count_stubs_in_range(&base_stubs, bp.start_pc, bp.end_pc),
            shared_per_proc_stubs: count_stubs_in_range(&shared_stubs, sp_start, sp_end),
            helper_count,
        });
    }

    let per_access_instructions = base_metrics.total_instructions;
    let shared_per_proc_instructions = shared_metrics.total_instructions;
    let instructions_saved = per_access_instructions.saturating_sub(shared_per_proc_instructions);

    BoundsGuardReport {
        schema_version: BOUNDS_GUARD_SCHEMA_VERSION.to_string(),
        msize,
        per_access_instructions,
        shared_per_proc_instructions,
        instructions_saved,
        code_bytes_saved: instructions_saved.saturating_mul(4),
        savings_pct: pct_saved(instructions_saved, per_access_instructions),
        per_access_stub_count: base_stubs.len(),
        shared_per_proc_stub_count: shared_stubs.len(),
        shared_helper_count: stats.shared_helper_count,
        total_guarded_accesses: stats.total_guarded_accesses,
        total_shared_accesses: stats.total_shared_accesses,
        procs,
        parity,
    }
}

/// Compare static code size and trap stubs between `PerAccess` and `SharedPerProc`.
pub fn compare_bounds_guard(c: &Checked, msize: u32) -> Result<BoundsGuardReport, Error> {
    compare_bounds_guard_under(c, msize, &[])
}

/// Compare static code size and trap stubs under entry-zero contract `zero`.
pub fn compare_bounds_guard_under(
    c: &Checked,
    msize: u32,
    zero: &[u32],
) -> Result<BoundsGuardReport, Error> {
    let per_access = compile_mem_under(c, msize, zero)?;
    let (shared, stats) = lower_shared_bounds_guards_with_stats(per_access.clone())?;
    Ok(build_report(msize, &per_access, &shared, &stats, None))
}

fn run_parity_suite(
    per_access: &Compiled,
    shared: &Compiled,
    in_bounds_stores: &[Vec<u32>],
    oob_stores: &[Vec<u32>],
    step_limit: u64,
) -> BoundsParityCheck {
    let mut forward_parity = true;
    let mut reverse_roundtrip_parity = true;
    let mut oob_trap_parity = true;
    let mut details = Vec::new();

    for (idx, store) in in_bounds_stores.iter().enumerate() {
        let m_base = per_access.load(store, Dir::Forward);
        let m_sh = shared.load(store, Dir::Forward);
        let init_sh = m_sh.clone();
        let r_base = run_code_quiet(step_limit, Res::Run(m_base), per_access.program.code());
        let r_sh = run_code_quiet(step_limit, Res::Run(m_sh), shared.program.code());
        let e_base = r_base.machine();
        let e_sh = r_sh.machine();
        if r_base.trap() != Some(Trap::THalt)
            || r_sh.trap() != Some(Trap::THalt)
            || e_base.regs != e_sh.regs
            || e_base.mem != e_sh.mem
            || e_base.park != e_sh.park
            || e_base.output != e_sh.output
            || !shared.clean(e_sh)
        {
            forward_parity = false;
            details.push(format!(
                "in_bounds[{idx}]: forward mismatch (base_trap={:?}, shared_trap={:?})",
                r_base.trap(),
                r_sh.trap()
            ));
        }

        let b_sh = run_code_quiet(
            step_limit,
            Res::Run(e_sh.with_dir(Dir::Backward)),
            shared.program.code(),
        );
        let restored = b_sh.machine();
        if b_sh.trap() != Some(Trap::TPc)
            || restored.pc != 0
            || restored.br != 0
            || restored.regs != init_sh.regs
            || restored.mem != init_sh.mem
            || restored.park != init_sh.park
        {
            reverse_roundtrip_parity = false;
            details.push(format!(
                "in_bounds[{idx}]: reverse restore failed (trap={:?}, pc={}, br={})",
                b_sh.trap(),
                restored.pc,
                restored.br
            ));
        }
    }

    for (idx, store) in oob_stores.iter().enumerate() {
        let m_base = per_access.load(store, Dir::Forward);
        let m_sh = shared.load(store, Dir::Forward);
        let init_sh = m_sh.clone();
        let r_base = run_code_quiet(step_limit, Res::Run(m_base), per_access.program.code());
        let r_sh = run_code_quiet(step_limit, Res::Run(m_sh), shared.program.code());
        let base_stop = r_base
            .trap()
            .and_then(|t| per_access.core_stop(t, r_base.machine()));
        let sh_stop = r_sh
            .trap()
            .and_then(|t| shared.core_stop(t, r_sh.machine()));
        if r_base.trap() != r_sh.trap() || r_sh.trap().is_none() || base_stop != sh_stop {
            oob_trap_parity = false;
            details.push(format!(
                "oob[{idx}]: trap parity failed (base={:?}/{:?}, shared={:?}/{:?})",
                r_base.trap(),
                base_stop,
                r_sh.trap(),
                sh_stop
            ));
        }

        let b_sh = run_code_quiet(
            step_limit,
            Res::Run(r_sh.machine().with_dir(Dir::Backward)),
            shared.program.code(),
        );
        let restored = b_sh.machine();
        if b_sh.trap() != Some(Trap::TPc)
            || restored.pc != 0
            || restored.br != 0
            || restored.regs != init_sh.regs
            || restored.mem != init_sh.mem
            || restored.park != init_sh.park
        {
            reverse_roundtrip_parity = false;
            details.push(format!(
                "oob[{idx}]: reverse from trapped state failed (trap={:?}, pc={})",
                b_sh.trap(),
                restored.pc
            ));
        }
    }

    let all_passed = forward_parity && reverse_roundtrip_parity && oob_trap_parity;
    BoundsParityCheck {
        checked_in_bounds: in_bounds_stores.len(),
        checked_oob: oob_stores.len(),
        forward_parity,
        reverse_roundtrip_parity,
        oob_trap_parity,
        all_passed,
        details,
    }
}

/// Compile both `PerAccess` and `SharedPerProc`, verify forward, reverse
/// round-trip, and OOB-trap parity, and return the complete [`BoundsGuardReport`].
pub fn verify_bounds_guard(
    c: &Checked,
    msize: u32,
    in_bounds_stores: &[Vec<u32>],
    oob_stores: &[Vec<u32>],
    step_limit: u64,
) -> Result<BoundsGuardReport, Error> {
    let per_access = compile_mem_under(c, msize, &[])?;
    let (shared, stats) = lower_shared_bounds_guards_with_stats(per_access.clone())?;
    let parity = run_parity_suite(
        &per_access,
        &shared,
        in_bounds_stores,
        oob_stores,
        step_limit,
    );
    Ok(build_report(
        msize,
        &per_access,
        &shared,
        &stats,
        Some(parity),
    ))
}
