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
use super::graph::{Graph, tarjan};
use super::joint::{self, Joint};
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
    pub(crate) inside: Level,
    /// The nodes of the inside that return to the top.
    pub(crate) backs: Vec<usize>,
    /// The nodes of the inside that can leave the loop.
    pub(crate) exits: Vec<usize>,
    /// Every bound the rules prove.
    pub(crate) bounds: Vec<Bound>,
    /// Counter variables tested by its entry guard (`crate::cost::joint`).
    pub(crate) guard_vars: Vec<usize>,
    /// Counter variables tested only by its exit guards.
    pub(crate) exit_vars: Vec<usize>,
    /// The jump that returns to the top.
    pub(crate) site: Site,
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
    joints: Vec<Joint>,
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
        Plan::build(p, dir, writes, keep, &[], &[])
    }

    /// [`Plan::new`] with the counts `caps` stated under a lifted
    /// program's entry contract (`crate::cost::under`).
    pub fn capped(
        p: &Proc,
        dir: Dir,
        writes: &[Vec<bool>],
        caps: &[(usize, u64)],
    ) -> Result<Plan, Unbounded> {
        Plan::capped_joint(p, dir, writes, caps, &[])
    }

    /// [`Plan::capped`] with joint multi-loop caps `joints` (#470).
    pub fn capped_joint(
        p: &Proc,
        dir: Dir,
        writes: &[Vec<bool>],
        caps: &[(usize, u64)],
        joints: &[Joint],
    ) -> Result<Plan, Unbounded> {
        Plan::build(p, dir, writes, &[], caps, joints)
    }

    fn build(
        p: &Proc,
        dir: Dir,
        writes: &[Vec<bool>],
        keep: &[(usize, Label)],
        caps: &[(usize, u64)],
        joints: &[Joint],
    ) -> Result<Plan, Unbounded> {
        let mut g = Graph::new(p, dir);
        for &(b, l) in keep {
            g.keep(b, l);
        }
        let rules = Rules::new(p, dir, writes).capped(caps);
        let Some(entry) = g.entry else {
            return Ok(Plan {
                top: None,
                joints: Vec::new(),
            });
        };
        let all = vec![true; p.blocks.len()];
        let top = level(&g, &rules, &all, entry, None)?;
        Ok(Plan {
            top: Some(top),
            joints: joints.to_vec(),
        })
    }

    /// The worst case for each class: the longest path, with `own` the
    /// events of each block's pass (saturating).
    pub fn worst<const N: usize>(&self, own: &[[u64; N]]) -> [u64; N] {
        self.figure(own, Runs::All)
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
            for (v, p) in self.path_choices(own, k, runs).1 {
                match &l.nodes[v] {
                    Node::Block(b) => out[*b] = out[*b].saturating_add(times),
                    Node::Loop(lp) => lp.passes_for(own, k, p, times, out),
                }
            }
        }
    }

    /// The run with the most events of class `k` of `runs`: its events
    /// and its steps in run order (none: no such run).
    fn path<const N: usize>(&self, own: &[[u64; N]], k: usize, runs: Runs) -> (u64, Vec<Step>) {
        let Some(l) = &self.top else {
            return (0, Vec::new());
        };
        let (events, nodes) = self.path_choices(own, k, runs);
        let steps = nodes
            .into_iter()
            .map(|(v, p)| match &l.nodes[v] {
                Node::Block(b) => Step::Block(*b),
                Node::Loop(lp) => Step::Loop {
                    site: lp.site,
                    events: lp.cost_for(own, k, p),
                },
            })
            .collect();
        (events, steps)
    }

    /// [`Plan::path`]'s events and `(node, chosen_passes)` on the top
    /// level, in run order.
    fn path_choices<const N: usize>(
        &self,
        own: &[[u64; N]],
        k: usize,
        runs: Runs,
    ) -> (u64, Vec<(usize, u64)>) {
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
        if let Some(res) = joint::path(l, own, k, &marked, &banned, runs, &self.joints) {
            return res;
        }
        let w = l.weights(own);
        let (into, from) = l.layered(&w, k, &marked, &banned);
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
        let mut path: Vec<(usize, u64)> = std::iter::successors(last, |s| from[*s])
            .map(|s| {
                let v = s / 2;
                let p = match &l.nodes[v] {
                    Node::Block(_) => 1,
                    Node::Loop(lp) => lp.min_n(),
                };
                (v, p)
            })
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
    pub(crate) fn weights<const N: usize>(&self, own: &[[u64; N]]) -> Vec<[u64; N]> {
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
    pub(crate) fn longest<const N: usize>(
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
        for &v in self
            .order
            .iter()
            .filter(|&&v| !banned[v] && !matches!(&self.nodes[v], Node::Loop(lp) if lp.unreached()))
        {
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
    pub(crate) fn credit<const N: usize>(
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
    fn passes<const N: usize>(&self, own: &[[u64; N]], k: usize, times: u64, out: &mut [u64]) {
        self.passes_for(own, k, self.min_n(), times, out);
    }

    fn weight<const N: usize>(&self, own: &[[u64; N]]) -> [u64; N] {
        let n = self.min_n();
        std::array::from_fn(|k| self.cost_for(own, k, n))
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
        let (guard_vars, exit_vars) = rules.counters(g, &shape);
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
            guard_vars,
            exit_vars,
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
