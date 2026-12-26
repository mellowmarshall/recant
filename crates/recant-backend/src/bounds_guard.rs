//! Shared per-procedure reversible bounds-guard lowering (Part of #462).
//!
//! In [`BoundsGuardMode::PerAccess`] (the default for `compile()` and
//! `compile_mem()`), each guarded memory access emits its own inline bounds
//! guard. In [`BoundsGuardMode::SharedPerProc`], procedures with multiple
//! guarded accesses share a compact, branchless, palindromically reversible
//! per-procedure helper invoked via `SWAPBR` on the procedure's idle condition
//! register (`Layout::cond()`). Every shared lowering strictly reduces static
//! instruction count while preserving bit-identical forward execution, exact
//! `Dir::Backward` state restoration, park-flag precedence, and `TMem` /
//! `Stop::Mem` trap semantics.

use std::collections::{BTreeMap, HashMap, HashSet};

use crate::bounds_guard_plan::{
    GuardedSite, HelperAbi, PlannedHelper, choose_helper_plan, collect_guarded_sites,
    site_call_len, write_call_site, write_helper,
};
use crate::peephole_parse::{addi_label_offsets_fit_i16, parse_asm_lines};
use crate::{BlockCode, Compiled, Error, Target};
use recant_emu::asm::assemble;
use recant_mir::ir::MemOp;

/// Bounds-guard emission strategy for guarded memory accesses.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum BoundsGuardMode {
    /// Emit an inline bounds guard at every guarded memory access (default).
    #[default]
    PerAccess,
    /// Deduplicate guarded memory accesses within each procedure into a
    /// shared reversible per-procedure tail helper whenever strictly smaller.
    SharedPerProc,
}

/// Explicit backend compilation options.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CompileOptions {
    /// Guard lowering mode for memory accesses (`PerAccess` by default).
    pub bounds_guard: BoundsGuardMode,
    /// Optional explicit worker count override for parallel block emission
    /// (`None` uses the backend's default adaptive threshold).
    pub workers: Option<usize>,
}

impl CompileOptions {
    /// Set the bounds-guard lowering mode.
    pub fn with_bounds_guard(mut self, mode: BoundsGuardMode) -> CompileOptions {
        self.bounds_guard = mode;
        self
    }

    /// Override the worker thread count for deterministic parallel checks.
    pub fn with_workers(mut self, workers: usize) -> CompileOptions {
        self.workers = Some(workers);
        self
    }
}

/// Whether `label` names a shared bounds-guard helper's trapping access.
pub(crate) fn is_shared_trap_label(label: &str) -> bool {
    label.ends_with("_bg_exch_trap") || label.ends_with("_bg_mxor_trap")
}

/// Per-procedure lowering counts collected during shared bounds-guard lowering.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProcGuardStats {
    /// Procedure assembly prefix (`main`, `p0`, `p0_inv`, ...).
    pub name: String,
    /// Total guarded memory accesses observed in this procedure.
    pub guarded_accesses: usize,
    /// Guarded accesses rewritten to invoke a shared per-procedure helper.
    pub shared_accesses: usize,
    /// Number of shared helpers emitted for this procedure (`0..=2`).
    pub helper_count: usize,
}

/// Summary statistics from [`lower_shared_bounds_guards_with_stats`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SharedGuardStats {
    /// Total guarded memory accesses across all compiled procedures.
    pub total_guarded_accesses: usize,
    /// Total guarded accesses lowered through shared helpers.
    pub total_shared_accesses: usize,
    /// Total shared helpers emitted across all compiled procedures.
    pub shared_helper_count: usize,
    /// Per-procedure breakdown in target emission order.
    pub per_proc: Vec<ProcGuardStats>,
}

fn fallback_stats(mut stats: SharedGuardStats) -> SharedGuardStats {
    stats.total_shared_accesses = 0;
    stats.shared_helper_count = 0;
    for proc_stats in &mut stats.per_proc {
        proc_stats.shared_accesses = 0;
        proc_stats.helper_count = 0;
    }
    stats
}

/// Lower a [`Compiled`] program from inline per-access bounds guards into
/// shared per-procedure reversible bounds-guard helpers.
pub fn lower_shared_bounds_guards(compiled: Compiled) -> Result<Compiled, Error> {
    lower_shared_bounds_guards_with_stats(compiled).map(|(c, _)| c)
}

/// Lower a [`Compiled`] program using shared per-procedure bounds guards and
/// return per-procedure lowering statistics alongside the compiled program.
pub fn lower_shared_bounds_guards_with_stats(
    compiled: Compiled,
) -> Result<(Compiled, SharedGuardStats), Error> {
    if compiled.layout.is_scratch() {
        return Ok((compiled, SharedGuardStats::default()));
    }
    let lk = compiled.layout.cond();
    let first_temp = compiled.layout.first_temp();
    let last_temp = if compiled.layout.is_spilled() {
        28u32
    } else {
        29u32
    };
    if last_temp <= first_temp {
        return Ok((compiled, SharedGuardStats::default()));
    }

    let orig_prog_len = compiled.program.machine.prog.len();
    let parsed = parse_asm_lines(&compiled.asm, &compiled.program);
    let mut has_label_at_pc = vec![false; orig_prog_len];
    let mut upcoming_pc = 0usize;
    for line in &parsed {
        if !line.labels.is_empty() && upcoming_pc < orig_prog_len {
            has_label_at_pc[upcoming_pc] = true;
        }
        if let Some(pc) = line.pc {
            upcoming_pc = pc + 1;
        }
    }

    let mut target_order: Vec<Target> = Vec::new();
    let mut target_end_pc: HashMap<Target, usize> = HashMap::new();
    let mut target_last_block: HashMap<Target, usize> = HashMap::new();
    for (idx, blk) in compiled.blocks.iter().enumerate() {
        if !target_end_pc.contains_key(&blk.target) {
            target_order.push(blk.target);
        }
        let end = (blk.start as usize).saturating_add(blk.len as usize);
        let entry = target_end_pc.entry(blk.target).or_insert(0);
        *entry = (*entry).max(end);
        target_last_block.insert(blk.target, idx);
    }

    let all_sites = collect_guarded_sites(&compiled, &has_label_at_pc, first_temp, last_temp);
    let mut guarded_by_target: HashMap<Target, Vec<GuardedSite>> = HashMap::new();
    for s in all_sites {
        guarded_by_target.entry(s.target).or_default().push(s);
    }

    let resident_vars = compiled.layout.resident_vars() as u32;
    let mut plans_by_target: HashMap<Target, Vec<PlannedHelper>> = HashMap::new();
    let mut site_rewrite: HashMap<usize, (GuardedSite, HelperAbi, usize)> = HashMap::new();
    let mut skip_pcs: HashSet<usize> = HashSet::new();
    let mut rewritten_steps: HashSet<usize> = HashSet::new();
    let mut stats = SharedGuardStats::default();

    for &target in &target_order {
        let sites = guarded_by_target
            .get(&target)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let end_pc = target_end_pc.get(&target).copied().unwrap_or(0);
        let mut proc_shared = 0usize;
        let mut proc_helpers = 0usize;
        for op in [MemOp::Exch, MemOp::Xor] {
            let group: Vec<GuardedSite> = sites.iter().copied().filter(|s| s.op == op).collect();
            if let Some(plan) = choose_helper_plan(
                target,
                op,
                &group,
                end_pc,
                resident_vars,
                first_temp,
                last_temp,
            ) {
                for (ord, &site) in plan.sites.iter().enumerate() {
                    site_rewrite.insert(site.pc_start, (site, plan.abi, ord));
                    for pc in site.pc_start + 1..site.pc_start + site.pc_len {
                        skip_pcs.insert(pc);
                    }
                    rewritten_steps.insert(site.step_idx);
                }
                proc_shared += plan.sites.len();
                proc_helpers += 1;
                plans_by_target.entry(target).or_default().push(plan);
            }
        }
        stats.total_guarded_accesses += sites.len();
        stats.total_shared_accesses += proc_shared;
        stats.shared_helper_count += proc_helpers;
        stats.per_proc.push(ProcGuardStats {
            name: target.prefix(),
            guarded_accesses: sites.len(),
            shared_accesses: proc_shared,
            helper_count: proc_helpers,
        });
    }

    if site_rewrite.is_empty() {
        return Ok((compiled, stats));
    }

    let mut helpers_after_pc: BTreeMap<usize, Vec<&PlannedHelper>> = BTreeMap::new();
    let mut helper_len_at_block: HashMap<usize, u32> = HashMap::new();
    for (&target, plans) in &plans_by_target {
        let end_pc = target_end_pc.get(&target).copied().unwrap_or(0);
        if end_pc == 0 || plans.is_empty() {
            continue;
        }
        helpers_after_pc.insert(end_pc - 1, plans.iter().collect());
        if let Some(&blk_idx) = target_last_block.get(&target) {
            let extra: u32 = plans.iter().map(|p| p.helper_len as u32).sum();
            *helper_len_at_block.entry(blk_idx).or_insert(0) += extra;
        }
    }

    let mut new_asm = String::with_capacity(compiled.asm.len());
    for line in &parsed {
        match line.pc {
            Some(pc) if skip_pcs.contains(&pc) => {}
            Some(pc) if site_rewrite.contains_key(&pc) => {
                for lbl in &line.labels {
                    new_asm.push_str(lbl);
                    new_asm.push_str(":\n");
                }
                let &(site, abi, ord) = &site_rewrite[&pc];
                write_call_site(&mut new_asm, &site, abi, lk, &site.target.prefix(), ord);
            }
            Some(pc) => {
                new_asm.push_str(line.raw);
                new_asm.push('\n');
                if let Some(plans) = helpers_after_pc.get(&pc) {
                    for plan in plans {
                        write_helper(&mut new_asm, plan, lk);
                    }
                }
            }
            None => {
                new_asm.push_str(line.raw);
                new_asm.push('\n');
            }
        }
    }

    let Ok(new_program) = assemble(&new_asm) else {
        return Ok((compiled, fallback_stats(stats)));
    };
    if !addi_label_offsets_fit_i16(&new_asm, &new_program.labels) {
        return Ok((compiled, fallback_stats(stats)));
    }

    let mut pc_new_len = vec![1u32; orig_prog_len];
    for (&pc, &(site, abi, _)) in &site_rewrite {
        pc_new_len[pc] = site_call_len(&site, abi) as u32;
    }
    for &pc in &skip_pcs {
        pc_new_len[pc] = 0;
    }

    let mut new_blocks = Vec::with_capacity(compiled.blocks.len());
    let mut cursor = 0u32;
    for (idx, blk) in compiled.blocks.iter().enumerate() {
        let lo = blk.start as usize;
        let hi = lo.saturating_add(blk.len as usize).min(orig_prog_len);
        let base_len: u32 = pc_new_len[lo..hi].iter().copied().sum();
        let extra = helper_len_at_block.get(&idx).copied().unwrap_or(0);
        let len = base_len.saturating_add(extra);
        new_blocks.push(BlockCode {
            target: blk.target,
            block: blk.block,
            start: cursor,
            len,
        });
        cursor = cursor.saturating_add(len);
    }

    if cursor as usize != new_program.machine.prog.len() {
        return Ok((compiled, fallback_stats(stats)));
    }

    let new_steps = compiled
        .steps
        .into_iter()
        .enumerate()
        .filter_map(|(i, s)| (!rewritten_steps.contains(&i)).then_some(s))
        .collect();

    Ok((
        Compiled {
            asm: new_asm,
            program: new_program,
            blocks: new_blocks,
            steps: new_steps,
            ..compiled
        },
        stats,
    ))
}
