//! **Asserted accesses** (#921, [`asserted`]): with no partial mask in
//! the contract ([`super`]), an access of `main` at `m[i]` or `m[b + i]` leaves out
//! its bounds guard where an assertion keeps `i < n` with `b + n <= msize`
//! (in 64 bits, so `b + i` cannot wrap). `b` is the sum of the closed
//! terms added to `i` (`256 >> 1` as 128, #2048). A `.rc` array access is
//! `if 1 skip skip fi (i < n)`, the access, then the same assertion again
//! (recant-syntax `arrays::lower_access`). [`asserted`] is a must
//! dataflow by variable position, run both ways: a block's head that
//! asserts `i < n` (`Val(i) < Lit(n)`, `n > 0`) gives `Below(i, n)` on
//! its true label, and so does a tail that tests it (#1063: an inverted
//! procedure's form of the same access, `if (i < n) skip skip fi 1`): a
//! run either way crosses that edge only with `i < n`. A write of `i` (a
//! call: of every word) drops it; a fork on a closed condition (`1`,
//! `0 < 2`) never takes its other label, a tail's or (stopping the run) a
//! head's, so that edge
//! gives every fact. Forward it gives the facts at each block's start, backward at
//! each block's end; forward, a block no run reaches ([`Fact::Dead`]:
//! every edge into it is such an edge or comes from such a block) gives
//! nothing to its successors, so the empty block on the never-taken arm
//! of `if 1` does not drop the fact at the assertion's join. The access needs the fact forward from its block's
//! start and backward from its block's end with `i` written by no
//! statement between, so a run in either direction, from any store,
//! reaches it only with `i < n`. The forward facts the access needs, and
//! every block they come through, are this module's [`Fact::Below`]: the
//! simulation certificates claim them at each edge and the access's
//! bound where it runs (recant-smt `sim_range`); the structural check
//! takes the unguarded address `b + i` only under that bound.
//!
//! **Called codes** (#1063, `called`). With no partial mask, every
//! procedure `main` reaches, in either direction, is its own code
//! ([`crate::Target::code`]) and runs [`asserted`] on its own blocks
//! ([`Called`]). Its facts start from nothing at its `begin` block and at
//! its end, as `main`'s do, so they rest on no caller's premise: the
//! simulation certificates claim them at each edge of the callee's own
//! segments, for every call depth.

use super::expr::ExprFact;
use super::path::{Bound, offset};
use super::{Fact, Ranged, pos, writes};
use crate::{Compiled, Target};
use recant_mir::ir::{BinOp, Expr, Fork, Instr, Link, Proc, Value};
use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap, VecDeque};

/// An edge of a procedure: `(pred, tail label index, succ, head label
/// index)`.
pub(super) type Edge = (usize, usize, usize, usize);

/// Every edge of `p`, with the labels' indices.
pub(super) fn labelled(p: &Proc) -> Vec<Edge> {
    let mut heads: HashMap<_, (usize, usize)> = HashMap::new();
    for (k, b) in p.blocks.iter().enumerate() {
        for (h, l) in b.head.labels().iter().enumerate() {
            heads.insert(*l, (k, h));
        }
    }
    let mut out = Vec::new();
    for (k, b) in p.blocks.iter().enumerate() {
        for (t, l) in b.tail.labels().iter().enumerate() {
            out.extend(heads.get(l).map(|&(s, h)| (k, t, s, h)));
        }
    }
    out
}

/// A fork's condition `Val(i) < Lit(n)`, `n > 0`: `(i's position, n)`.
fn asserts(link: &Link) -> Option<Bound> {
    let Link::Fork(f) = link else { return None };
    let Expr::Bin(BinOp::Lt, a, b) = &f.cond else {
        return None;
    };
    let Expr::Lit(limit) = **b else { return None };
    let (v, offset) = offset(a)?;
    let slot = f.values.position(v)?;
    (limit > 0).then_some(Bound {
        slot,
        offset,
        limit,
    })
}

/// Is label `i` of `link` one no run takes: a fork on a closed condition
/// whose tail never goes there, or whose head stops a run that comes in
/// by it?
fn never(link: &Link, i: usize) -> bool {
    let closed = |f: &Fork| recant_mir::eval::eval(&f.cond, &|_| None);
    matches!(link, Link::Fork(f) if closed(f).is_some_and(|c| i == usize::from(c != 0)))
}

/// Does no run take edge `e`, either way (module doc, Asserted accesses)?
pub(super) fn dead(p: &Proc, &(a, t, s, h): &Edge) -> bool {
    never(&p.blocks[a].tail, t) || never(&p.blocks[s].head, h)
}

/// The asserted bounds edge `e` gives, either way: its head's assertion
/// on its true label, its tail's test on its true label.
fn gives(p: &Proc, &(a, t, s, h): &Edge) -> impl Iterator<Item = Bound> {
    let head = asserts(&p.blocks[s].head).filter(|_| h == 0);
    head.into_iter()
        .chain(asserts(&p.blocks[a].tail).filter(|_| t == 0))
}

/// The positions statements `range` of block `b` write (`None`: a call).
pub(super) fn written_in(
    p: &Proc,
    b: usize,
    range: std::ops::Range<usize>,
) -> Option<BTreeSet<usize>> {
    let ws = writes(p, b)?;
    Some(written_from_ws(&p.blocks[b], &ws, range))
}

pub(super) fn written_from_ws(
    block: &recant_mir::ir::Block,
    ws: &[(Vec<usize>, Vec<Value>)],
    range: std::ops::Range<usize>,
) -> BTreeSet<usize> {
    let mut dropped: BTreeSet<_> = ws[range.clone()]
        .iter()
        .flat_map(|w| w.0.iter().copied())
        .collect();
    if range.end == block.body.len() {
        let mut slots = block.head.values().to_vec();
        for instr in &block.body {
            crate::zeros::step_slots(instr, &mut slots);
        }
        dropped.extend(
            slots
                .iter()
                .zip(block.tail.values())
                .enumerate()
                .filter_map(|(i, (a, b))| (*a != b).then_some(i)),
        );
    }
    dropped
}

/// `facts` without those of a position in `w` (`None`: all of them).
fn kill(facts: &BTreeSet<Bound>, w: Option<&BTreeSet<usize>>) -> BTreeSet<Bound> {
    match w {
        None => BTreeSet::new(),
        Some(w) => facts
            .iter()
            .filter(|f| !w.contains(&f.slot))
            .copied()
            .collect(),
    }
}

/// The blocks of `p` no run reaches ([`Fact::Dead`]): all but `begin`
/// at first, then each with an edge a run may take from a reached block
/// is reached.
fn unreached(p: &Proc, es: &[Edge], is_dead: &[bool], succs: &[Vec<usize>]) -> Vec<bool> {
    let mut gone: Vec<bool> = p
        .blocks
        .iter()
        .map(|b| !matches!(b.head, Link::Ends(_)))
        .collect();
    let mut work: Vec<usize> = gone
        .iter()
        .enumerate()
        .filter_map(|(k, &g)| (!g).then_some(k))
        .collect();
    while let Some(a) = work.pop() {
        for &ei in &succs[a] {
            if is_dead[ei] {
                continue;
            }
            let s = es[ei].2;
            if gone[s] {
                gone[s] = false;
                work.push(s);
            }
        }
    }
    gone
}

pub(super) struct Adj<'a> {
    pub(super) es: &'a [Edge],
    pub(super) is_dead: &'a [bool],
    pub(super) preds: &'a [Vec<usize>],
    pub(super) succs: &'a [Vec<usize>],
}

/// The asserted bounds `(position, n)` of each block of `p`: at its start
/// (`forward`, edges from the blocks `gone` left out) or at its end
/// (module doc, Asserted accesses).
fn bounds(p: &Proc, adj: &Adj<'_>, forward: bool, gone: &[bool]) -> Vec<BTreeSet<Bound>> {
    let n = p.blocks.len();
    let edge_gives: Vec<Vec<Bound>> = adj.es.iter().map(|e| gives(p, e).collect()).collect();
    let all: BTreeSet<_> = edge_gives.iter().flatten().copied().collect();
    if all.is_empty() {
        return vec![BTreeSet::new(); n];
    }
    let through: Vec<_> = (0..n)
        .map(|k| written_in(p, k, 0..p.blocks[k].body.len()))
        .collect();
    let ends = |k: usize| match forward {
        true => matches!(p.blocks[k].head, Link::Ends(_)),
        false => matches!(p.blocks[k].tail, Link::Ends(_)),
    };
    let mut at: Vec<_> = (0..n)
        .map(|k| {
            if ends(k) {
                BTreeSet::new()
            } else {
                all.clone()
            }
        })
        .collect();
    let (in_edges, out_edges) = if forward {
        (adj.preds, adj.succs)
    } else {
        (adj.succs, adj.preds)
    };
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
        let mut acc: Option<BTreeSet<_>> = None;
        for &ei in &in_edges[k] {
            if adj.is_dead[ei] {
                continue;
            }
            let (a, _, s, _) = adj.es[ei];
            if forward && gone[a] {
                continue;
            }
            let other = if forward { a } else { s };
            let mut got = kill(&at[other], through[other].as_ref());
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

/// The address `Val(i)`, `Lit(b) + Val(i)` or `Val(i) + Lit(b)`:
/// `(i, b)`.
pub fn indexed(addr: &Expr) -> Option<(Value, u32)> {
    match addr {
        Expr::Val(v) => Some((*v, 0)),
        Expr::Bin(BinOp::Add, a, b) => match (a.as_ref(), b.as_ref()) {
            (Expr::Lit(k), Expr::Val(v)) | (Expr::Val(v), Expr::Lit(k)) => Some((*v, *k)),
            _ => None,
        },
        _ => None,
    }
}

fn least(facts: &BTreeSet<Bound>, x: usize, bias: u32, msize: u32) -> Option<Bound> {
    facts
        .iter()
        .filter(|f| f.fits(x, bias, msize))
        .min_by_key(|f| (f.offset != 0, f.limit))
        .copied()
}

/// The asserted accesses of code `p` (`main`, or a called code: module
/// doc, Called codes) and the facts they need (module doc, Asserted
/// accesses): the facts by block, and the accesses `(block, statement)`,
/// sorted.
pub fn asserted(p: &Proc, msize: u32) -> Ranged {
    asserted_full(p, msize).0
}

/// [`asserted`] with the per-block normalized expression bounds side table
/// (empty when no expression-bounded access is listed).
pub fn asserted_full(p: &Proc, msize: u32) -> (Ranged, Vec<Vec<ExprFact>>) {
    let n = p.blocks.len();
    if msize == 0
        || !p
            .blocks
            .iter()
            .any(|b| b.body.iter().any(|i| matches!(i, Instr::Mem { .. })))
    {
        return ((vec![Vec::new(); n], Vec::new()), Vec::new());
    }
    let es = labelled(p);
    let is_dead: Vec<bool> = es.iter().map(|e| dead(p, e)).collect();
    let mut preds = vec![Vec::new(); n];
    let mut succs = vec![Vec::new(); n];
    for (ei, &(a, _, s, _)) in es.iter().enumerate() {
        succs[a].push(ei);
        preds[s].push(ei);
    }
    let adj = Adj {
        es: &es,
        is_dead: &is_dead,
        preds: &preds,
        succs: &succs,
    };
    let gone = unreached(p, &es, &is_dead, &succs);
    let fwd = bounds(p, &adj, true, &gone);
    let bwd = bounds(p, &adj, false, &gone);
    let mut need: BTreeSet<(usize, Bound)> = BTreeSet::new();
    let mut at = Vec::new();
    for (k, blk) in p.blocks.iter().enumerate() {
        let Some(ws) = writes(p, k) else { continue };
        for (j, s) in blk.body.iter().enumerate() {
            let Instr::Mem { addr, .. } = s else { continue };
            let Some((v, b)) = offset(addr) else {
                continue;
            };
            let Some(x) = pos(&ws[j].1, v) else { continue };
            let before = written_from_ws(blk, &ws, 0..j);
            let after = written_from_ws(blk, &ws, j..blk.body.len());
            let fw = least(&kill(&fwd[k], Some(&before)), x, b, msize);
            let bw = least(&kill(&bwd[k], Some(&after)), x, b, msize);
            if let (Some(n), Some(_)) = (fw, bw) {
                need.insert((k, n));
                at.push((k, j));
            }
        }
    }
    // each fact comes through every live edge not asserting it, and a
    // block no run reaches is claimed so, with each such block before it
    let mut work: Vec<_> = need.iter().copied().collect();
    let mut dead_at = BTreeSet::new();
    while let Some((k, f)) = work.pop() {
        for &ei in &preds[k] {
            if is_dead[ei] {
                continue;
            }
            let e @ &(a, ..) = &es[ei];
            if gives(p, e).any(|g| g == f) {
                continue;
            }
            if gone[a] {
                dead_at.insert(a);
            } else if need.insert((a, f)) {
                work.push((a, f));
            }
        }
    }
    let mut more: Vec<usize> = dead_at.iter().copied().collect();
    while let Some(k) = more.pop() {
        for &ei in &preds[k] {
            if is_dead[ei] {
                continue;
            }
            let a = es[ei].0;
            if gone[a] && dead_at.insert(a) {
                more.push(a);
            }
        }
    }
    let mut facts = vec![Vec::new(); n];
    for (k, bound) in need {
        facts[k].push(bound.fact());
    }
    for k in dead_at {
        facts[k].push(Fact::Dead);
    }
    super::counted::extend(p, msize, &mut facts, &mut at);
    let expr_facts = super::expr::extend(p, msize, &adj, &gone, &mut facts, &mut at);
    at.sort_unstable();
    at.dedup();
    for fs in &mut facts {
        fs.sort_unstable();
        fs.dedup();
    }
    ((facts, at), expr_facts)
}

/// A called code's asserted accesses (#1063, module doc, Called codes).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Called {
    /// The code: a procedure in either direction, never `main`.
    pub target: Target,
    /// Each block of its code's range facts at its start ([`asserted`]).
    pub facts: Vec<Vec<Fact>>,
    /// Its accesses `(block, statement)` that leave out their bounds
    /// guard, sorted; never empty.
    pub unmasked: Vec<(usize, usize)>,
    #[doc = "Each block's normalized expression bounds (empty when unused)."]
    pub expr_facts: Vec<Vec<ExprFact>>,
}

/// The asserted accesses of each code but `main` in `codes`, in their
/// order (module doc, Called codes): none under a partial mask, and a
/// code with none is left out.
pub(crate) fn called(
    codes: &[(Target, Cow<'_, Proc>)],
    bits: &[(usize, u32)],
    msize: u32,
) -> Vec<Called> {
    if !bits.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    for (t, code) in codes.iter().filter(|(t, _)| *t != Target::Main) {
        let ((facts, unmasked), expr_facts) = asserted_full(code, msize);
        if !unmasked.is_empty() {
            out.push(Called {
                target: *t,
                facts,
                unmasked,
                expr_facts,
            });
        }
    }
    out
}

/// The called code `t`'s entry in `called`, if it has one.
fn of(called: &[Called], t: Target) -> Option<&Called> {
    called.iter().find(|c| c.target == t)
}

impl Compiled {
    /// Code `t`'s range facts by block and its accesses that leave out
    /// their mask or guard: `main`'s [`Compiled::facts`] and
    /// [`Compiled::unmasked`], a called code's in [`Compiled::called`]
    /// (both empty with none).
    pub fn ranged(&self, t: Target) -> (&[Vec<Fact>], &[(usize, usize)]) {
        match (t, of(&self.called, t)) {
            (Target::Main, _) => (&self.facts, &self.unmasked),
            (_, Some(c)) => (&c.facts, &c.unmasked),
            (_, None) => (&[], &[]),
        }
    }

    #[doc = "Code `t`'s normalized expression bounds by block (empty when unused)."]
    pub fn ranged_expr(&self, t: Target) -> &[Vec<ExprFact>] {
        match (t, of(&self.called, t)) {
            (Target::Main, _) => &self.expr_facts,
            (_, Some(c)) => &c.expr_facts,
            (_, None) => &[],
        }
    }
}

/// Code `t`'s accesses in `called` that leave out their guard (empty
/// with none), as the emission reads them.
pub(crate) fn listed(called: &[Called], t: Target) -> &[(usize, usize)] {
    of(called, t).map_or(&[], |c| &c.unmasked)
}
