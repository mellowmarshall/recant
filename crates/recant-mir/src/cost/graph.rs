//! A procedure's blocks as a graph for the worst case (`crate::cost`), in
//! one direction of run. Forward, a run starts at the block that begins
//! the procedure, and each block's tail names the blocks it can jump to;
//! backward (an `uncall`, a backward run), it starts at the block that
//! ends the procedure, and each block's head is its jump
//! (`crate::invert::oriented`). A conditional jump on a literal goes only
//! the way it takes, and a conditional entry on a literal admits only the
//! way it asserts. Each edge keeps the label it goes by, so the loop rules
//! (`crate::cost::bound`) can tell an entry by an assertion's true label
//! from a return by its false one.

use crate::interp::Site;
use crate::ir::{Block, Dir, Expr, Label, Link, Proc};
use std::collections::HashMap;

/// A jump of the graph: to block `to`, by `label`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Edge {
    /// The block it lands on.
    pub to: usize,
    /// The label it goes by.
    pub label: Label,
}

/// The blocks of a procedure in one direction of run.
pub struct Graph {
    /// The direction of run.
    pub dir: Dir,
    /// Each block's jumps.
    pub succ: Vec<Vec<Edge>>,
    /// The block a run starts at (none: a procedure with no `begin`).
    pub entry: Option<usize>,
}

/// A block's entry and jump in direction `dir`: forward its head and tail,
/// backward its tail and head.
pub fn ends(blk: &Block, dir: Dir) -> (&Link, &Link) {
    match dir {
        Dir::Forward => (&blk.head, &blk.tail),
        Dir::Backward => (&blk.tail, &blk.head),
    }
}

/// The labels a tail can go to: a conditional jump on a literal goes to
/// the first label when the literal is not 0, else to the second.
pub fn targets(l: &Link) -> Vec<Label> {
    match l {
        Link::Ends(_) => Vec::new(),
        Link::Jump(t, _) => vec![*t],
        Link::Fork(f) => match f.cond {
            Expr::Lit(n) => vec![f.labels[usize::from(n == 0)]],
            _ => f.labels.to_vec(),
        },
    }
}

/// The labels an entry admits without stopping.
fn admitted(l: &Link) -> Vec<Label> {
    match l {
        Link::Fork(f) if matches!(f.cond, Expr::Lit(_)) => targets(l),
        _ => l.labels().to_vec(),
    }
}

impl Graph {
    /// The graph of `p` run in direction `dir`.
    pub fn new(p: &Proc, dir: Dir) -> Graph {
        // an entry on a literal admits only the label it asserts: control
        // that comes by the other one stops there (`SAssert`), so the
        // inverted iteration marks of the lifter's uncompute half
        // (`from 1 do k -= 1 loop skip until k == 0`) never return
        let mut into: HashMap<Label, usize> = HashMap::new();
        for (b, blk) in p.blocks.iter().enumerate() {
            for l in admitted(ends(blk, dir).0) {
                into.insert(l, b);
            }
        }
        let succ = p
            .blocks
            .iter()
            .map(|blk| {
                let ts = targets(ends(blk, dir).1);
                ts.iter()
                    .filter_map(|t| into.get(t).map(|to| Edge { to: *to, label: *t }))
                    .collect()
            })
            .collect();
        let entry = p
            .blocks
            .iter()
            .position(|blk| matches!(ends(blk, dir).0, Link::Ends(_)));
        Graph { dir, succ, entry }
    }

    /// Keep only block `b`'s jumps by `label`: a fork that goes one way
    /// on every pass (`crate::cost::chains`).
    pub(crate) fn keep(&mut self, b: usize, label: Label) {
        self.succ[b].retain(|e| e.label == label);
    }

    /// The site of block `b`'s jump in this direction: its tail forward,
    /// its head backward.
    pub fn site(&self, b: usize) -> Site {
        match self.dir {
            Dir::Forward => Site::Tail(b),
            Dir::Backward => Site::Head(b),
        }
    }
}

/// The strongly connected components of the `n` nodes reached from
/// `entry` by `next`, each after every component it jumps to (Tarjan's
/// order), with an explicit stack.
pub(crate) fn tarjan(
    n: usize,
    entry: usize,
    next: &dyn Fn(usize) -> Vec<usize>,
) -> Vec<Vec<usize>> {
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
