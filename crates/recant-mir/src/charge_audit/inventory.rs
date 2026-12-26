#![doc = "Static park/wake/burn site inventory, SSA lifetime cleanliness, and per-procedure summaries."]

use super::{ChargeSite, ChargeSiteKind, ProcChargeSummary, VarChargeRule};
use crate::charge::Charge;
use crate::cost::{self, Costs, ProcId, WORD_BITS};
use crate::ir::{FlagOp, Instr, Module, Proc, Value};
use crate::park::{Flag, Gives, Need, Summary, Sums};
use crate::print;
use crate::wf::ProcInfo;
use std::collections::BTreeMap;

#[derive(Default)]
pub(super) struct ProcOpCounts {
    pub(super) reversible_data_ops: u64,
    pub(super) memory_ops: u64,
    pub(super) call_ops: u64,
    pub(super) park_ops: u64,
    pub(super) wake_ops: u64,
    pub(super) burn_ops: u64,
    pub(super) io_ops: u64,
}

impl ProcOpCounts {
    pub(super) fn park_wake_ops(&self) -> u64 {
        self.park_ops.saturating_add(self.wake_ops)
    }

    pub(super) fn reversible_ops(&self) -> u64 {
        self.reversible_data_ops
            .saturating_add(self.memory_ops)
            .saturating_add(self.call_ops)
            .saturating_add(self.park_wake_ops())
    }

    pub(super) fn add_assign(&mut self, other: &Self) {
        self.reversible_data_ops = self
            .reversible_data_ops
            .saturating_add(other.reversible_data_ops);
        self.memory_ops = self.memory_ops.saturating_add(other.memory_ops);
        self.call_ops = self.call_ops.saturating_add(other.call_ops);
        self.park_ops = self.park_ops.saturating_add(other.park_ops);
        self.wake_ops = self.wake_ops.saturating_add(other.wake_ops);
        self.burn_ops = self.burn_ops.saturating_add(other.burn_ops);
        self.io_ops = self.io_ops.saturating_add(other.io_ops);
    }
}

fn flag_site_kind(op: FlagOp) -> Option<ChargeSiteKind> {
    match op {
        FlagOp::Park { z: false } => Some(ChargeSiteKind::Park),
        FlagOp::Park { z: true } => Some(ChargeSiteKind::ParkZero),
        FlagOp::Wake { z: false } => Some(ChargeSiteKind::Wake),
        FlagOp::Wake { z: true } => Some(ChargeSiteKind::WakeZero),
        FlagOp::Burn => Some(ChargeSiteKind::Burn),
        FlagOp::Unburn => Some(ChargeSiteKind::Unburn),
        FlagOp::InExch
        | FlagOp::InEnd
        | FlagOp::OutCommit
        | FlagOp::UnInExch
        | FlagOp::UnInEnd
        | FlagOp::UnOutCommit => None,
    }
}

pub(super) fn inventory_proc(
    m: &Module,
    proc_id: ProcId,
    p: &Proc,
    sites: &mut Vec<ChargeSite>,
) -> ProcOpCounts {
    let mut counts = ProcOpCounts::default();
    for (block_idx, block) in p.blocks.iter().enumerate() {
        let has_charge_site = block
            .body
            .iter()
            .any(|instr| matches!(instr, Instr::Flag { op, .. } if flag_site_kind(*op).is_some()));
        if !has_charge_site {
            for instr in &block.body {
                match instr {
                    Instr::Update { .. } | Instr::Swap { .. } => counts.reversible_data_ops += 1,
                    Instr::Mem { .. } => counts.memory_ops += 1,
                    Instr::Call { .. } => counts.call_ops += 1,
                    Instr::Flag { op, .. } if op.is_io() => counts.io_ops += 1,
                    Instr::Flag { .. } => {}
                }
            }
            continue;
        }
        let mut slots: BTreeMap<Value, usize> = BTreeMap::new();
        for (slot, v) in block.head.values().iter().enumerate() {
            if slot < m.vars.len() {
                slots.insert(v, slot);
            }
        }
        for (instr_index, instr) in block.body.iter().enumerate() {
            match instr {
                Instr::Update { dst, src, .. } => {
                    counts.reversible_data_ops += 1;
                    if let Some(slot) = slots.remove(src) {
                        slots.insert(*dst, slot);
                    }
                }
                Instr::Swap { dst, src } => {
                    counts.reversible_data_ops += 1;
                    let s0 = slots.remove(&src.0);
                    let s1 = slots.remove(&src.1);
                    if let Some(slot) = s0 {
                        slots.insert(dst.0, slot);
                    }
                    if let Some(slot) = s1 {
                        slots.insert(dst.1, slot);
                    }
                }
                Instr::Mem { dst, src, .. } => {
                    counts.memory_ops += 1;
                    if let Some(slot) = slots.remove(src) {
                        slots.insert(*dst, slot);
                    }
                }
                Instr::Call { args, results, .. } => {
                    counts.call_ops += 1;
                    for v in args.iter() {
                        slots.remove(&v);
                    }
                    for (slot, v) in results.iter().enumerate() {
                        if slot < m.vars.len() {
                            slots.insert(v, slot);
                        }
                    }
                }
                Instr::Flag { op, dst, src } => {
                    let slot = slots.remove(src);
                    if let Some(s) = slot {
                        slots.insert(*dst, s);
                    }
                    if let Some(kind) = flag_site_kind(*op) {
                        match kind {
                            ChargeSiteKind::Park | ChargeSiteKind::ParkZero => counts.park_ops += 1,
                            ChargeSiteKind::Wake | ChargeSiteKind::WakeZero => counts.wake_ops += 1,
                            ChargeSiteKind::Burn | ChargeSiteKind::Unburn => counts.burn_ops += 1,
                        }
                        let var_name = slot.and_then(|s| m.vars.get(s).cloned());
                        sites.push(ChargeSite {
                            proc_index: proc_id,
                            proc_name: p.name.clone(),
                            block: block_idx,
                            instr_index,
                            kind,
                            slot,
                            var_name,
                            src_value: src.0,
                            dst_value: dst.0,
                            instruction: print::instr(m, instr),
                        });
                    } else if op.is_io() {
                        counts.io_ops += 1;
                    }
                }
            }
        }
    }
    counts
}

fn check_lifetimes(info: &ProcInfo) -> (usize, usize) {
    let mut clean = 0usize;
    for (block_idx, table) in info.lifetimes.iter().enumerate() {
        for (_, lt) in table.iter() {
            if lt.block == block_idx
                && lt.def < lt.last_use
                && lt.charge(block_idx, lt.def) == Some(Charge::Live)
                && lt.charge(block_idx, lt.last_use) == Some(Charge::Clean)
            {
                clean += 1;
            }
        }
    }
    (info.values, clean)
}

fn flag_name(flag: Flag) -> &'static str {
    match flag {
        None => "live",
        Some(false) => "parked_peak",
        Some(true) => "null_zero",
    }
}

fn need_name(need: Need) -> String {
    match need {
        Need::Any => "any".to_string(),
        Need::Is(flag) => flag_name(flag).to_string(),
    }
}

fn gives_name(m: &Module, gives: Gives) -> String {
    match gives {
        Gives::Is(flag) => flag_name(flag).to_string(),
        Gives::Keeps(k) => m
            .vars
            .get(k)
            .map_or_else(|| format!("keeps({k})"), |name| format!("keeps({name})")),
    }
}

fn proc_var_rules(
    m: &Module,
    p: &Proc,
    call: Option<&Summary>,
    uncall: Option<&Summary>,
    is_main: bool,
    park_valid: bool,
) -> Vec<VarChargeRule> {
    m.vars
        .iter()
        .enumerate()
        .map(|(slot, var_name)| {
            let borrowed = p.borrowed.contains(&slot);
            if is_main {
                let exit = if park_valid { "live" } else { "fault" };
                VarChargeRule {
                    slot,
                    var_name: var_name.clone(),
                    call_need: "live".to_string(),
                    call_gives: exit.to_string(),
                    uncall_need: "live".to_string(),
                    uncall_gives: exit.to_string(),
                    borrowed,
                }
            } else {
                VarChargeRule {
                    slot,
                    var_name: var_name.clone(),
                    call_need: call
                        .and_then(|s| s.needs.get(slot))
                        .map_or_else(|| "unknown".to_string(), |&n| need_name(n)),
                    call_gives: call
                        .and_then(|s| s.gives.get(slot))
                        .map_or_else(|| "unknown".to_string(), |&g| gives_name(m, g)),
                    uncall_need: uncall
                        .and_then(|s| s.needs.get(slot))
                        .map_or_else(|| "unknown".to_string(), |&n| need_name(n)),
                    uncall_gives: uncall
                        .and_then(|s| s.gives.get(slot))
                        .map_or_else(|| "unknown".to_string(), |&g| gives_name(m, g)),
                    borrowed,
                }
            }
        })
        .collect()
}

fn proc_callees(p: &Proc, np: usize) -> Vec<usize> {
    let mut out = Vec::new();
    for block in &p.blocks {
        for instr in &block.body {
            if let Instr::Call { proc, .. } = instr
                && *proc < np
            {
                out.push(*proc);
            }
        }
    }
    out.sort_unstable();
    out.dedup();
    out
}

pub(super) fn transitive_can_burn(
    m: &Module,
    proc_counts: &[ProcOpCounts],
    main_counts: &ProcOpCounts,
) -> (Vec<bool>, bool) {
    let np = m.procs.len();
    let callees: Vec<Vec<usize>> = m.procs.iter().map(|p| proc_callees(p, np)).collect();
    let mut can_burn: Vec<bool> = proc_counts.iter().map(|c| c.burn_ops > 0).collect();
    let mut changed = true;
    while changed {
        changed = false;
        for p in 0..np {
            if !can_burn[p] && callees[p].iter().any(|&q| can_burn[q]) {
                can_burn[p] = true;
                changed = true;
            }
        }
    }
    let main_callees = proc_callees(&m.main, np);
    let main_can_burn = main_counts.burn_ops > 0 || main_callees.iter().any(|&q| can_burn[q]);
    (can_burn, main_can_burn)
}

pub(super) struct SummaryCtx<'a> {
    pub(super) module: &'a Module,
    pub(super) sums: Option<&'a (Sums, Vec<usize>)>,
    pub(super) costs: Option<&'a Costs>,
    pub(super) park_valid: bool,
}

pub(super) fn build_proc_summary(
    ctx: &SummaryCtx<'_>,
    proc_id: ProcId,
    counts: &ProcOpCounts,
    can_burn: bool,
    info: Option<&ProcInfo>,
) -> ProcChargeSummary {
    let m = ctx.module;
    let p = cost::proc(m, proc_id);
    let (ssa_value_count, clean_exit_values) = info.map_or((0, 0), check_lifetimes);
    let all_values_clean = info.is_some() && ssa_value_count == clean_exit_values;
    let (summary_settled, call_sum, uncall_sum) = match (proc_id, ctx.sums) {
        (Some(idx), Some((s, moved))) => {
            (!moved.contains(&idx), s.call.get(idx), s.uncall.get(idx))
        }
        (None, Some(_)) => (true, None, None),
        _ => (false, None, None),
    };
    let (worst_case_burn_words, burn_unbounded_reason) = if !can_burn && info.is_some() {
        (Some(0), None)
    } else if can_burn {
        match ctx.costs {
            Some(c) => match c.of(proc_id) {
                Ok(ev) => (Some(ev.0[1] / WORD_BITS), None),
                Err(why) => (None, Some(why.reason(m))),
            },
            None => (None, None),
        }
    } else {
        (None, None)
    };
    let var_rules = proc_var_rules(
        m,
        p,
        call_sum,
        uncall_sum,
        proc_id.is_none(),
        ctx.park_valid,
    );
    ProcChargeSummary {
        proc_index: proc_id,
        name: p.name.clone(),
        ssa_value_count,
        clean_exit_values,
        all_values_clean,
        summary_settled,
        reversible_ops: counts.reversible_ops(),
        burn_ops: counts.burn_ops,
        park_ops: counts.park_ops,
        wake_ops: counts.wake_ops,
        io_ops: counts.io_ops,
        worst_case_burn_words,
        burn_unbounded_reason,
        var_rules,
    }
}
