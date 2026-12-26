//! Loop-weighted variable access scoring for spilled register
//! allocation (#624).
//!
//! When a module has more than [`super::MAX_RESIDENT`] variables and must
//! spill, we rank variables by their estimated dynamic access frequency so
//! loop-hot variables stay in resident registers (`r1..=rk`, k chosen by
//! `super::pressure`, #731) and cold setup/teardown or unused variables live
//! in the spill frame. [`walk`] shows each piece of code to both.
//!
//! - The loops around each block are found from `begin` using the
//!   structured region rules (`recant_mir::regions`): entering a `Region::Loop`
//!   head via its entry label (`labels[0]`) enters the loop, and exiting a
//!   `Region::Loop` tail via its exit label (`labels[0]`) leaves it.
//!   A loop whose exit condition or entry assertion is a nonzero literal
//!   (e.g. the lifter's one-iteration mark `from k == 0 do k += 1 loop skip
//!   until 1` and its inverse, #743) runs its body once and never completes
//!   a return to its top, so it weighs 1: its blocks weigh what the
//!   code around it weighs (as `recant_mir::cost::graph` reads a literal
//!   fork as one-way).
//! - A block contributes the product of the trip weights of the loops
//!   around it (`weight_graph`, #2048; saturating, clamped to
//!   `MAX_WEIGHT`).
//! - Reachable call targets (`Target::Main` and reachable `call`/`uncall`
//!   callees) propagate call-site weights inter-procedurally from `main`;
//!   cycles (recursion) receive an extra `LOOP_BASE` multiplier.
//! - Each statement charges `w` once per distinct variable it touches
//!   (matching `crate::spill::assign`, which moves a spilled variable into and
//!   out of the pool once per statement), except zero-cost identity updates
//!   (`^= 0`, `+= 0`, `-= 0`, and `rotl`/`rotr` by a multiple of 32), which
//!   emit zero ops and zero spill moves except for one `XORI x, 0` park check
//!   on a resident target in a `Layout::stops()` layout (still zero spill
//!   moves; `recount_spill` re-emits unchanged blocks holding such updates
//!   when a flipped variable changes residency under `stops`), and are skipped
//!   while preserving SSA value-to-var tracking; each `Link::Fork` condition
//!   charges `2 * w` (computed at the branch and uncomputed at the landing).
//! - Variables targeted by `park`/`wake` (`FlagOp::Park` | `FlagOp::Wake`)
//!   are prioritized ahead of non-parked variables, because PISA-T park flags
//!   only exist on registers.
//! - Ties break deterministically by variable index ascending.

use super::MAX_BASE;
use super::pressure::{self, Piece};
use super::weight_graph::{self, MAX_WEIGHT, proc_weights, reachable};
use crate::flow::mem::expr_range;
use recant_mir::ids::IdMap;
use recant_mir::ir::{Block, Expr, FlagOp, Instr, Link, Module, UpdateOp, Value, Values};
use std::cmp::Reverse;

fn is_zero_cost_update(instr: &Instr) -> bool {
    let Instr::Update {
        op,
        e: Expr::Lit(k),
        ..
    } = instr
    else {
        return false;
    };
    match op {
        UpdateOp::Add | UpdateOp::Sub | UpdateOp::Xor => *k == 0,
        UpdateOp::Rotl | UpdateOp::Rotr => k & 31 == 0,
    }
}

pub(crate) fn block_has_zero_cost_var(blk: &Block, flipped: &[usize]) -> bool {
    if flipped.is_empty() || !blk.body.iter().any(is_zero_cost_update) {
        return false;
    }
    let mut val_to_var: IdMap<Value, usize> = IdMap::default();
    fill_values(blk.head.values(), &mut val_to_var);
    for (j, instr) in blk.body.iter().enumerate() {
        match instr {
            Instr::Update { dst, src, .. } => {
                if let Some(&d) = val_to_var.get(src) {
                    if is_zero_cost_update(instr) && flipped.binary_search(&d).is_ok() {
                        return true;
                    }
                    val_to_var.insert(*dst, d);
                }
            }
            Instr::Swap { dst, src } => {
                let a = val_to_var.get(&src.0).copied();
                let b = val_to_var.get(&src.1).copied();
                if let Some(a) = a {
                    val_to_var.insert(dst.0, a);
                }
                if let Some(b) = b {
                    val_to_var.insert(dst.1, b);
                }
            }
            Instr::Mem { dst, src, .. } | Instr::Flag { dst, src, .. } => {
                if let Some(&d) = val_to_var.get(src) {
                    val_to_var.insert(*dst, d);
                }
            }
            Instr::Call { results, .. } => {
                if j + 1 < blk.body.len() {
                    fill_values(results, &mut val_to_var);
                }
            }
        }
    }
    false
}

fn push_unique(touched: &mut Vec<usize>, idx: usize) {
    if !touched.contains(&idx) {
        touched.push(idx);
    }
}

fn charge_expr(e: &Expr, val_to_var: &IdMap<Value, usize>, touched: &mut Vec<usize>) {
    e.each_value(&mut |v| {
        if let Some(&idx) = val_to_var.get(&v) {
            push_unique(touched, idx);
        }
    });
}

fn values_rposition(vals: &Values, target: Value) -> Option<usize> {
    let mut found = None;
    let mut start = 0usize;
    for (first, n) in vals.spans() {
        let off = target.0.wrapping_sub(first.0) as usize;
        if off < n {
            found = Some(start + off);
        }
        start += n;
    }
    found
}

fn charge_expr_slice(e: &Expr, vals: &Values, touched: &mut Vec<usize>) {
    e.each_value(&mut |v| {
        if let Some(idx) = values_rposition(vals, v) {
            push_unique(touched, idx);
        }
    });
}

fn fill_values(vals: &Values, map: &mut IdMap<Value, usize>) {
    map.clear();
    for (i, v) in vals.iter().enumerate() {
        map.insert(v, i);
    }
}

/// What [`walk`] shows of one piece of code of a reachable block, with the
/// block's weight `w` (its procedure's call weight times its loop weight).
pub(super) enum Visit<'a> {
    /// A fork's condition (computed at the branch and again at the landing,
    /// each its own piece of code): the variables it reads.
    Cond {
        w: u64,
        touched: &'a [usize],
        cond: &'a Expr,
    },
    /// A body statement: the variables it touches (the one it updates
    /// first), and whether it is a straight-line statement
    /// ([`crate::spill`]'s stretches; `false` for a call, a flag and a memory
    /// access whose address may be out of bounds, which end a stretch and
    /// are assigned alone).
    Stmt {
        w: u64,
        touched: &'a [usize],
        instr: &'a Instr,
        straight: bool,
    },
    /// The end of a block's body (the end of its last stretch).
    End,
}

pub(super) fn walk_block_with(
    blk: &Block,
    w: u64,
    touched: &mut Vec<usize>,
    val_to_var: &mut IdMap<Value, usize>,
    visit: &mut dyn FnMut(Visit<'_>),
) {
    let has_work = !blk.body.is_empty()
        || matches!(blk.head, Link::Fork(_))
        || matches!(blk.tail, Link::Fork(_));
    if w == 0 || !has_work {
        return;
    }

    if let Link::Fork(f) = &blk.head {
        touched.clear();
        charge_expr_slice(&f.cond, &f.values, touched);
        visit(Visit::Cond {
            w,
            touched,
            cond: &f.cond,
        });
    }

    if blk.body.is_empty() {
        visit(Visit::End);
    } else if blk.body.len() <= 4 {
        let mut base = blk.head.values();
        let mut ov = [(Value(0), 0usize); 8];
        let mut ov_len = 0usize;
        let lookup = |v: Value, base: &Values, ov: &[(Value, usize)], ov_len: usize| {
            for i in (0..ov_len).rev() {
                if ov[i].0 == v {
                    return Some(ov[i].1);
                }
            }
            values_rposition(base, v)
        };
        for (j, instr) in blk.body.iter().enumerate() {
            touched.clear();
            let mut straight = true;
            match instr {
                Instr::Update { dst, src, e, .. } => {
                    let skip = is_zero_cost_update(instr);
                    if let Some(d) = lookup(*src, base, &ov, ov_len) {
                        if !skip {
                            push_unique(touched, d);
                            e.each_value(&mut |v| {
                                if let Some(idx) = lookup(v, base, &ov, ov_len) {
                                    push_unique(touched, idx);
                                }
                            });
                        }
                        ov[ov_len] = (*dst, d);
                        ov_len += 1;
                    }
                    if skip {
                        continue;
                    }
                }
                Instr::Swap { dst, src } => {
                    let a = lookup(src.0, base, &ov, ov_len);
                    let b = lookup(src.1, base, &ov, ov_len);
                    if let Some(a) = a {
                        push_unique(touched, a);
                        ov[ov_len] = (dst.0, a);
                        ov_len += 1;
                    }
                    if let Some(b) = b {
                        push_unique(touched, b);
                        ov[ov_len] = (dst.1, b);
                        ov_len += 1;
                    }
                }
                Instr::Mem { dst, src, addr, .. } => {
                    straight = expr_range(addr).1 < MAX_BASE;
                    if let Some(d) = lookup(*src, base, &ov, ov_len) {
                        push_unique(touched, d);
                        addr.each_value(&mut |v| {
                            if let Some(idx) = lookup(v, base, &ov, ov_len) {
                                push_unique(touched, idx);
                            }
                        });
                        ov[ov_len] = (*dst, d);
                        ov_len += 1;
                    }
                }
                Instr::Flag { dst, src, .. } => {
                    straight = false;
                    if let Some(d) = lookup(*src, base, &ov, ov_len) {
                        push_unique(touched, d);
                        ov[ov_len] = (*dst, d);
                        ov_len += 1;
                    }
                }
                Instr::Call { results, .. } => {
                    straight = false;
                    if j + 1 < blk.body.len() {
                        base = results;
                        ov_len = 0;
                    }
                }
            }
            visit(Visit::Stmt {
                w,
                touched,
                instr,
                straight,
            });
        }
        visit(Visit::End);
    } else {
        fill_values(blk.head.values(), val_to_var);
        for (j, instr) in blk.body.iter().enumerate() {
            touched.clear();
            let mut straight = true;
            match instr {
                Instr::Update { dst, src, e, .. } => {
                    let skip = is_zero_cost_update(instr);
                    if let Some(&d) = val_to_var.get(src) {
                        if !skip {
                            push_unique(touched, d);
                            charge_expr(e, val_to_var, touched);
                        }
                        val_to_var.insert(*dst, d);
                    }
                    if skip {
                        continue;
                    }
                }
                Instr::Swap { dst, src } => {
                    let a = val_to_var.get(&src.0).copied();
                    let b = val_to_var.get(&src.1).copied();
                    if let Some(a) = a {
                        push_unique(touched, a);
                        val_to_var.insert(dst.0, a);
                    }
                    if let Some(b) = b {
                        push_unique(touched, b);
                        val_to_var.insert(dst.1, b);
                    }
                }
                Instr::Mem { dst, src, addr, .. } => {
                    straight = expr_range(addr).1 < MAX_BASE;
                    if let Some(&d) = val_to_var.get(src) {
                        push_unique(touched, d);
                        charge_expr(addr, val_to_var, touched);
                        val_to_var.insert(*dst, d);
                    }
                }
                Instr::Flag { dst, src, .. } => {
                    straight = false;
                    if let Some(&d) = val_to_var.get(src) {
                        push_unique(touched, d);
                        val_to_var.insert(*dst, d);
                    }
                }
                Instr::Call { results, .. } => {
                    straight = false;
                    if j + 1 < blk.body.len() {
                        fill_values(results, val_to_var);
                    }
                }
            }
            visit(Visit::Stmt {
                w,
                touched,
                instr,
                straight,
            });
        }
        visit(Visit::End);
    }

    if let Link::Fork(f) = &blk.tail {
        touched.clear();
        charge_expr_slice(&f.cond, &f.values, touched);
        visit(Visit::Cond {
            w,
            touched,
            cond: &f.cond,
        });
    }
}

/// Show `visit` every piece of code of every reachable block of `m` that has
/// work, in order.
pub(super) fn walk(m: &Module, visit: &mut dyn FnMut(Visit<'_>)) {
    let procs = reachable(m, &weight_graph::module_writes(m).unwrap_or_default());
    let pweights = proc_weights(&procs);
    let mut touched = Vec::with_capacity(16);
    let mut val_to_var: IdMap<Value, usize> = IdMap::default();

    for ((_, code, loop_weights), pw) in procs.iter().zip(pweights) {
        if pw == 0 {
            continue;
        }
        for (b, blk) in code.blocks.iter().enumerate() {
            let w = pw.saturating_mul(loop_weights[b]).min(MAX_WEIGHT);
            walk_block_with(blk, w, &mut touched, &mut val_to_var, visit);
        }
    }
}

pub(super) fn rank_and_stretches(m: &Module) -> (Vec<usize>, usize, Vec<Vec<Piece>>) {
    let n = m.vars.len();
    let mut scores = vec![0u64; n];
    let mut parked = vec![false; n];
    let mut stretches: Vec<Vec<Piece>> = Vec::new();
    let mut cur: Vec<Piece> = Vec::new();
    walk(m, &mut |v| {
        match &v {
            Visit::Cond { w, touched, .. } => {
                let cw = w.saturating_mul(2);
                for &i in *touched {
                    scores[i] = scores[i].saturating_add(cw);
                }
            }
            Visit::Stmt {
                w, touched, instr, ..
            } => {
                if let Instr::Flag { op, .. } = instr
                    && matches!(op, FlagOp::Park { .. } | FlagOp::Wake { .. })
                    && let Some(&d) = touched.first()
                {
                    parked[d] = true;
                }
                for &i in *touched {
                    scores[i] = scores[i].saturating_add(*w);
                }
            }
            Visit::End => {}
        }
        pressure::push_visit(&mut stretches, &mut cur, v);
    });
    if !cur.is_empty() {
        stretches.push(cur);
    }
    let mut ranked: Vec<usize> = (0..n).collect();
    ranked.sort_by_key(|&i| (Reverse(parked[i]), Reverse(scores[i]), i));
    let forced = parked.iter().filter(|p| **p).count();
    (ranked, forced, stretches)
}

/// Loop-weighted access score and `park`/`wake` residency flag for every
/// store variable `0..m.vars.len()`.
fn score_module(m: &Module) -> (Vec<u64>, Vec<bool>) {
    let nvars = m.vars.len();
    let mut scores = vec![0u64; nvars];
    let mut parked = vec![false; nvars];
    walk(m, &mut |v| {
        let (w, touched) = match v {
            Visit::Cond { w, touched, .. } => (w.saturating_mul(2), touched),
            Visit::Stmt {
                w, touched, instr, ..
            } => {
                let op = match instr {
                    Instr::Flag { op, .. } => Some(op),
                    _ => None,
                };
                if matches!(op, Some(FlagOp::Park { .. } | FlagOp::Wake { .. }))
                    && let Some(&d) = touched.first()
                {
                    parked[d] = true;
                }
                (w, touched)
            }
            Visit::End => return,
        };
        for &i in touched {
            scores[i] = scores[i].saturating_add(w);
        }
    });
    (scores, parked)
}

/// Loop-weighted access score for every variable `0..m.vars.len()`.
pub fn weights(m: &Module) -> Vec<u64> {
    score_module(m).0
}

#[cfg(test)]
#[path = "weight_tests.rs"]
mod tests;
