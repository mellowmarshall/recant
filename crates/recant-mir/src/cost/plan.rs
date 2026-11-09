//! A procedure's run in one direction as a plan of the worst case
//! (`crate::cost`): its blocks with each loop taken as one node, nested
//! loops inside, so that what is left is acyclic and the longest path is
//! one pass over it. A loop is a strongly connected set of blocks with one
//! top (the only block entered from outside it); its inside is the same
//! plan over its blocks from the top, with the returns to the top cut. A
//! loop no rule bounds ([`super::bound`]), or one with more than one top,
//! makes the plan [`Unbounded`].

use super::Unbounded;
use super::bound::{Bound, Rules, Shape};
use super::graph::Graph;
use crate::interp::Site;
use crate::ir::{Dir, Label, Proc};
use std::collections::HashMap;

/// A node of a level: a block, or a loop taken as one.
pub(crate) enum Node {
    /// One pass of a block.
    Block(usize),
    /// A whole run of a loop.
    Loop(Box<Loop>),
}

/// A loop: its blocks, its inside, and its bounds.
pub(crate) struct Loop {
    /// Its blocks.
    pub(crate) blocks: Vec<usize>,
    /// Its inside, from its top, the returns cut.
    inside: Level,
    /// The nodes of the inside that return to the top.
    backs: Vec<usize>,
    /// The nodes of the inside that can leave the loop.
    exits: Vec<usize>,
    /// Every bound the rules prove.
    bounds: Vec<Bound>,
    /// The jump that returns to the top.
    site: Site,
}

/// Acyclic nodes with their jumps, in an order where each comes after the
/// nodes that jump to it.
pub(crate) struct Level {
    pub(crate) nodes: Vec<Node>,
    pub(crate) succ: Vec<Vec<usize>>,
    pub(crate) order: Vec<usize>,
    pub(crate) entry: usize,
}

/// A step of the heaviest run ([`Plan::heaviest`]): a block's pass, or a
/// loop's whole run with its events of the class.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// One pass of the block.
    Block(usize),
    /// A loop, at the jump that returns to its top, and its events.
    Loop {
        /// The jump.
        site: Site,
        /// Its events of the class.
        events: u64,
    },
}

/// The runs of one activation that a path is the heaviest of. A loop
/// passes each of its blocks.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Runs<'a> {
    /// All of them.
    All,
    /// Those that pass a block of the marks.
    Through(&'a [bool]),
    /// Those that end at the first node that holds a block of the marks
    /// (a block's or a loop's whole pass).
    To(&'a [bool]),
    /// Those that pass no block of the marks outside a loop (a loop's
    /// run may pass one: its node counts whole).
    Avoiding(&'a [bool]),
    /// [`Runs::Avoiding`] that end at a block with no jump: the
    /// activation's end (or a jump that no entry admits).
    Done(&'a [bool]),
}

/// The plan of a procedure in one direction.
pub struct Plan {
    top: Option<Level>,
}

impl Plan {
    /// The plan of `p` run in direction `dir`, with `writes` the
    /// procedures' write sets (`crate::cost::writes`): or the loop no rule
    /// bounds.
    pub fn new(p: &Proc, dir: Dir, writes: &[Vec<bool>]) -> Result<Plan, Unbounded> {
        Plan::cut(p, dir, writes, &[])
    }

    /// [`Plan::new`] of the runs whose fork at each block `b` of `keep`
    /// goes by its label `l` only (`(b, l)`: the jumps by the other label
    /// cut).
    pub(crate) fn cut(
        p: &Proc,
        dir: Dir,
        writes: &[Vec<bool>],
        keep: &[(usize, Label)],
    ) -> Result<Plan, Unbounded> {
        Plan::build(p, dir, writes, keep, &[])
    }

    /// [`Plan::new`] with the counts `caps` stated under a lifted
    /// program's entry contract (`crate::cost::under`).
    pub fn capped(
        p: &Proc,
        dir: Dir,
        writes: &[Vec<bool>],
        caps: &[(usize, u64)],
    ) -> Result<Plan, Unbounded> {
        Plan::build(p, dir, writes, &[], caps)
    }

    fn build(
        p: &Proc,
        dir: Dir,
        writes: &[Vec<bool>],
        keep: &[(usize, Label)],
        caps: &[(usize, u64)],
    ) -> Result<Plan, Unbounded> {
        let mut g = Graph::new(p, dir);
        for &(b, l) in keep {
            g.keep(b, l);
        }
        let rules = Rules::new(p, dir, writes).capped(caps);
        let Some(entry) = g.entry else {
            return Ok(Plan { top: None });
        };
        let all = vec![true; p.blocks.len()];
        let top = level(&g, &rules, &all, entry, None)?;
        Ok(Plan { top: Some(top) })
    }

    /// The worst case for each class: the longest path, with `own` the
    /// events of each block's pass (saturating).
    pub fn worst<const N: usize>(&self, own: &[[u64; N]]) -> [u64; N] {
        let Some(l) = &self.top else {
            return [0; N];
        };
        let w = l.weights(own);
        std::array::from_fn(|k| {
            let into = l.longest(&w, k).0;
            into.iter().flatten().copied().max().unwrap_or(0)
        })
    }

    /// A loop's site, the first in block order (none: no loop).
    pub fn site(&self) -> Option<Site> {
        self.top.as_ref().and_then(|l| {
            l.nodes.iter().find_map(|n| match n {
                Node::Loop(lp) => Some(lp.site),
                Node::Block(_) => None,
            })
        })
    }

    /// The steps of a run with the most events of class `k`, in run
    /// order: blocks, and loops whole.
    pub fn heaviest<const N: usize>(&self, own: &[[u64; N]], k: usize) -> Vec<Step> {
        self.path(own, k, Runs::All).1
    }

    /// The worst case for each class of `runs` (0: no such run).
    pub(crate) fn figure<const N: usize>(&self, own: &[[u64; N]], runs: Runs) -> [u64; N] {
        std::array::from_fn(|k| self.path(own, k, runs).0)
    }

    /// [`Plan::heaviest`] of `runs`.
    pub(crate) fn steps<const N: usize>(
        &self,
        own: &[[u64; N]],
        k: usize,
        runs: Runs,
    ) -> Vec<Step> {
        self.path(own, k, runs).1
    }

    /// Each block's passes on the run [`Plan::path`] takes, `times` such
    /// runs, added to `out` (one count a block): a block on it once, and
    /// each block of a loop on it as [`Loop::passes`] counts them. So the
    /// blocks' events times their passes add up to the run's events.
    pub(crate) fn passes<const N: usize>(
        &self,
        own: &[[u64; N]],
        k: usize,
        runs: Runs,
        times: u64,
        out: &mut [u64],
    ) {
        if let Some(l) = &self.top {
            l.credit(own, k, self.path_nodes(own, k, runs).1, times, out);
        }
    }

    /// The run with the most events of class `k` of `runs`: its events
    /// and its steps in run order (none: no such run).
    fn path<const N: usize>(&self, own: &[[u64; N]], k: usize, runs: Runs) -> (u64, Vec<Step>) {
        let Some(l) = &self.top else {
            return (0, Vec::new());
        };
        let w = l.weights(own);
        let (events, nodes) = self.path_nodes(own, k, runs);
        let steps = nodes
            .into_iter()
            .map(|v| match &l.nodes[v] {
                Node::Block(b) => Step::Block(*b),
                Node::Loop(lp) => Step::Loop {
                    site: lp.site,
                    events: w[v][k],
                },
            })
            .collect();
        (events, steps)
    }

    /// [`Plan::path`]'s events and its nodes of the top level, in run
    /// order.
    fn path_nodes<const N: usize>(
        &self,
        own: &[[u64; N]],
        k: usize,
        runs: Runs,
    ) -> (u64, Vec<usize>) {
        let Some(l) = &self.top else {
            return (0, Vec::new());
        };
        let on = |m: &[bool], n: &Node| blocks(n).iter().any(|b| m[*b]);
        let (marked, banned): (Vec<bool>, Vec<bool>) = l
            .nodes
            .iter()
            .map(|n| match runs {
                Runs::All => (false, false),
                Runs::Through(m) | Runs::To(m) => (on(m, n), false),
                Runs::Avoiding(m) | Runs::Done(m) => {
                    (false, matches!(n, Node::Block(_)) && on(m, n))
                }
            })
            .unzip();
        let w = l.weights(own);
        let (into, from) = l.layered(&w, k, &marked, &banned);
        // a state ends a run that passes a marked node when its layer is
        // 1 or its node is marked; one that ends at the first marked node
        // is of layer 0 at a marked node
        let ends = |s: usize| match runs {
            Runs::All | Runs::Avoiding(_) => true,
            Runs::Through(_) => s % 2 == 1 || marked[s / 2],
            Runs::To(_) => s.is_multiple_of(2) && marked[s / 2],
            Runs::Done(_) => l.succ[s / 2].is_empty(),
        };
        let last = (0..into.len())
            .filter(|s| into[*s].is_some())
            .filter(|s| ends(*s))
            .max_by_key(|s| into[*s]);
        let events = last.and_then(|s| into[s]).unwrap_or(0);
        let mut path: Vec<usize> = std::iter::successors(last, |s| from[*s])
            .map(|s| s / 2)
            .collect();
        path.reverse();
        (events, path)
    }
}

/// The blocks of node `n`.
fn blocks(n: &Node) -> &[usize] {
    match n {
        Node::Block(b) => std::slice::from_ref(b),
        Node::Loop(l) => &l.blocks,
    }
}

impl Level {
    /// Each node's events: a block's own, a loop's whole run.
    fn weights<const N: usize>(&self, own: &[[u64; N]]) -> Vec<[u64; N]> {
        self.nodes
            .iter()
            .map(|n| match n {
                Node::Block(b) => own[*b],
                Node::Loop(lp) => lp.weight(own),
            })
            .collect()
    }

    /// For class `k` and node weights `w`: the most events of a path from
    /// the entry through each node (none: not reached), and the node it
    /// comes from.
    fn longest<const N: usize>(
        &self,
        w: &[[u64; N]],
        k: usize,
    ) -> (Vec<Option<u64>>, Vec<Option<usize>>) {
        let none = vec![false; self.nodes.len()];
        let (into, from) = self.layered(w, k, &none, &none);
        let from = from.into_iter().map(|f| f.map(|s| s / 2));
        (
            into.into_iter().step_by(2).collect(),
            from.step_by(2).collect(),
        )
    }

    /// [`Level::longest`] over the states `2 v + s` of each node `v`: `s`
    /// is 1 when the path passes a node of `marked` before `v`. So a path
    /// through a marked node ends at a state of layer 1, or of a marked
    /// node; with no node marked, layer 1 is never reached. A path
    /// passes no node of `banned`.
    fn layered<const N: usize>(
        &self,
        w: &[[u64; N]],
        k: usize,
        marked: &[bool],
        banned: &[bool],
    ) -> (Vec<Option<u64>>, Vec<Option<usize>>) {
        let n = 2 * self.nodes.len();
        let mut into: Vec<Option<u64>> = vec![None; n];
        let mut from: Vec<Option<usize>> = vec![None; n];
        let mut reach: Vec<Option<u64>> = vec![None; n];
        reach[2 * self.entry] = Some(0);
        for &v in self.order.iter().filter(|v| !banned[**v]) {
            for s in [2 * v, 2 * v + 1] {
                let Some(at) = reach[s] else { continue };
                let o = at.saturating_add(w[v][k]);
                into[s] = Some(o);
                let layer = (s % 2) | usize::from(marked[v]);
                for &u in &self.succ[v] {
                    let t = 2 * u + layer;
                    if reach[t].is_none_or(|x| o > x) {
                        reach[t] = Some(o);
                        from[t] = Some(s);
                    }
                }
            }
        }
        (into, from)
    }

    /// Add `times` passes to each block of `nodes` (a path of this
    /// level), each loop's blocks by [`Loop::passes`].
    fn credit<const N: usize>(
        &self,
        own: &[[u64; N]],
        k: usize,
        nodes: impl IntoIterator<Item = usize>,
        times: u64,
        out: &mut [u64],
    ) {
        for v in nodes {
            match &self.nodes[v] {
                Node::Block(b) => out[*b] = out[*b].saturating_add(times),
                Node::Loop(lp) => lp.passes(own, k, times, out),
            }
        }
    }
}

impl Loop {
    /// Each block's passes in the run of class `k` that [`Loop::weight`]
    /// counts, `times` such runs, added to `out`: for the bound of least
    /// weight, `n − 1` times the heaviest round's path and once the last
    /// pass's (the round's, when it may go round and is heavier).
    fn passes<const N: usize>(&self, own: &[[u64; N]], k: usize, times: u64, out: &mut [u64]) {
        let w = self.inside.weights(own);
        let (into, from) = self.inside.longest(&w, k);
        let best = |vs: &[usize]| {
            vs.iter()
                .copied()
                .filter(|v| into[*v].is_some())
                .max_by_key(|v| into[*v])
        };
        let (round, exit) = (best(&self.backs), best(&self.exits));
        let at = |v: Option<usize>| v.and_then(|v| into[v]).unwrap_or(0);
        let chosen = self
            .bounds
            .iter()
            .map(|b| {
                let last = match b.full_last && at(round) > at(exit) {
                    true => round,
                    false => exit,
                };
                let w = (b.n - 1).saturating_mul(at(round)).saturating_add(at(last));
                (w, b.n, last)
            })
            .min_by_key(|x| x.0);
        let Some((_, n, last)) = chosen else { return };
        let path = |end: Option<usize>| std::iter::successors(end, |v| from[*v]);
        let rounds = (n - 1).saturating_mul(times);
        self.inside.credit(own, k, path(round), rounds, out);
        self.inside.credit(own, k, path(last), times, out);
    }

    /// The events of a whole run of the loop, for each class the least
    /// over its bounds: `n − 1` iterations, each the longest path from the
    /// top round to a return, then the last pass, the longest path from
    /// the top to a node that leaves (or, `full_last`, round again).
    fn weight<const N: usize>(&self, own: &[[u64; N]]) -> [u64; N] {
        let w = self.inside.weights(own);
        std::array::from_fn(|k| {
            let into = self.inside.longest(&w, k).0;
            let most = |vs: &[usize]| vs.iter().filter_map(|v| into[*v]).max().unwrap_or(0);
            let (round, out) = (most(&self.backs), most(&self.exits));
            self.bounds
                .iter()
                .map(|b| {
                    let last = if b.full_last { out.max(round) } else { out };
                    (b.n - 1).saturating_mul(round).saturating_add(last)
                })
                .min()
                .unwrap_or(u64::MAX)
        })
    }
}

/// The level of the blocks in `members` reached from `entry`, the jumps
/// into `cut` dropped (the returns to a loop's top): each loop a node.
fn level(
    g: &Graph,
    rules: &Rules,
    members: &[bool],
    entry: usize,
    cut: Option<usize>,
) -> Result<Level, Unbounded> {
    let n = g.succ.len();
    let jumps = |v: usize| {
        g.succ[v]
            .iter()
            .filter(move |e| members[e.to] && Some(e.to) != cut)
    };
    let sccs = tarjan(n, entry, &|v| jumps(v).map(|e| e.to).collect());
    let mut comp = vec![usize::MAX; n];
    for (i, c) in sccs.iter().enumerate() {
        for &v in c {
            comp[v] = i;
        }
    }
    let mut nodes = Vec::with_capacity(sccs.len());
    for (i, c) in sccs.iter().enumerate() {
        let cyclic = c.len() > 1 || jumps(c[0]).any(|e| e.to == c[0]);
        if !cyclic {
            nodes.push(Node::Block(c[0]));
            continue;
        }
        // the tops: blocks entered from outside the loop
        let mut entries: HashMap<usize, Vec<Label>> = HashMap::new();
        for u in (0..n).filter(|u| comp[*u] != usize::MAX && comp[*u] != i) {
            for e in jumps(u).filter(|e| comp[e.to] == i) {
                entries.entry(e.to).or_default().push(e.label);
            }
        }
        let back_site = |top: usize| {
            let b = c
                .iter()
                .copied()
                .filter(|u| jumps(*u).any(|e| e.to == top))
                .min();
            g.site(b.unwrap_or(c[0]))
        };
        let tops: Vec<usize> = c
            .iter()
            .copied()
            .filter(|v| entries.contains_key(v) || *v == entry)
            .collect();
        let [top] = tops[..] else {
            let top = tops.first().copied().unwrap_or(c[0]);
            return Err(Unbounded::Loop {
                site: back_site(top),
            });
        };
        let mut inner = vec![false; n];
        for &v in c {
            inner[v] = true;
        }
        let inside = level(g, rules, &inner, top, Some(top))?;
        let node_of = |u: usize| inside.nodes.iter().position(|nd| holds(nd, u));
        let mut backs = Vec::new();
        let mut returns = Vec::new();
        let mut exits = Vec::new();
        for &u in c {
            for e in &g.succ[u] {
                if e.to == top {
                    returns.push(e.label);
                    backs.extend(node_of(u));
                } else if !inner[e.to] {
                    exits.extend(node_of(u));
                }
            }
        }
        backs.dedup();
        exits.dedup();
        let entered = match top == entry {
            true => Vec::new(),
            false => entries.remove(&top).unwrap_or_default(),
        };
        let shape = Shape {
            members: &inner,
            top,
            inside: &inside,
            backs: &backs,
            entries: &entered,
            returns: &returns,
        };
        let bounds = rules.bounds(g, &shape);
        let site = back_site(top);
        if bounds.is_empty() {
            return Err(Unbounded::Loop { site });
        }
        nodes.push(Node::Loop(Box::new(Loop {
            blocks: c.clone(),
            inside,
            backs,
            exits,
            bounds,
            site,
        })));
    }
    let succ = sccs
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let mut s: Vec<usize> = c
                .iter()
                .flat_map(|v| jumps(*v))
                .map(|e| comp[e.to])
                .filter(|j| *j != i)
                .collect();
            s.sort_unstable();
            s.dedup();
            s
        })
        .collect();
    // Tarjan finds each component after every one it jumps to
    let order = (0..sccs.len()).rev().collect();
    Ok(Level {
        nodes,
        succ,
        order,
        entry: comp[entry],
    })
}

/// Does node `nd` hold block `u`?
fn holds(nd: &Node, u: usize) -> bool {
    match nd {
        Node::Block(b) => *b == u,
        Node::Loop(l) => l.blocks.contains(&u),
    }
}

/// The strongly connected components of the `n` nodes reached from
/// `entry` by `next`, each after every component it jumps to (Tarjan's
/// order), with an explicit stack.
fn tarjan(n: usize, entry: usize, next: &dyn Fn(usize) -> Vec<usize>) -> Vec<Vec<usize>> {
    const NONE: usize = usize::MAX;
    let (mut index, mut low, mut on) = (vec![NONE; n], vec![0; n], vec![false; n]);
    let (mut stack, mut out, mut count) = (Vec::new(), Vec::new(), 0);
    let mut calls: Vec<(usize, Vec<usize>, usize)> = Vec::new();
    let mut open = |v: usize,
                    index: &mut Vec<usize>,
                    low: &mut Vec<usize>,
                    on: &mut Vec<bool>,
                    stack: &mut Vec<usize>| {
        index[v] = count;
        low[v] = count;
        count += 1;
        stack.push(v);
        on[v] = true;
        (v, next(v), 0)
    };
    calls.push(open(entry, &mut index, &mut low, &mut on, &mut stack));
    while let Some((v, ws, i)) = calls.last_mut() {
        let v = *v;
        if let Some(&w) = ws.get(*i) {
            *i += 1;
            if index[w] == NONE {
                let f = open(w, &mut index, &mut low, &mut on, &mut stack);
                calls.push(f);
            } else if on[w] {
                low[v] = low[v].min(index[w]);
            }
            continue;
        }
        calls.pop();
        if let Some((u, _, _)) = calls.last() {
            low[*u] = low[*u].min(low[v]);
        }
        if low[v] == index[v] {
            let mut c = Vec::new();
            while let Some(w) = stack.pop() {
                on[w] = false;
                c.push(w);
                if w == v {
                    break;
                }
            }
            c.sort_unstable();
            out.push(c);
        }
    }
    out
}
