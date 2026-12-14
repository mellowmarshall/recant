//! Inductive variable-preservation summary for self-recursive procedures
//! (`rec_in_loop.rc`, #476): proves which store slots every returning
//! activation of `p` (in both forward and backward runs) leaves unchanged.

use super::bound::{Delta, Rules, Shape, Side, equalities};
use super::chains::untouched;
use super::graph::{Graph, ends};
use super::plan::{Level, Loop, Node, Plan, blocks};
use super::recur;
use crate::invert::Oriented;
use crate::ir::{Block, Dir, Expr, FlagOp, Label, Link, Proc, UpdateOp, Value};
use std::collections::HashMap;

/// Symbolic value of slot `k` relative to its entry word `k_in` and at most
/// one untouched slot `u != k` (`(u, true)` for `+u`, `(u, false)` for `-u`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Known {
    /// Unreached node.
    Unreached,
    /// `k == k_in + (±u) + off` (mod 2^32).
    Rel {
        var: Option<(usize, bool)>,
        off: u32,
    },
    /// `k_in` is pinned to a constant, and `k == (±u) + off` (mod 2^32).
    Pinned {
        k_in: u32,
        var: Option<(usize, bool)>,
        off: u32,
    },
    /// Not tracked.
    Unknown,
}

impl Known {
    fn normalize(self) -> Known {
        match self {
            Known::Pinned {
                k_in,
                var: None,
                off,
            } if off == k_in => Known::Rel { var: None, off: 0 },
            other => other,
        }
    }

    fn join(self, other: Known) -> Known {
        match (self, other) {
            (Known::Unreached, x) | (x, Known::Unreached) => x,
            (a, b) if a == b => a,
            _ => Known::Unknown,
        }
    }

    fn add_lit(self, c: u32) -> Known {
        match self {
            Known::Rel { var, off } => Known::Rel {
                var,
                off: off.wrapping_add(c),
            },
            Known::Pinned { k_in, var, off } => Known::Pinned {
                k_in,
                var,
                off: off.wrapping_add(c),
            }
            .normalize(),
            other => other,
        }
    }

    fn add_var(self, u: usize, pos: bool) -> Known {
        let step = |cur: Option<(usize, bool)>| match cur {
            None => Some(Some((u, pos))),
            Some((v, s)) if v == u && s != pos => Some(None),
            _ => None,
        };
        match self {
            Known::Rel { var, off } => match step(var) {
                Some(nv) => Known::Rel { var: nv, off },
                None => Known::Unknown,
            },
            Known::Pinned { k_in, var, off } => match step(var) {
                Some(nv) => Known::Pinned { k_in, var: nv, off }.normalize(),
                None => Known::Unknown,
            },
            other => other,
        }
    }
}

/// Loop shape arrays (`members`, `entries`, `returns`) for `lp` inside `g`
/// over the `reachable` blocks of `top`.
pub(crate) fn loop_links(
    g: &Graph,
    reachable: &[bool],
    lp: &Loop,
) -> (Vec<bool>, Vec<Label>, Vec<Label>) {
    let n = g.succ.len();
    let mut members = vec![false; n];
    for &b in &lp.blocks {
        members[b] = true;
    }
    let mut entries = Vec::new();
    let mut returns = Vec::new();
    for u in (0..n).filter(|&u| reachable[u]) {
        for e in &g.succ[u] {
            if e.to == lp.top {
                match members[u] {
                    true => returns.push(e.label),
                    false => entries.push(e.label),
                }
            }
        }
    }
    (members, entries, returns)
}

/// Step `st` for slot `k` across one pass of `blk` in `dir`.
fn step_block(
    blk: &Block,
    n: usize,
    dir: Dir,
    w_cur: &[Vec<bool>],
    fixed: &[bool],
    k: usize,
    mut st: Known,
) -> Known {
    if matches!(st, Known::Unreached | Known::Unknown) {
        return st;
    }
    let (in_link, out_link) = ends(blk, dir);
    if in_link.values().len() != n || out_link.values().len() != n {
        return Known::Unknown;
    }
    let mut slot_of: HashMap<Value, usize> = in_link
        .values()
        .iter()
        .enumerate()
        .map(|(i, v)| (v, i))
        .collect();
    let indices: Vec<usize> = match dir {
        Dir::Forward => (0..blk.body.len()).collect(),
        Dir::Backward => (0..blk.body.len()).rev().collect(),
    };
    for idx in indices {
        match Oriented::of(&blk.body[idx], dir) {
            Oriented::Update { op, dst, src, e } => {
                let s = slot_of.remove(&src);
                if let Some(s) = s {
                    slot_of.insert(dst, s);
                }
                if s == Some(k) {
                    st = match (op, e) {
                        (UpdateOp::Add, Expr::Lit(c)) => st.add_lit(*c),
                        (UpdateOp::Sub, Expr::Lit(c)) => st.add_lit(c.wrapping_neg()),
                        (UpdateOp::Xor | UpdateOp::Rotl | UpdateOp::Rotr, Expr::Lit(0)) => st,
                        (UpdateOp::Add, Expr::Val(v)) => match slot_of.get(v) {
                            Some(&u) if u != k && fixed.get(u) == Some(&true) => {
                                st.add_var(u, true)
                            }
                            _ => Known::Unknown,
                        },
                        (UpdateOp::Sub, Expr::Val(v)) => match slot_of.get(v) {
                            Some(&u) if u != k && fixed.get(u) == Some(&true) => {
                                st.add_var(u, false)
                            }
                            _ => Known::Unknown,
                        },
                        _ => Known::Unknown,
                    };
                }
            }
            Oriented::Swap { dst, src } => {
                let a = slot_of.remove(&src.0);
                let b = slot_of.remove(&src.1);
                if let (Some(a), Some(b)) = (a, b) {
                    slot_of.insert(dst.0, a);
                    slot_of.insert(dst.1, b);
                }
                if a == Some(k) || b == Some(k) {
                    st = Known::Unknown;
                }
            }
            Oriented::Call {
                proc,
                args,
                results,
                ..
            } => {
                if args.get(k).and_then(|v| slot_of.get(&v)) != Some(&k) {
                    st = Known::Unknown;
                }
                slot_of = results.iter().enumerate().map(|(i, v)| (v, i)).collect();
                if w_cur.get(proc).is_none_or(|w| w.get(k) != Some(&false)) {
                    st = Known::Unknown;
                }
            }
            Oriented::Mem { dst, src, .. } => {
                let s = slot_of.remove(&src);
                if let Some(s) = s {
                    slot_of.insert(dst, s);
                }
                if s == Some(k) {
                    st = Known::Unknown;
                }
            }
            Oriented::Flag { op, dst, src } => {
                let s = slot_of.remove(&src);
                if let Some(s) = s {
                    slot_of.insert(dst, s);
                }
                if s == Some(k) && !matches!(op, FlagOp::Park { .. } | FlagOp::Wake { .. }) {
                    st = Known::Unknown;
                }
            }
        }
        if st == Known::Unknown {
            return Known::Unknown;
        }
    }
    if out_link.values().get(k).and_then(|v| slot_of.get(&v)) != Some(&k) {
        return Known::Unknown;
    }
    st
}

/// Step `st` for slot `k` across a top-level loop `lp` when it exits.
fn step_loop(
    p: &Proc,
    (g, reachable): (&Graph, &[bool]),
    rules: &Rules,
    fixed: &[bool],
    lp: &Loop,
    k: usize,
    st: Known,
) -> Known {
    let dir = g.dir;
    if matches!(st, Known::Unreached | Known::Unknown) {
        return st;
    }
    if lp
        .blocks
        .iter()
        .all(|&b| rules.block_delta(b, k) == Delta::Off(0))
    {
        return st;
    }
    let (members, entries, returns) = loop_links(g, reachable, lp);
    let shape = Shape {
        members: &members,
        top: lp.top,
        inside: &lp.inside,
        backs: &lp.backs,
        entries: &entries,
        returns: &returns,
    };
    if rules.offsets(&shape, k).is_none() {
        return Known::Unknown;
    }
    let Link::Fork(f_in) = ends(&p.blocks[lp.top], dir).0 else {
        return Known::Unknown;
    };
    if entries.is_empty()
        || entries.iter().any(|l| *l != f_in.labels[0])
        || returns.iter().any(|l| *l != f_in.labels[1])
    {
        return Known::Unknown;
    }
    let in_eqs = equalities(&f_in.cond, &f_in.values);
    let pinned_k_in = in_eqs.iter().find_map(|&(ck, side)| {
        if ck != k {
            return None;
        }
        match (st, side) {
            (Known::Rel { var: None, off }, Side::Lit(c)) => Some(c.wrapping_sub(off)),
            (
                Known::Rel {
                    var: Some((u, true)),
                    off,
                },
                Side::Var(v),
            ) if u == v && u != k && fixed.get(u) == Some(&true) => Some(0u32.wrapping_sub(off)),
            (Known::Pinned { k_in, .. }, _) => Some(k_in),
            _ => None,
        }
    });
    let Some(k_in) = pinned_k_in else {
        return Known::Unknown;
    };
    let mut exit_side: Option<Side> = None;
    for &u in &lp.blocks {
        for e in &g.succ[u] {
            if members[e.to] {
                continue;
            }
            let Link::Fork(f_out) = ends(&p.blocks[u], dir).1 else {
                return Known::Unknown;
            };
            if e.label != f_out.labels[0] {
                return Known::Unknown;
            }
            let side =
                equalities(&f_out.cond, &f_out.values)
                    .into_iter()
                    .find_map(|(ck, s)| match (ck == k, s) {
                        (true, Side::Lit(_)) => Some(s),
                        (true, Side::Var(v)) if v != k && fixed.get(v) == Some(&true) => Some(s),
                        _ => None,
                    });
            let Some(side) = side else {
                return Known::Unknown;
            };
            if exit_side.is_some_and(|prev| prev != side) {
                return Known::Unknown;
            }
            exit_side = Some(side);
        }
    }
    match exit_side {
        Some(Side::Lit(c)) => Known::Pinned {
            k_in,
            var: None,
            off: c,
        }
        .normalize(),
        Some(Side::Var(u)) => Known::Pinned {
            k_in,
            var: Some((u, true)),
            off: 0,
        },
        None => Known::Unreached,
    }
}

/// Propagate `Known` states `(in_state, out_state)` for slot `k` across `top`.
pub(crate) fn propagate_level(
    p: &Proc,
    dir: Dir,
    w_cur: &[Vec<bool>],
    fixed: &[bool],
    g: &Graph,
    top: &Level,
    k: usize,
) -> (Vec<Known>, Vec<Known>) {
    let n_vars = p.blocks.first().map_or(0, |b| b.head.values().len());
    let rules = Rules::new(p, dir, w_cur);
    let mut reachable = vec![false; p.blocks.len()];
    for nd in &top.nodes {
        for &b in blocks(nd) {
            reachable[b] = true;
        }
    }
    let len = top.nodes.len();
    let mut ins = vec![Known::Unreached; len];
    let mut outs = vec![Known::Unreached; len];
    ins[top.entry] = Known::Rel { var: None, off: 0 };
    for &v in &top.order {
        let st_in = ins[v];
        let st_out = match &top.nodes[v] {
            Node::Block(b) => step_block(&p.blocks[*b], n_vars, dir, w_cur, fixed, k, st_in),
            Node::Loop(lp) => step_loop(p, (g, &reachable), &rules, fixed, lp, k, st_in),
        };
        outs[v] = st_out;
        for &u in &top.succ[v] {
            ins[u] = ins[u].join(st_out);
        }
    }
    (ins, outs)
}

/// Refine `writes` for self-recursive procedure `me` (`(proc_idx, self_dir)`):
/// slots proven by mutual induction across forward and backward runs to be
/// restored upon every return have `out[me.0][k] = false`.
pub(crate) fn writes_self(p: &Proc, me: (usize, Dir), writes: &[Vec<bool>]) -> Vec<Vec<bool>> {
    let sites = recur::self_calls(p, me.0);
    if sites.is_empty() || sites.iter().any(|s| s.2 != me.1) || me.0 >= writes.len() {
        return writes.to_vec();
    }
    let n_vars = writes[me.0].len();
    let fixed = untouched(p, writes);
    let mut w_cur = writes.to_vec();
    w_cur[me.0] = vec![false; n_vars];
    loop {
        let mut plans = Vec::with_capacity(2);
        for check_dir in [Dir::Forward, Dir::Backward] {
            let Ok(pl) = Plan::new(p, check_dir, &w_cur) else {
                return writes.to_vec();
            };
            plans.push((check_dir, Graph::new(p, check_dir), pl));
        }
        let mut changed = false;
        for k in 0..n_vars {
            if w_cur[me.0][k] || !writes[me.0][k] {
                continue;
            }
            let ok = plans.iter().all(|(check_dir, g, pl)| {
                let Some(top) = &pl.top else { return true };
                let (_, outs) = propagate_level(p, *check_dir, &w_cur, &fixed, g, top, k);
                top.nodes.iter().enumerate().all(|(v, nd)| match nd {
                    Node::Block(b)
                        if outs[v] != Known::Unreached
                            && matches!(ends(&p.blocks[*b], *check_dir).1, Link::Ends(_)) =>
                    {
                        outs[v] == Known::Rel { var: None, off: 0 }
                    }
                    _ => true,
                })
            });
            if !ok {
                w_cur[me.0][k] = true;
                changed = true;
            }
        }
        if !changed {
            return w_cur;
        }
    }
}
