//! Static idle-span, park-flag, and `known_zero` analysis for `crate::park_opt`.

use super::{ParkSpan, instr_work_steps};
use crate::ancilla::{self, ProcSummary};
use recant_mir::cost::Events;
use recant_mir::invert;
use recant_mir::ir::{Block, Dir, Expr, FlagOp, Instr, Link, UpdateOp, Value};
use recant_mir::wf::Checked;
use recant_mir::{park, park::Flag};
use std::collections::HashMap;

struct PendingCall {
    proc: usize,
    dir: Dir,
    modified: Vec<usize>,
}

pub(super) struct BlockCtx<'a> {
    pub(super) block_idx: usize,
    pub(super) entry: bool,
    pub(super) zero: &'a [u32],
    pub(super) start_flags: &'a [Flag],
    pub(super) sums: &'a [ProcSummary],
    pub(super) park_sums: &'a park::Sums,
    pub(super) callees: &'a [Events],
}

fn call_summary(sums: &park::Sums, dir: Dir, proc: usize) -> &park::Summary {
    match dir {
        Dir::Forward => &sums.call[proc],
        Dir::Backward => &sums.uncall[proc],
    }
}

pub(super) fn apply_call_flags(
    flags: &mut [Flag],
    dir: Dir,
    proc: usize,
    args: &[Value],
    slot: &HashMap<Value, usize>,
    park_sums: &park::Sums,
) {
    let passed: Vec<Flag> = args
        .iter()
        .map(|v| {
            slot.get(v)
                .and_then(|&s| flags.get(s).copied())
                .unwrap_or(None)
        })
        .collect();
    let sum = call_summary(park_sums, dir, proc);
    for (k, gives) in sum.gives.iter().enumerate() {
        if k < flags.len() {
            flags[k] = match gives {
                park::Gives::Is(g) => *g,
                park::Gives::Keeps(j) => passed.get(*j).copied().unwrap_or(None),
            };
        }
    }
}

/// Exact entry park flags of every reachable block of `main` (valid because
/// `park::check` guarantees path-independent flags at joins and loop headers).
pub(super) fn block_entry_flags(c: &Checked, park_sums: &park::Sums) -> Vec<Option<Vec<Flag>>> {
    let m = c.module();
    let info = c.procs().last().expect("checked module has main").1;
    let mut entry: Vec<Option<Vec<Flag>>> = vec![None; m.main.blocks.len()];
    let mut stack = vec![(info.begin, vec![None; m.vars.len()])];
    while let Some((bi, mut flags)) = stack.pop() {
        if entry[bi].is_some() {
            continue;
        }
        entry[bi] = Some(flags.clone());
        let b = &m.main.blocks[bi];
        let slot = ancilla::slots(b);
        for i in &b.body {
            match i {
                Instr::Flag {
                    op: FlagOp::Park { z },
                    src,
                    ..
                } => flags[slot[src]] = Some(*z),
                Instr::Flag {
                    op: FlagOp::Wake { .. },
                    src,
                    ..
                } => flags[slot[src]] = None,
                Instr::Call {
                    dir, proc, args, ..
                } => apply_call_flags(&mut flags, *dir, *proc, args, &slot, park_sums),
                _ => {}
            }
        }
        let out_flags: Vec<Flag> = b
            .tail
            .values()
            .iter()
            .map(|v| {
                slot.get(v)
                    .and_then(|&s| flags.get(s).copied())
                    .unwrap_or(None)
            })
            .collect();
        for l in b.tail.labels() {
            if let Some(&next) = info.heads.get(l)
                && entry[next].is_none()
            {
                stack.push((next, out_flags.clone()));
            }
        }
    }
    entry
}

fn is_inplace_call(
    args: &[Value],
    results: &[Value],
    slot: &HashMap<Value, usize>,
    n: usize,
) -> bool {
    args.len() == n
        && results.len() == n
        && args
            .iter()
            .enumerate()
            .all(|(s, v)| slot.get(v) == Some(&s))
}

fn mark_touched(
    i: &Instr,
    n_vars: usize,
    slot: &HashMap<Value, usize>,
    ctx: &BlockCtx<'_>,
    touched: &mut [bool],
) {
    touched.fill(false);
    match i {
        Instr::Update { src, e, .. } => {
            touched[slot[src]] = true;
            e.each_value(&mut |v| touched[slot[&v]] = true);
        }
        Instr::Swap { src, .. } => {
            touched[slot[&src.0]] = true;
            touched[slot[&src.1]] = true;
        }
        Instr::Mem { src, addr, .. } => {
            touched[slot[src]] = true;
            addr.each_value(&mut |v| touched[slot[&v]] = true);
        }
        Instr::Flag { src, .. } => touched[slot[src]] = true,
        Instr::Call {
            dir,
            proc,
            args,
            results,
        } => {
            if is_inplace_call(args, results, slot, n_vars)
                && ctx.sums.get(*proc).is_some_and(|ps| ps.pure_inplace)
            {
                let ps = &ctx.sums[*proc];
                let psum = call_summary(ctx.park_sums, *dir, *proc);
                for (s, t) in touched.iter_mut().enumerate() {
                    let keeps =
                        psum.needs[s] == park::Need::Any && psum.gives[s] == park::Gives::Keeps(s);
                    *t = ps.touch[s] || !keeps;
                }
            } else {
                touched.fill(true);
            }
        }
    }
}

pub(super) fn analyze_block(b: &Block, ctx: &BlockCtx<'_>) -> Vec<ParkSpan> {
    let n_vars = b.head.values().len();
    let slot = ancilla::slots(b);
    let mut flags = ctx.start_flags.to_vec();
    let mut known_zero = vec![false; n_vars];
    let mut open: HashMap<usize, Vec<(UpdateOp, &Expr)>> = HashMap::new();
    let mut pending: Vec<PendingCall> = Vec::new();
    if ctx.entry && matches!(b.head, Link::Ends(_)) {
        for (s, kz) in known_zero.iter_mut().enumerate() {
            if ctx.zero.get(s) == Some(&u32::MAX) {
                *kz = true;
                open.insert(s, Vec::new());
            }
        }
    }
    let mut active: Vec<Option<(usize, u64, bool)>> = (0..n_vars)
        .map(|s| flags[s].is_none().then_some((0, 0, known_zero[s])))
        .collect();
    let mut out = Vec::new();
    let mut touched = vec![false; n_vars];

    for (pos, i) in b.body.iter().enumerate() {
        mark_touched(i, n_vars, &slot, ctx, &mut touched);
        let step = instr_work_steps(i, ctx.callees);
        for s in 0..n_vars {
            if touched[s] {
                if let Some((start, steps, z)) = active[s].take()
                    && steps > 0
                {
                    out.push(ParkSpan {
                        block: ctx.block_idx,
                        slot: s,
                        start,
                        end: pos,
                        steps,
                        zero: z,
                    });
                }
            } else if let Some((_, steps, _)) = &mut active[s] {
                *steps = steps.saturating_add(step);
            }
        }
        advance_state(
            i,
            &slot,
            ctx,
            &mut flags,
            &mut known_zero,
            &mut open,
            &mut pending,
        );
        for s in 0..n_vars {
            if touched[s] {
                active[s] = flags[s].is_none().then_some((pos + 1, 0, known_zero[s]));
            }
        }
    }

    for (s, span) in active.into_iter().enumerate() {
        if let Some((start, steps, z)) = span
            && steps > 0
        {
            out.push(ParkSpan {
                block: ctx.block_idx,
                slot: s,
                start,
                end: b.body.len(),
                steps,
                zero: z,
            });
        }
    }
    out
}

fn advance_state<'b>(
    i: &'b Instr,
    slot: &HashMap<Value, usize>,
    ctx: &BlockCtx<'_>,
    flags: &mut [Flag],
    known_zero: &mut [bool],
    open: &mut HashMap<usize, Vec<(UpdateOp, &'b Expr)>>,
    pending: &mut Vec<PendingCall>,
) {
    let n_vars = flags.len();
    match i {
        Instr::Update { op, src, e, .. } => {
            let s = slot[src];
            pending.retain(|p| !ctx.sums[p.proc].touch[s]);
            let mut closed = false;
            if let Some(st) = open.get_mut(&s) {
                if st.last() == Some(&(invert::op(*op), e)) {
                    st.pop();
                } else {
                    st.push((*op, e));
                }
                closed = st.is_empty();
            }
            known_zero[s] = closed;
        }
        Instr::Flag { op, src, .. } => {
            let s = slot[src];
            pending.retain(|p| !ctx.sums[p.proc].touch[s]);
            open.remove(&s);
            match op {
                FlagOp::Burn => {
                    known_zero[s] = true;
                    open.insert(s, Vec::new());
                }
                FlagOp::Park { z } => {
                    flags[s] = Some(*z);
                    known_zero[s] |= *z;
                }
                FlagOp::Wake { z } => {
                    flags[s] = None;
                    known_zero[s] |= *z;
                    if known_zero[s] {
                        open.insert(s, Vec::new());
                    }
                }
                FlagOp::Unburn => known_zero[s] = false,
            }
        }
        Instr::Mem { src, .. } => {
            let s = slot[src];
            pending.retain(|p| !ctx.sums[p.proc].touch[s]);
            open.remove(&s);
            known_zero[s] = false;
        }
        Instr::Swap { src, .. } => {
            let (a, c) = (slot[&src.0], slot[&src.1]);
            pending.retain(|p| !ctx.sums[p.proc].touch[a] && !ctx.sums[p.proc].touch[c]);
            open.remove(&a);
            open.remove(&c);
            known_zero.swap(a, c);
            for s in [a, c] {
                if known_zero[s] {
                    open.insert(s, Vec::new());
                }
            }
        }
        Instr::Call {
            dir,
            proc,
            args,
            results,
        } => {
            apply_call_flags(flags, *dir, *proc, args, slot, ctx.park_sums);
            let pure = is_inplace_call(args, results, slot, n_vars)
                && ctx.sums.get(*proc).is_some_and(|ps| ps.pure_inplace);
            let matched = pure
                .then(|| {
                    pending
                        .iter()
                        .rposition(|p| p.proc == *proc && p.dir == dir.flip())
                })
                .flatten();
            if let Some(idx) = matched {
                let m = pending.remove(idx);
                let w = &ctx.sums[*proc].writes;
                pending.retain(|p| !(0..n_vars).any(|s| w[s] && ctx.sums[p.proc].touch[s]));
                for s in m.modified {
                    known_zero[s] = true;
                }
            } else if pure {
                let ps = &ctx.sums[*proc];
                pending.retain(|p| !(0..n_vars).any(|s| ps.writes[s] && ctx.sums[p.proc].touch[s]));
                let modified: Vec<usize> = (0..n_vars).filter(|&s| ps.modified[s]).collect();
                if !modified.is_empty() && modified.iter().all(|&s| known_zero[s]) {
                    pending.push(PendingCall {
                        proc: *proc,
                        dir: *dir,
                        modified: modified.clone(),
                    });
                }
                for s in modified {
                    known_zero[s] = false;
                }
            } else {
                pending.clear();
                known_zero.fill(false);
            }
            open.clear();
            for (s, &kz) in known_zero.iter().enumerate() {
                if kz && flags[s].is_none() {
                    open.insert(s, Vec::new());
                }
            }
        }
    }
}
