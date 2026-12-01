//! The staggered issue order of one PE's straight-line code (#1056): an
//! adder issue only in the cycles `phase`, `phase + period`, …, and in the
//! other cycles a one-level operation (XOR, rotation, port move), so that
//! `period` PEs of phases 0..period keep one adder issue in every cycle.
//!
//! The tank trace ([`crate::tank_trace`]) loads a cycle with its highest
//! phase, phase 0 when every operation issues at the cycle's first tick:
//! an addition's 504 SE over its 7 levels put 72 stages there, any
//! one-level operation or port move 32. Four PEs issuing one addition and
//! three one-level operations in every cycle load every cycle alike. The
//! code is reordered only within its dependences (each register's reads
//! and writes keep their order), so the PE computes what the code says.
//!
//! In a cycle with no ready addition the PE issues a one-level operation
//! (one addition short: 40 stages of the four PEs' 168), and with nothing
//! ready a `NOP`. Which one-level operation: an ancestor of the addition
//! whose missing ancestors are fewest (it can issue soonest), else the
//! ready operation with the most additions after it.

use crate::op::{Class, NREGS, Op};

/// The additions [`order`] looks ahead to, in code order.
const LOOKAHEAD: usize = 8;

/// The dependences of `ops`: for each, the earlier operations it waits
/// for (every write of a register waits for the register's last write and
/// its reads since; a read waits for the last write).
fn preds(ops: &[Op]) -> Vec<Vec<usize>> {
    let mut last: [Option<usize>; NREGS] = [None; NREGS];
    let mut reads: Vec<Vec<usize>> = vec![Vec::new(); NREGS];
    let mut out = Vec::with_capacity(ops.len());
    for (i, op) in ops.iter().enumerate() {
        let w: Vec<usize> = op.writes().iter().map(|r| r.index()).collect();
        let mut p: Vec<usize> = Vec::new();
        for r in op.reads().iter().map(|r| r.index()) {
            p.extend(last[r]);
        }
        for &r in &w {
            p.extend(last[r]);
            p.extend(reads[r].iter().copied());
        }
        p.sort_unstable();
        p.dedup();
        for r in op.reads().iter().map(|r| r.index()) {
            reads[r].push(i);
        }
        for &r in &w {
            last[r] = Some(i);
            reads[r].clear();
        }
        out.push(p);
    }
    out
}

/// Whether `op` is an adder issue.
fn adds(op: Op) -> bool {
    op.class() == Class::Adder
}

/// The issue order of `ops` at `phase` of `period`: per cycle, the index
/// of the operation issued, or `None` for a `NOP` (module docs).
pub fn order(ops: &[Op], phase: usize, period: usize) -> Vec<Option<usize>> {
    let pred = preds(ops);
    let n = ops.len();
    let mut after = vec![0usize; n];
    let mut succ: Vec<Vec<usize>> = vec![Vec::new(); n];
    for (i, p) in pred.iter().enumerate() {
        for &j in p {
            succ[j].push(i);
        }
    }
    for i in (0..n).rev() {
        let below = succ[i].iter().map(|&j| after[j]).max().unwrap_or(0);
        after[i] = below + usize::from(adds(ops[i]));
    }
    let mut issued = vec![false; n];
    let ready = |issued: &[bool], i: usize| !issued[i] && pred[i].iter().all(|&j| issued[j]);
    let best = |c: &[usize]| {
        c.iter()
            .copied()
            .max_by_key(|&i| (after[i], usize::MAX - i))
    };
    let mut out = Vec::new();
    let mut left = n;
    while left > 0 {
        let cycle = out.len();
        let pick = if cycle % period == phase {
            let r: Vec<usize> = (0..n)
                .filter(|&i| adds(ops[i]) && ready(&issued, i))
                .collect();
            best(&r).or_else(|| one_level(ops, &pred, &issued, &best))
        } else {
            one_level(ops, &pred, &issued, &best)
        };
        if let Some(i) = pick {
            issued[i] = true;
            left -= 1;
        }
        out.push(pick);
    }
    out
}

/// The one-level operation to issue (module docs), if any is ready.
fn one_level(
    ops: &[Op],
    pred: &[Vec<usize>],
    issued: &[bool],
    best: &dyn Fn(&[usize]) -> Option<usize>,
) -> Option<usize> {
    let ready = |i: usize| !issued[i] && pred[i].iter().all(|&j| issued[j]);
    let mut target: Option<(usize, Vec<usize>)> = None;
    let next = (0..ops.len()).filter(|&i| adds(ops[i]) && !issued[i]);
    for a in next.take(LOOKAHEAD) {
        let missing = ancestors(pred, issued, a);
        if missing.iter().any(|&j| adds(ops[j])) {
            continue;
        }
        if target.as_ref().is_none_or(|(_, m)| missing.len() < m.len()) {
            target = Some((a, missing));
        }
    }
    let toward: Vec<usize> = target
        .map(|(_, m)| m.into_iter().filter(|&j| ready(j)).collect())
        .unwrap_or_default();
    if !toward.is_empty() {
        return best(&toward);
    }
    let any: Vec<usize> = (0..ops.len())
        .filter(|&i| !adds(ops[i]) && ready(i))
        .collect();
    best(&any)
}

/// The operations not yet issued that `a` waits for, directly or not.
fn ancestors(pred: &[Vec<usize>], issued: &[bool], a: usize) -> Vec<usize> {
    let mut seen = vec![false; pred.len()];
    let mut stack = vec![a];
    let mut out = Vec::new();
    while let Some(x) = stack.pop() {
        for &j in &pred[x] {
            if !issued[j] && !seen[j] {
                seen[j] = true;
                out.push(j);
                stack.push(j);
            }
        }
    }
    out
}
