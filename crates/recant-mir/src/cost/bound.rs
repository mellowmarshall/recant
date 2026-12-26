//! The loop rules of the worst case (`crate::cost`, module doc, The loop
//! rules): a loop's bound from a counter, a store variable that every
//! iteration changes by the same literal, and a guard that stops the
//! counter from coming back to a value. Each rule reads the loop's blocks
//! only; a bound is a number of passes of the loop's top.

use super::graph::{Graph, ends};
use super::plan::{Level, Node};
use crate::ir::{BinOp, Block, Dir, Expr, Label, Link, Module, Proc, Values};

mod slots;
pub(crate) use slots::span;

/// What a block (or a nested loop) does to one store variable on one pass:
/// adds a literal (wrapping), or anything else.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Delta {
    /// It adds this word (0: the variable keeps its word).
    Off(u32),
    /// It may write the variable otherwise.
    Any,
}

/// A proven bound of a loop: at most `n` passes of its top; `full_last`
/// when the run may go round once more after the last pass and stop at
/// the top (an entry guard), not only leave the loop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Bound {
    /// The passes of the loop's top.
    pub(crate) n: u64,
    /// The last pass may go round.
    pub(crate) full_last: bool,
    /// From a stated contract cap (every pass leaves cleanly, #470).
    pub(crate) capped: bool,
}

/// The store variables each procedure of `m` may write, its callees'
/// writes included (a call writes what its callee writes, either way).
pub fn writes(m: &Module) -> Vec<Vec<bool>> {
    let n = m.vars.len();
    let mut out = vec![vec![false; n]; m.procs.len()];
    loop {
        let mut changed = false;
        for (i, p) in m.procs.iter().enumerate() {
            for blk in &p.blocks {
                for (k, d) in deltas(blk, n, &out).into_iter().enumerate() {
                    if d != Delta::Off(0) && !out[i][k] {
                        out[i][k] = true;
                        changed = true;
                    }
                }
            }
        }
        if !changed {
            return out;
        }
    }
}

/// The store variables `p` may write, with `writes` the write sets of the
/// procedures it calls ([`writes`] is the least fixpoint of this over a
/// module).
pub fn proc_writes(p: &Proc, n: usize, writes: &[Vec<bool>]) -> Vec<bool> {
    let mut row = vec![false; n];
    for blk in &p.blocks {
        for (k, d) in deltas(blk, n, writes).into_iter().enumerate() {
            row[k] |= d != Delta::Off(0);
        }
    }
    row
}

/// What a forward pass of `blk` does to each of the `n` store variables,
/// with `writes` the callees' write sets. A call writes what its callee
/// writes; a memory access or a burn writes its variable; and a value
/// passed out of its slot (a call's argument or the tail's) writes the
/// slot's variable.
fn deltas(blk: &Block, n: usize, writes: &[Vec<bool>]) -> Vec<Delta> {
    span(blk, n, writes, 0..blk.body.len(), true)
}

/// The other side of an equality with a counter: a literal, or a store
/// variable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Side {
    Lit(u32),
    Var(usize),
}

/// The (counter, other side) readings of a condition `a == b` over a
/// link's `values`: each side that is a variable, against the other.
pub(crate) fn equalities(cond: &Expr, values: &Values) -> Vec<(usize, Side)> {
    let pos = |e: &Expr| match e {
        Expr::Val(v) => values.position(*v),
        _ => None,
    };
    let side = |e: &Expr| match e {
        Expr::Lit(c) => Some(Side::Lit(*c)),
        _ => pos(e).map(Side::Var),
    };
    let Expr::Bin(BinOp::Eq, a, b) = cond else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (x, y) in [(a, b), (b, a)] {
        if let (Some(k), Some(s)) = (pos(x), side(y)) {
            out.push((k, s));
        }
    }
    out
}

/// The passes of the top a counter allows when it moves by `d` each
/// iteration and must not come back to its first word: its order in the
/// words mod 2^32 (`d` 0: one pass).
pub(crate) fn order(d: u32) -> u64 {
    match d {
        0 => 1,
        _ => 1u64 << (32 - d.trailing_zeros()),
    }
}

/// The inverse of an odd word mod 2^32 (Newton's iteration).
fn inverse(d: u32) -> u32 {
    let mut x = d;
    for _ in 0..5 {
        x = x.wrapping_mul(2u32.wrapping_sub(d.wrapping_mul(x)));
    }
    x
}

#[doc = "The first zero-based pass solving step * i = gap modulo 2^32."]
#[doc = "Divide both sides and the modulus by gcd(step, 2^32). The reduced"]
#[doc = "step is odd, so its inverse works modulo the smaller power of two."]
fn first_hit(step: u32, gap: u32) -> Option<u64> {
    if step == 0 {
        return (gap == 0).then_some(0);
    }
    let shift = step.trailing_zeros();
    if gap.trailing_zeros() < shift {
        return None;
    }
    let first = (gap >> shift).wrapping_mul(inverse(step >> shift));
    Some(u64::from(first) % order(step))
}

/// The loop rules over one procedure in one direction.
pub(crate) struct Rules<'a> {
    p: &'a Proc,
    dir: Dir,
    /// The number of store variables.
    n: usize,
    /// Each block's pass in this direction: the store variables it does
    /// not leave as they are, by variable (#2094: one entry per variable
    /// of each block grew with blocks × store words).
    deltas: Vec<Vec<(usize, Delta)>>,
    /// The counts stated under a lifted program's entry contract
    /// (`crate::cost::under`): `(k, n)`, the loop that tests the lifter's
    /// counter `k` runs at most `n` passes.
    caps: &'a [(usize, u64)],
}

/// One loop as the rules read it: its blocks, its top, its inside (a level
/// whose entry is the top, with the returns cut), the nodes that return
/// to the top, and the labels it is entered by and returns by.
pub(crate) struct Shape<'a> {
    pub(crate) members: &'a [bool],
    pub(crate) top: usize,
    pub(crate) inside: &'a Level,
    pub(crate) backs: &'a [usize],
    pub(crate) entries: &'a [Label],
    pub(crate) returns: &'a [Label],
}

impl<'a> Rules<'a> {
    /// The rules of `p` run in direction `dir`, with `writes` the
    /// procedures' write sets ([`writes`]).
    pub(crate) fn new(p: &'a Proc, dir: Dir, writes: &[Vec<bool>]) -> Rules<'a> {
        let n = p.blocks.first().map_or(0, |b| b.head.values().len());
        let deltas = p
            .blocks
            .iter()
            .map(|b| {
                let d = deltas(b, n, writes).into_iter().enumerate();
                let d = d.filter(|(_, x)| *x != Delta::Off(0));
                match dir {
                    Dir::Forward => d.collect(),
                    Dir::Backward => d
                        .map(|(k, x)| match x {
                            Delta::Off(o) => (k, Delta::Off(o.wrapping_neg())),
                            Delta::Any => (k, Delta::Any),
                        })
                        .collect(),
                }
            })
            .collect();
        Rules {
            p,
            dir,
            n,
            deltas,
            caps: &[],
        }
    }

    /// These rules with the counts `caps` stated under the entry contract.
    pub(crate) fn capped(self, caps: &'a [(usize, u64)]) -> Rules<'a> {
        Rules { caps, ..self }
    }

    /// What one pass of block `b` does to variable `k` in this direction.
    pub(crate) fn block_delta(&self, b: usize, k: usize) -> Delta {
        if k >= self.n {
            return Delta::Any;
        }
        let d = &self.deltas[b];
        d.binary_search_by_key(&k, |e| e.0)
            .map_or(Delta::Off(0), |i| d[i].1)
    }

    /// What one pass of `node` of `level` does to variable `k`.
    fn delta(&self, level: &Level, node: usize, k: usize) -> Delta {
        let get = |b: usize| self.block_delta(b, k);
        match &level.nodes[node] {
            Node::Block(b) => get(*b),
            Node::Loop(l) => match l.blocks.iter().all(|b| get(*b) == Delta::Off(0)) {
                true => Delta::Off(0),
                false => Delta::Any,
            },
        }
    }

    /// Variable `k`'s offset from its word at the top, at the start of
    /// each node of the loop's inside, and its change over one iteration:
    /// `None` when it is written otherwise than by literals, or when two
    /// paths or two returns disagree.
    pub(crate) fn offsets(&self, s: &Shape, k: usize) -> Option<(Vec<Option<u32>>, u32)> {
        let l = s.inside;
        let mut at: Vec<Option<u32>> = vec![None; l.nodes.len()];
        at[l.entry] = Some(0);
        for &v in &l.order {
            let Some(o) = at[v] else { continue };
            let Delta::Off(d) = self.delta(l, v, k) else {
                return None;
            };
            for &w in &l.succ[v] {
                match at[w] {
                    Some(x) if x != o.wrapping_add(d) => return None,
                    _ => at[w] = Some(o.wrapping_add(d)),
                }
            }
        }
        let mut step = None;
        for &b in s.backs {
            let Delta::Off(d) = self.delta(l, b, k) else {
                return None;
            };
            let out = at[b]?.wrapping_add(d);
            if step.is_some_and(|x| x != out) {
                return None;
            }
            step = Some(out);
        }
        Some((at, step?))
    }

    /// Does the loop keep `side` (a literal, or a variable it never
    /// changes)?
    pub(crate) fn keeps(&self, s: &Shape, side: Side) -> bool {
        match side {
            Side::Lit(_) => true,
            Side::Var(e) => {
                (0..s.inside.nodes.len()).all(|v| self.delta(s.inside, v, e) == Delta::Off(0))
            }
        }
    }

    /// The exit tests of the loop: each block of its inside on every
    /// iteration (it dominates every return) whose jump in this direction
    /// is `k == e` and leaves the loop when true, with its readings.
    fn exits(&self, g: &Graph, s: &Shape) -> Vec<(usize, Vec<(usize, Side)>)> {
        let l = s.inside;
        let mut out = Vec::new();
        for (v, node) in l.nodes.iter().enumerate() {
            let Node::Block(b) = node else { continue };
            let Link::Fork(f) = ends(&self.p.blocks[*b], self.dir).1 else {
                continue;
            };
            let mut taken = g.succ[*b]
                .iter()
                .filter(|e| e.label == f.labels[0])
                .peekable();
            let leaves = taken.peek().is_some() && taken.all(|e| !s.members[e.to]);
            if leaves && dominates(l, v, s.backs) {
                out.push((v, equalities(&f.cond, &f.values)));
            }
        }
        out
    }

    /// Every bound the rules prove for loop `s` (module doc of
    /// `crate::cost`, The loop rules): none when no rule applies.
    pub(crate) fn bounds(&self, g: &Graph, s: &Shape) -> Vec<Bound> {
        let mut out = Vec::new();
        let exits = self.exits(g, s);
        // the entry guard: entered by the true label of `k == e`, returned
        // to by its false one
        let guard = match ends(&self.p.blocks[s.top], self.dir).0 {
            Link::Fork(f)
                if !s.entries.is_empty()
                    && s.entries.iter().all(|l| *l == f.labels[0])
                    && s.returns.iter().all(|l| *l == f.labels[1]) =>
            {
                equalities(&f.cond, &f.values)
            }
            _ => Vec::new(),
        };
        // a stated count: the loop's guard or an exit tests its counter
        let tests = |k: usize| {
            let mut eqs = guard.iter().chain(exits.iter().flat_map(|(_, e)| e));
            eqs.any(|(j, _)| *j == k)
        };
        for &(k, n) in self.caps {
            if tests(k) {
                out.push(Bound {
                    n,
                    full_last: false,
                    capped: true,
                });
            }
        }
        for (k, e) in guard {
            if !self.keeps(s, e) {
                continue;
            }
            let Some((at, d)) = self.offsets(s, k) else {
                continue;
            };
            out.push(Bound {
                n: order(d),
                full_last: true,
                capped: false,
            });
            // a literal start and a literal exit: the exit's own pass
            let Side::Lit(start) = e else { continue };
            for (v, eqs) in &exits {
                for (k2, e2) in eqs {
                    let (Side::Lit(end), true) = (e2, *k2 == k) else {
                        continue;
                    };
                    let (Some(offset), Delta::Off(own)) = (at[*v], self.delta(s.inside, *v, k))
                    else {
                        continue;
                    };
                    let gap = end
                        .wrapping_sub(start)
                        .wrapping_sub(offset.wrapping_add(own));
                    if let Some(first) = first_hit(d, gap) {
                        out.push(Bound {
                            n: first + 1,
                            full_last: false,
                            capped: false,
                        });
                    }
                }
            }
        }
        // the exit guard: an odd step meets every word, so it meets `e`
        for (_, eqs) in &exits {
            for (k, e) in eqs {
                if !self.keeps(s, *e) {
                    continue;
                }
                if let Some((_, d)) = self.offsets(s, *k)
                    && d % 2 == 1
                {
                    out.push(Bound {
                        n: order(d),
                        full_last: false,
                        capped: false,
                    });
                }
            }
        }
        out.extend(super::window::bound(self.p, g, s, self));
        out
    }

    /// The proven counter variables tested by loop `s`'s entry guard, and
    /// those tested only by its exit guards (`crate::cost::joint`, #470).
    pub(crate) fn counters(&self, g: &Graph, s: &Shape) -> (Vec<usize>, Vec<usize>) {
        let exits = self.exits(g, s);
        let guard = match ends(&self.p.blocks[s.top], self.dir).0 {
            Link::Fork(f)
                if !s.entries.is_empty()
                    && s.entries.iter().all(|l| *l == f.labels[0])
                    && s.returns.iter().all(|l| *l == f.labels[1]) =>
            {
                equalities(&f.cond, &f.values)
            }
            _ => Vec::new(),
        };
        let mut g_vars: Vec<usize> = guard
            .into_iter()
            .filter(|(k, e)| self.keeps(s, *e) && self.offsets(s, *k).is_some())
            .map(|(k, _)| k)
            .collect();
        g_vars.sort_unstable();
        g_vars.dedup();
        let mut e_vars: Vec<usize> = exits
            .into_iter()
            .flat_map(|(_, eqs)| eqs)
            .filter(|(k, e)| {
                !g_vars.contains(k)
                    && self.keeps(s, *e)
                    && self.offsets(s, *k).is_some_and(|(_, d)| d % 2 == 1)
            })
            .map(|(k, _)| k)
            .collect();
        e_vars.sort_unstable();
        e_vars.dedup();
        (g_vars, e_vars)
    }
}

/// Does every path of `l` from its entry to a node of `backs` pass node
/// `v`?
pub(crate) fn dominates(l: &Level, v: usize, backs: &[usize]) -> bool {
    if v == l.entry {
        return true;
    }
    let mut seen = vec![false; l.nodes.len()];
    let mut stack = vec![l.entry];
    seen[l.entry] = true;
    while let Some(u) = stack.pop() {
        if backs.contains(&u) {
            return false;
        }
        for &w in &l.succ[u] {
            if w != v && !seen[w] {
                seen[w] = true;
                stack.push(w);
            }
        }
    }
    true
}
