//! The recursion rule of the worst case (#417, slice 3 of #24;
//! `crate::cost`, module doc, The recursion rule): a procedure that calls
//! itself, bounded by a counter that each nested call moves by the same
//! odd literal, and a guard on the counter that every self call is past.
//! The rule reads the procedure's blocks only; its bound is a number of
//! activations, nested in one chain.

use super::bound::{Delta, Side, equalities, order, span};
use super::graph::{Graph, ends};
use super::{Refused, Unbounded};
use crate::interp::Site;
use crate::ir::{Block, Dir, Instr, Link, Proc};

/// A self-recursive procedure's chain in one direction: at most
/// `activations` nested activations, one of each depth.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Chain {
    /// The activations of a run, the outermost included.
    pub(crate) activations: u64,
    /// The first self call.
    pub(crate) site: Site,
    /// Every `(guard_block, true_label)` and counter slot that bounds `p` (#476).
    pub(crate) guards: Vec<((usize, crate::ir::Label), usize)>,
}

/// The self calls of `p`, procedure `me.0` of its table: the calls of
/// `me.0`, with their sites and their direction.
pub(crate) fn self_calls(p: &Proc, me: usize) -> Vec<(usize, usize, Dir)> {
    let mut out = Vec::new();
    for (b, blk) in p.blocks.iter().enumerate() {
        for (k, i) in blk.body.iter().enumerate() {
            if let Instr::Call { dir, proc, .. } = i
                && *proc == me
            {
                out.push((b, k, *dir));
            }
        }
    }
    out
}

/// The self calls of `p` (procedure `me` of its table) in each block.
pub(crate) fn calls_by_block(p: &Proc, me: usize) -> Vec<[u64; 1]> {
    let mut out = vec![[0]; p.blocks.len()];
    for (b, _, _) in self_calls(p, me) {
        out[b][0] += 1;
    }
    out
}

/// A pass's change of a variable in direction `dir`: a backward pass
/// undoes a forward one.
fn oriented(d: Delta, dir: Dir) -> Delta {
    match (d, dir) {
        (Delta::Off(o), Dir::Backward) => Delta::Off(o.wrapping_neg()),
        _ => d,
    }
}

/// What a pass of `blk` in direction `dir` does to variable `k` before
/// its statement `at` (a call) passes its arguments: forward the
/// statements before it, backward the tail and the statements after it.
pub(crate) fn before(
    blk: &Block,
    n: usize,
    writes: &[Vec<bool>],
    at: usize,
    dir: Dir,
    k: usize,
) -> Delta {
    let d = match dir {
        Dir::Forward => span(blk, n, writes, 0..at, false),
        Dir::Backward => span(blk, n, writes, at + 1..blk.body.len(), true),
    };
    oriented(d.get(k).copied().unwrap_or(Delta::Any), dir)
}

/// Variable `k`'s offset from its word at the procedure's start, at the
/// start of each block's pass in direction `dir`: `None` not reached,
/// `Some(None)` written otherwise, or two paths that disagree.
fn flow(p: &Proc, g: &Graph, writes: &[Vec<bool>], k: usize) -> Vec<Option<Option<u32>>> {
    let n = p.blocks.first().map_or(0, |b| b.head.values().len());
    let pass: Vec<Delta> = p
        .blocks
        .iter()
        .map(|b| {
            let d = span(b, n, writes, 0..b.body.len(), true);
            oriented(d.get(k).copied().unwrap_or(Delta::Any), g.dir)
        })
        .collect();
    let mut at: Vec<Option<Option<u32>>> = vec![None; p.blocks.len()];
    let Some(entry) = g.entry else { return at };
    at[entry] = Some(Some(0));
    let mut work = vec![entry];
    while let Some(b) = work.pop() {
        let out = match (at[b], pass[b]) {
            (Some(Some(o)), Delta::Off(d)) => Some(o.wrapping_add(d)),
            _ => None,
        };
        for e in &g.succ[b] {
            let joined = match at[e.to] {
                None => Some(out),
                Some(x) if x == out => continue,
                Some(_) => Some(None),
            };
            if at[e.to] != joined {
                at[e.to] = joined;
                work.push(e.to);
            }
        }
    }
    at
}

/// Is no block holding a self call (`calls`) reached from the entry when
/// block `guard`'s jumps by `label` are cut?
fn past(g: &Graph, guard: usize, label: crate::ir::Label, calls: &[bool]) -> bool {
    let Some(entry) = g.entry else { return true };
    let mut seen = vec![false; g.succ.len()];
    let mut stack = vec![entry];
    seen[entry] = true;
    while let Some(b) = stack.pop() {
        if calls[b] {
            return false;
        }
        for e in &g.succ[b] {
            if (b == guard && e.label == label) || seen[e.to] {
                continue;
            }
            seen[e.to] = true;
            stack.push(e.to);
        }
    }
    true
}

/// The chain of `p`, procedure `me.0` of its table, run in direction
/// `dir`, with `writes` the procedures' write sets: `None` when `p` makes
/// no self call. A self call is a call of `me.0` in direction `me.1` (the
/// same code, run the same way). Any other call of `me.0`, or a self
/// call that no guard and counter bound, is [`Unbounded::SelfCall`] with
/// the condition that fails (module doc of `crate::cost`, The recursion
/// rule).
pub(crate) fn chain(
    p: &Proc,
    me: (usize, Dir),
    writes: &[Vec<bool>],
    dir: Dir,
) -> Result<Option<Chain>, Unbounded> {
    let sites = self_calls(p, me.0);
    let Some(&(b0, k0, _)) = sites.first() else {
        return Ok(None);
    };
    let site = Site::Instr(b0, k0);
    let refused = |why| Unbounded::SelfCall {
        site,
        dir,
        why,
        other: false,
    };
    if sites.iter().any(|s| s.2 != me.1) {
        return Err(refused(Refused::Uncall));
    }
    let mut why = Refused::Guard;
    let n = p.blocks.first().map_or(0, |b| b.head.values().len());
    let g = Graph::new(p, dir);
    let mut calls = vec![false; p.blocks.len()];
    for s in &sites {
        calls[s.0] = true;
    }
    let mut guards = Vec::new();
    let mut activations = u64::MAX;
    for (gb, blk) in p.blocks.iter().enumerate() {
        let Link::Fork(f) = ends(blk, dir).1 else {
            continue;
        };
        for (k, side) in equalities(&f.cond, &f.values) {
            let Side::Lit(_) = side else { continue };
            // every path to a self call passes the guard's false label.
            // So the counter's word at the guard needs no check of its own:
            // a word not known there (written otherwise, or two paths that
            // disagree) is not known past the false label either, and
            // `flow` carries that to every self call, where the step below
            // must be known
            if !past(&g, gb, f.labels[1], &calls) {
                continue;
            }
            why = Refused::Step;
            let at = flow(p, &g, writes, k);
            // its step at each self call: known, and the same at each
            let mut step = None;
            for &(b, j, _) in &sites {
                let d = match (at[b], before(&p.blocks[b], n, writes, j, dir, k)) {
                    (Some(Some(o)), Delta::Off(d)) => Some(o.wrapping_add(d)),
                    _ => None,
                };
                step = match (step, d) {
                    (None, Some(d)) => Some(Some(d)),
                    (Some(Some(x)), Some(d)) if x == d => Some(Some(d)),
                    _ => Some(None),
                };
            }
            // an odd step meets every word: the guard's literal within
            // 2^32 activations
            if let Some(Some(d)) = step
                && d % 2 == 1
            {
                activations = activations.min(order(d));
                guards.push(((gb, f.labels[0]), k));
            }
        }
    }
    if !guards.is_empty() {
        return Ok(Some(Chain {
            activations,
            site,
            guards,
        }));
    }
    Err(refused(why))
}
