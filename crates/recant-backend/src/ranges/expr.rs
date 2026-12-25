//! Expression-indexed asserted bounds (Pattern 1: `m[base + e]` and Pattern 2:
//! wide `m[(base + lane) + (e + e)]`, both under `assert e < limit`).
//!
//! Facts are normalized to variable positions (`Value(pos)`) and stored in a
//! side table so [`super::Fact`] stays `Copy`.

use super::Fact;
use super::assertion::Adj;
use super::writes::BlockWrites;
use crate::zeros::SlotIndex;
use recant_mir::eval::eval;
use recant_mir::ir::{BinOp, Expr, Instr, Link, Proc, Value};
use recant_mir::print::expr as fmt_expr;
use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};

/// A normalized expression bound `(e, limit)`: `e < limit` (unsigned 32-bit),
/// where every [`Expr::Val`] holds a variable position.
pub type ExprFact = (Expr, u32);

/// Whether `e` reads at least one variable.
pub fn has_val(e: &Expr) -> bool {
    let mut found = false;
    e.each_value(&mut |_| found = true);
    found
}

/// Replace every variable in `e` with its position in `slots`; rejects
/// asserting expressions, closed expressions, and unmapped variables.
pub fn normalize(e: &Expr, slots: &[Value]) -> Option<Expr> {
    normalize_with(e, &|v| slots.iter().position(|w| *w == v))
}

fn normalize_with<F: Fn(Value) -> Option<usize>>(e: &Expr, pos: &F) -> Option<Expr> {
    if e.can_assert() || !has_val(e) {
        return None;
    }
    map_norm(e, pos)
}

fn map_norm<F: Fn(Value) -> Option<usize>>(e: &Expr, pos: &F) -> Option<Expr> {
    Some(match e {
        Expr::Lit(k) => Expr::Lit(*k),
        Expr::Val(v) => Expr::Val(Value(pos(*v)? as u32)),
        Expr::Bin(op, a, b) => Expr::Bin(
            *op,
            Box::new(map_norm(a, pos)?),
            Box::new(map_norm(b, pos)?),
        ),
        Expr::Not(a) => Expr::Not(Box::new(map_norm(a, pos)?)),
        Expr::Shift(op, a, k) => Expr::Shift(*op, Box::new(map_norm(a, pos)?), *k),
        Expr::Wide(lane, args) => Expr::Wide(
            *lane,
            Box::new([
                map_norm(&args[0], pos)?,
                map_norm(&args[1], pos)?,
                map_norm(&args[2], pos)?,
                map_norm(&args[3], pos)?,
            ]),
        ),
    })
}

/// Candidate `(base, expr, doubled)` decompositions of `addr` along its outer
/// closed `Add` spine, including `e + e` when both summands are equal.
pub fn candidates(mut addr: &Expr) -> Vec<(u32, &Expr, bool)> {
    let closed = |e: &Expr| eval(e, &|_| None);
    let mut out = Vec::new();
    let mut base = 0u32;
    loop {
        if has_val(addr) {
            out.push((base, addr, false));
            if let Expr::Bin(BinOp::Add, a, b) = addr
                && a == b
            {
                out.push((base, a, true));
            }
        }
        match addr {
            Expr::Bin(BinOp::Add, a, b) => match (closed(a), closed(b)) {
                (Some(k), None) => {
                    base = base.wrapping_add(k);
                    addr = b;
                }
                (None, Some(k)) => {
                    base = base.wrapping_add(k);
                    addr = a;
                }
                _ => break,
            },
            _ => break,
        }
    }
    out
}

/// Whether `base + factor * (limit - 1) < msize` in 64-bit arithmetic (`factor`
/// is 2 when `doubled`, else 1), preventing 32-bit wrap and covering the last
/// lane of a wide array at `msize`.
pub fn fits(base: u32, limit: u32, doubled: bool, msize: u32) -> bool {
    let factor = if doubled { 2u64 } else { 1u64 };
    limit > 0 && u64::from(base) + factor * u64::from(limit - 1) < u64::from(msize)
}

fn free_positions(e: &Expr) -> Vec<usize> {
    let mut ps = BTreeSet::new();
    e.each_value(&mut |v| {
        ps.insert(v.0 as usize);
    });
    ps.into_iter().collect()
}

struct Interner {
    items: Vec<ExprFact>,
    deps: Vec<Vec<usize>>,
    index: HashMap<ExprFact, usize>,
}

impl Interner {
    fn new() -> Self {
        Self {
            items: Vec::new(),
            deps: Vec::new(),
            index: HashMap::new(),
        }
    }

    fn intern(&mut self, e: Expr, limit: u32) -> usize {
        let key = (e, limit);
        if let Some(&id) = self.index.get(&key) {
            return id;
        }
        let id = self.items.len();
        self.deps.push(free_positions(&key.0));
        self.items.push(key.clone());
        self.index.insert(key, id);
        id
    }
}

fn asserts_expr(link: &Link, wanted: &HashSet<Expr>, interner: &mut Interner) -> Option<usize> {
    let Link::Fork(f) = link else { return None };
    let Expr::Bin(BinOp::Lt, a, b) = &f.cond else {
        return None;
    };
    let Expr::Lit(limit) = **b else { return None };
    if limit == 0 {
        return None;
    }
    let norm = normalize_with(a, &|v| f.values.position(v))?;
    if !wanted.contains(&norm) {
        return None;
    }
    Some(interner.intern(norm, limit))
}

fn gives(
    p: &Proc,
    &(a, t, s, h): &(usize, usize, usize, usize),
    wanted: &HashSet<Expr>,
    interner: &mut Interner,
) -> Vec<usize> {
    let mut out = Vec::new();
    if h == 0
        && let Some(id) = asserts_expr(&p.blocks[s].head, wanted, interner)
    {
        out.push(id);
    }
    if t == 0
        && let Some(id) = asserts_expr(&p.blocks[a].tail, wanted, interner)
        && !out.contains(&id)
    {
        out.push(id);
    }
    out
}

fn kill(facts: &BTreeSet<usize>, w: Option<&BlockWrites>, deps: &[Vec<usize>]) -> BTreeSet<usize> {
    match w {
        None => BTreeSet::new(),
        Some(w) => facts
            .iter()
            .filter(|&&id| deps[id].iter().all(|&p| !w.written_through(p)))
            .copied()
            .collect(),
    }
}

fn bounds(
    p: &Proc,
    adj: &Adj<'_>,
    forward: bool,
    gone: &[bool],
    edge_gives: &[Vec<usize>],
    deps: &[Vec<usize>],
) -> Vec<BTreeSet<usize>> {
    let n = p.blocks.len();
    let all: BTreeSet<usize> = edge_gives.iter().flatten().copied().collect();
    if all.is_empty() {
        return vec![BTreeSet::new(); n];
    }
    let ends = |k: usize| match forward {
        true => matches!(p.blocks[k].head, Link::Ends(_)),
        false => matches!(p.blocks[k].tail, Link::Ends(_)),
    };
    let (in_edges, out_edges) = match forward {
        true => (adj.preds, adj.succs),
        false => (adj.succs, adj.preds),
    };
    let mut at: Vec<BTreeSet<usize>> = (0..n)
        .map(|k| {
            if ends(k) {
                BTreeSet::new()
            } else {
                all.clone()
            }
        })
        .collect();
    let mut todo = VecDeque::with_capacity(n);
    let mut queued = vec![false; n];
    for (k, q) in queued.iter_mut().enumerate() {
        if !ends(k) {
            *q = true;
            todo.push_back(k);
        }
    }
    while let Some(k) = todo.pop_front() {
        queued[k] = false;
        let mut acc: Option<BTreeSet<usize>> = None;
        for &ei in &in_edges[k] {
            if adj.is_dead[ei] {
                continue;
            }
            let (a, _, s, _) = adj.es[ei];
            if forward && gone[a] {
                continue;
            }
            let other = if forward { a } else { s };
            let mut got = kill(&at[other], adj.writes[other].as_ref(), deps);
            got.extend(edge_gives[ei].iter().copied());
            acc = Some(match acc {
                None => got,
                Some(x) => x.intersection(&got).copied().collect(),
            });
        }
        let new = acc.unwrap_or_else(|| all.clone());
        if new != at[k] {
            at[k] = new;
            if !(forward && gone[k]) {
                for &eo in &out_edges[k] {
                    if adj.is_dead[eo] {
                        continue;
                    }
                    let nxt = if forward { adj.es[eo].2 } else { adj.es[eo].0 };
                    if !ends(nxt) && !queued[nxt] {
                        queued[nxt] = true;
                        todo.push_back(nxt);
                    }
                }
            }
        }
    }
    at
}

type Cand = (u32, Expr, bool);

fn best(
    set: &BTreeSet<usize>,
    alive: impl Fn(usize) -> bool,
    cands: &[Cand],
    msize: u32,
    items: &[ExprFact],
) -> Option<usize> {
    let mut chosen: Option<(u32, usize)> = None;
    for &(base, ref e, doubled) in cands {
        for &id in set {
            let (ref fe, limit) = items[id];
            if fe == e && fits(base, limit, doubled, msize) && alive(id) {
                match chosen {
                    None => chosen = Some((limit, id)),
                    Some((prev, _)) if limit < prev => chosen = Some((limit, id)),
                    _ => {}
                }
            }
        }
    }
    chosen.map(|(_, id)| id)
}

/// Extend `facts` and `at` with Pattern 1 and Pattern 2 expression-bounded
/// accesses not already listed in `at`, returning normalized per-block
/// expression facts (empty when no new access is added).
pub(super) fn extend(
    p: &Proc,
    msize: u32,
    adj: &Adj<'_>,
    gone: &[bool],
    facts: &mut [Vec<Fact>],
    at: &mut Vec<(usize, usize)>,
) -> Vec<Vec<ExprFact>> {
    let n = p.blocks.len();
    let existing: HashSet<(usize, usize)> = at.iter().copied().collect();
    let mut wanted: HashSet<Expr> = HashSet::new();
    let mut sites: Vec<(usize, usize, Vec<Cand>)> = Vec::new();
    let mut slots = SlotIndex::default();
    for (k, blk) in p.blocks.iter().enumerate() {
        if adj.writes[k].is_none() || !blk.body.iter().any(|s| matches!(s, Instr::Mem { .. })) {
            continue;
        }
        slots.reset(blk.head.values());
        for (j, s) in blk.body.iter().enumerate() {
            if !existing.contains(&(k, j))
                && let Instr::Mem { addr, .. } = s
                && !crate::flow::mem::proven(addr, msize)
            {
                let mut cands = Vec::new();
                for (base, e, doubled) in candidates(addr) {
                    if let Some(norm) = normalize_with(e, &|v| slots.position(v)) {
                        wanted.insert(norm.clone());
                        cands.push((base, norm, doubled));
                    }
                }
                if !cands.is_empty() {
                    sites.push((k, j, cands));
                }
            }
            slots.step(s);
        }
    }
    if wanted.is_empty() {
        return Vec::new();
    }
    let mut interner = Interner::new();
    let edge_gives: Vec<Vec<usize>> = adj
        .es
        .iter()
        .map(|e| gives(p, e, &wanted, &mut interner))
        .collect();
    if interner.items.is_empty() {
        return Vec::new();
    }
    let fwd = bounds(p, adj, true, gone, &edge_gives, &interner.deps);
    let bwd = bounds(p, adj, false, gone, &edge_gives, &interner.deps);
    let mut need: BTreeSet<(usize, usize)> = BTreeSet::new();
    let mut added = Vec::new();
    for (k, j, cands) in sites {
        let Some(bw) = &adj.writes[k] else { continue };
        let fw = best(
            &fwd[k],
            |id| interner.deps[id].iter().all(|&p| !bw.written_before(p, j)),
            &cands,
            msize,
            &interner.items,
        );
        let Some(id) = fw else { continue };
        let bw_ok = best(
            &bwd[k],
            |id| interner.deps[id].iter().all(|&p| !bw.written_from(p, j)),
            &cands,
            msize,
            &interner.items,
        );
        if bw_ok.is_some() {
            need.insert((k, id));
            added.push((k, j));
        }
    }
    if added.is_empty() {
        return Vec::new();
    }
    let mut work: Vec<_> = need.iter().copied().collect();
    let mut dead_at = BTreeSet::new();
    while let Some((k, id)) = work.pop() {
        for &ei in &adj.preds[k] {
            if adj.is_dead[ei] {
                continue;
            }
            let a = adj.es[ei].0;
            if edge_gives[ei].contains(&id) {
                continue;
            }
            if gone[a] {
                dead_at.insert(a);
            } else if need.insert((a, id)) {
                work.push((a, id));
            }
        }
    }
    let mut more: Vec<usize> = dead_at.iter().copied().collect();
    while let Some(k) = more.pop() {
        for &ei in &adj.preds[k] {
            if adj.is_dead[ei] {
                continue;
            }
            let a = adj.es[ei].0;
            if gone[a] && dead_at.insert(a) {
                more.push(a);
            }
        }
    }
    let mut out = vec![Vec::new(); n];
    for (k, id) in need {
        out[k].push(interner.items[id].clone());
    }
    for fs in &mut out {
        fs.sort_by_key(|(e, limit)| (fmt_expr(e), *limit));
        fs.dedup();
    }
    for k in dead_at {
        facts[k].push(Fact::Dead);
    }
    at.extend(added);
    out
}
