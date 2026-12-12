//! Loop-depth-weighted variable access scoring for spilled register
//! allocation (#624).
//!
//! When a module has more than [`super::MAX_RESIDENT`] variables and must
//! spill, we rank variables by their estimated dynamic access frequency so
//! loop-hot variables stay in resident registers (`r1..=rk`, k chosen by
//! `super::pressure`, #731) and cold setup/teardown or unused variables live
//! in the spill frame. [`walk`] shows each piece of code to both.
//!
//! - Each block's loop nesting depth `d` is computed from `begin` using the
//!   structured region rules (`recant_mir::regions`): entering a `Region::Loop`
//!   head via its entry label (`labels[0]`) increments `d`, and exiting a
//!   `Region::Loop` tail via its exit label (`labels[0]`) decrements `d`.
//!   A loop whose exit condition or entry assertion is a nonzero literal
//!   (e.g. the lifter's one-iteration mark `from k == 0 do k += 1 loop skip
//!   until 1` and its inverse, #743) runs its body once and never completes
//!   a return to its top, so it adds no depth: its blocks weigh what the
//!   code around it weighs (as `recant_mir::cost::graph` reads a literal
//!   fork as one-way).
//! - A block at loop depth `d` contributes weight
//!   `LOOP_BASE^min(d, MAX_DEPTH)` (saturating arithmetic, clamped to
//!   `MAX_WEIGHT`).
//! - Reachable call targets (`Target::Main` and reachable `call`/`uncall`
//!   callees) propagate call-site weights inter-procedurally from `main`;
//!   cycles (recursion) receive an extra `LOOP_BASE` multiplier.
//! - Each statement charges `w` once per distinct variable it touches
//!   (matching `crate::spill::assign`, which moves a spilled variable into and
//!   out of the pool once per statement); each `Link::Fork` condition charges
//!   `2 * w` (computed at the branch and uncomputed at the landing).
//! - Variables targeted by `park`/`wake` (`FlagOp::Park` | `FlagOp::Wake`)
//!   are prioritized ahead of non-parked variables, because PISA-T park flags
//!   only exist on registers.
//! - Ties break deterministically by variable index ascending.

use super::MAX_BASE;
use super::pressure::{self, Piece};
use crate::flow::mem::expr_range;
use crate::{Target, callees};
use recant_mir::ids::IdMap;
use recant_mir::ir::{Block, Expr, FlagOp, Instr, Label, Link, Module, Proc, Region, Value};
use std::borrow::Cow;
use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// Exponential weight per loop nesting level.
const LOOP_BASE: u64 = 16;
/// Maximum loop depth exponent (`16^12 = 2^48`, leaving headroom in `u64`).
const MAX_DEPTH: u32 = 12;
/// Maximum per-procedure / per-block weight multiplier.
const MAX_WEIGHT: u64 = 1u64 << 48;

fn depth_weight(depth: u32) -> u64 {
    LOOP_BASE.saturating_pow(depth.min(MAX_DEPTH))
}

/// Whether `cond` is a nonzero literal: as a loop's exit condition it
/// always leaves the loop, and as its top's entry assertion it makes every
/// return to the top assert falsely. Either way the body runs once.
pub(crate) fn single_trip(cond: &Expr) -> bool {
    matches!(cond, Expr::Lit(v) if *v != 0)
}

/// Loop nesting depth of every block in `p`, walked from its `begin` block:
/// the loops around it (each named by its back label), less the loops whose
/// exit is [`single_trip`].
fn block_depths(p: &Proc) -> Vec<u32> {
    let n = p.blocks.len();
    if n == 0 {
        return Vec::new();
    }
    let mut heads: IdMap<Label, usize> = IdMap::default();
    for (b, blk) in p.blocks.iter().enumerate() {
        for &l in blk.head.labels() {
            heads.insert(l, b);
        }
    }
    let begin = p
        .blocks
        .iter()
        .position(|b| matches!(b.head, Link::Ends(_)))
        .unwrap_or(0);
    // the top a back label returns to asserts a nonzero literal: coming
    // back always asserts falsely (the inverse of a single-trip exit)
    let top_asserts_once = |back: Label| {
        heads.get(&back).is_some_and(|&t| {
            matches!(&p.blocks[t].head, Link::Fork(g) if g.labels[1] == back && single_trip(&g.cond))
        })
    };
    let mut loops: Vec<Option<Vec<Label>>> = vec![None; n];
    let mut once: HashSet<Label> = HashSet::new();
    let mut work: Vec<(usize, Option<Label>, Vec<Label>)> = vec![(begin, None, Vec::new())];
    while let Some((b, via, mut inner)) = work.pop() {
        if loops[b].is_some() {
            continue;
        }
        let blk = &p.blocks[b];
        if let (Link::Fork(f), Some(l)) = (&blk.head, via)
            && f.region == Region::Loop
            && l == f.labels[0]
        {
            inner.push(f.labels[1]);
        }
        let mut push = |l: Label, around: Vec<Label>| {
            if let Some(&next) = heads.get(&l) {
                work.push((next, Some(l), around));
            }
        };
        match &blk.tail {
            Link::Ends(_) => {}
            Link::Jump(l, _) => push(*l, inner.clone()),
            Link::Fork(f) => match f.region {
                Region::If => {
                    push(f.labels[0], inner.clone());
                    push(f.labels[1], inner.clone());
                }
                Region::Loop => {
                    if let Some(&back) = inner.last()
                        && (single_trip(&f.cond) || top_asserts_once(back))
                    {
                        once.insert(back);
                    }
                    let mut outer = inner.clone();
                    outer.pop();
                    push(f.labels[0], outer);
                    push(f.labels[1], inner.clone());
                }
            },
        }
        loops[b] = Some(inner);
    }
    loops
        .into_iter()
        .map(|around| {
            let around = around.unwrap_or_default();
            around.iter().filter(|l| !once.contains(l)).count() as u32
        })
        .collect()
}

/// Reachable targets from `Target::Main`, each with its code and block loop
/// depths.
fn reachable<'a>(m: &'a Module) -> Vec<(Target, Cow<'a, Proc>, Vec<u32>)> {
    let mut found = vec![Target::Main];
    let mut out = Vec::new();
    let mut k = 0;
    while let Some(&t) = found.get(k) {
        k += 1;
        let Some(code) = t.code(m) else {
            continue;
        };
        for c in callees(&code) {
            if !found.contains(&c) {
                found.push(c);
            }
        }
        let depths = block_depths(&code);
        out.push((t, code, depths));
    }
    out
}

/// Propagate inter-procedural call-site weights from `Target::Main` (index 0).
fn proc_weights(procs: &[(Target, Cow<'_, Proc>, Vec<u32>)]) -> Vec<u64> {
    let n = procs.len();
    if n == 0 {
        return Vec::new();
    }
    let index: HashMap<Target, usize> = procs
        .iter()
        .enumerate()
        .map(|(i, (t, _, _))| (*t, i))
        .collect();
    // weighted call edges: (caller_idx, callee_idx, edge_weight)
    let mut edges: Vec<Vec<(usize, u64)>> = vec![Vec::new(); n];
    for (u, (_, code, depths)) in procs.iter().enumerate() {
        let mut by_callee: HashMap<usize, u64> = HashMap::new();
        for (b, blk) in code.blocks.iter().enumerate() {
            let bw = depth_weight(depths[b]);
            for instr in &blk.body {
                if let Instr::Call { dir, proc, .. } = instr
                    && let Some(&v) = index.get(&Target::Proc(*proc, *dir))
                {
                    let entry = by_callee.entry(v).or_insert(0);
                    *entry = entry.saturating_add(bw).min(MAX_WEIGHT);
                }
            }
        }
        edges[u] = by_callee.into_iter().collect();
    }
    let step = |cur: &[u64]| -> Vec<u64> {
        let mut next = vec![0u64; n];
        next[0] = 1;
        for (u, &wu) in cur.iter().enumerate() {
            if wu == 0 {
                continue;
            }
            for &(v, ew) in &edges[u] {
                let add = wu.saturating_mul(ew).min(MAX_WEIGHT);
                next[v] = next[v].saturating_add(add).min(MAX_WEIGHT);
            }
        }
        next
    };
    let mut cur = vec![0u64; n];
    cur[0] = 1;
    let mut converged = false;
    for _ in 0..n {
        let next = step(&cur);
        if next == cur {
            converged = true;
            break;
        }
        cur = next;
    }
    if !converged {
        let next = step(&cur);
        for (c, nx) in cur.iter_mut().zip(&next) {
            if *nx > *c {
                *c = nx.saturating_mul(LOOP_BASE).min(MAX_WEIGHT);
            } else {
                *c = *nx;
            }
        }
    }
    cur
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

fn charge_expr_slice(e: &Expr, vals: &[Value], touched: &mut Vec<usize>) {
    e.each_value(&mut |v| {
        if let Some(idx) = vals.iter().rposition(|w| *w == v) {
            push_unique(touched, idx);
        }
    });
}

fn fill_values(vals: &[Value], map: &mut IdMap<Value, usize>) {
    map.clear();
    for (i, &v) in vals.iter().enumerate() {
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

/// Reachable targets of `m`, their blocks, and each block's effective weight
/// (`0` when the target has weight `0`).
pub(super) fn target_block_weights(m: &Module) -> Vec<(Target, Vec<Arc<Block>>, Vec<u64>)> {
    let procs = reachable(m);
    let pweights = proc_weights(&procs);
    procs
        .into_iter()
        .zip(pweights)
        .map(|((t, code, depths), pw)| {
            let weights = depths
                .iter()
                .map(|&d| {
                    if pw == 0 {
                        0
                    } else {
                        pw.saturating_mul(depth_weight(d)).min(MAX_WEIGHT)
                    }
                })
                .collect();
            (t, code.blocks.clone(), weights)
        })
        .collect()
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
        let lookup = |v: Value, base: &[Value], ov: &[(Value, usize)], ov_len: usize| {
            for i in (0..ov_len).rev() {
                if ov[i].0 == v {
                    return Some(ov[i].1);
                }
            }
            base.iter().rposition(|w| *w == v)
        };
        for (j, instr) in blk.body.iter().enumerate() {
            touched.clear();
            let mut straight = true;
            match instr {
                Instr::Update { dst, src, e, .. } => {
                    if let Some(d) = lookup(*src, base, &ov, ov_len) {
                        push_unique(touched, d);
                        e.each_value(&mut |v| {
                            if let Some(idx) = lookup(v, base, &ov, ov_len) {
                                push_unique(touched, idx);
                            }
                        });
                        ov[ov_len] = (*dst, d);
                        ov_len += 1;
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
                    if let Some(&d) = val_to_var.get(src) {
                        push_unique(touched, d);
                        charge_expr(e, val_to_var, touched);
                        val_to_var.insert(*dst, d);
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
    let procs = reachable(m);
    let pweights = proc_weights(&procs);
    let mut touched = Vec::with_capacity(16);
    let mut val_to_var: IdMap<Value, usize> = IdMap::default();

    for ((_, code, depths), pw) in procs.iter().zip(pweights) {
        if pw == 0 {
            continue;
        }
        for (b, blk) in code.blocks.iter().enumerate() {
            let w = pw.saturating_mul(depth_weight(depths[b])).min(MAX_WEIGHT);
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

/// Loop-depth-weighted access score and `park`/`wake` residency flag for every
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

/// Loop-depth-weighted access score for every variable `0..m.vars.len()`.
pub fn weights(m: &Module) -> Vec<u64> {
    score_module(m).0
}
