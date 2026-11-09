//! A procedure's blocks as a graph for the worst case (`crate::cost`), in
//! one direction of run. Forward, a run starts at the block that begins
//! the procedure, and each block's tail names the blocks it can jump to;
//! backward (an `uncall`, a backward run), it starts at the block that
//! ends the procedure, and each block's head is its jump
//! (`crate::invert::oriented`). A conditional jump on a literal goes only
//! the way it takes, and a conditional entry on a literal admits only the
//! way it asserts. A block whose jump goes nowhere it can enter ends a
//! (stopped) run, so it counts as an end. With no cycle, the blocks have
//! an order in which each comes after every block that jumps to it, and
//! the longest path is one pass over it.

use super::{Events, Unbounded};
use crate::interp::Site;
use crate::ir::{Dir, Expr, Label, Link, Proc};
use std::collections::HashMap;

/// The blocks reachable from the entry, in an order where each block
/// comes after the blocks that jump to it.
pub struct Graph {
    /// The direction of run.
    dir: Dir,
    /// Each block's successors.
    succ: Vec<Vec<usize>>,
    /// The reachable blocks, in order.
    order: Vec<usize>,
}

/// The labels a tail can go to: a conditional jump on a literal goes to
/// the first label when the literal is not 0, else to the second.
fn targets(l: &Link) -> Vec<Label> {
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
    /// The graph of `p` run in direction `dir`; a cycle among the blocks
    /// reachable from where that run starts is a loop with no proven
    /// bound, named by the jump that closes it.
    pub fn new(p: &Proc, dir: Dir) -> Result<Graph, Unbounded> {
        // a block's entry and jump in this direction: forward its head and
        // tail, backward its tail and head
        let ends = |blk: &crate::ir::Block| match dir {
            Dir::Forward => (blk.head.clone(), blk.tail.clone()),
            Dir::Backward => (blk.tail.clone(), blk.head.clone()),
        };
        // an entry on a literal admits only the label it asserts: control
        // that comes by the other one stops there (`SAssert`), so the
        // inverted iteration marks of the lifter's uncompute half
        // (`from 1 do k -= 1 loop skip until k == 0`) never return
        let mut into: HashMap<Label, usize> = HashMap::new();
        for (b, blk) in p.blocks.iter().enumerate() {
            for l in admitted(&ends(blk).0) {
                into.insert(l, b);
            }
        }
        let succ: Vec<Vec<usize>> = p
            .blocks
            .iter()
            .map(|blk| {
                let ts = targets(&ends(blk).1);
                ts.iter().filter_map(|t| into.get(t).copied()).collect()
            })
            .collect();
        let entry = p
            .blocks
            .iter()
            .position(|blk| matches!(ends(blk).0, Link::Ends(_)));
        let mut g = Graph {
            dir,
            succ,
            order: Vec::new(),
        };
        if let Some(e) = entry {
            g.order = g.sorted(e)?;
        }
        Ok(g)
    }

    /// Depth-first from `entry` with an explicit stack: the reverse
    /// postorder, or the jump that closes a cycle.
    fn sorted(&self, entry: usize) -> Result<Vec<usize>, Unbounded> {
        // 0: not seen, 1: on the path, 2: done
        let mut state = vec![0u8; self.succ.len()];
        let mut post = Vec::new();
        let mut stack = vec![(entry, 0usize)];
        state[entry] = 1;
        while let Some((b, next)) = stack.pop() {
            match self.succ[b].get(next) {
                Some(&s) => {
                    stack.push((b, next + 1));
                    match state[s] {
                        0 => {
                            state[s] = 1;
                            stack.push((s, 0));
                        }
                        1 => {
                            let site = match self.dir {
                                Dir::Forward => Site::Tail(b),
                                Dir::Backward => Site::Head(b),
                            };
                            return Err(Unbounded::Loop { site });
                        }
                        _ => {}
                    }
                }
                None => {
                    state[b] = 2;
                    post.push(b);
                }
            }
        }
        post.reverse();
        Ok(post)
    }

    /// The longest path into each block and the block it comes from, for
    /// `weight` (the events of each block, compared by `key`).
    fn longest(
        &self,
        own: &[Events],
        key: &dyn Fn(Events) -> u64,
    ) -> (Vec<Option<Events>>, Vec<Option<usize>>) {
        let n = self.succ.len();
        let mut out: Vec<Option<Events>> = vec![None; n];
        let mut from: Vec<Option<usize>> = vec![None; n];
        let mut into: Vec<Option<Events>> = vec![None; n];
        if let Some(&e) = self.order.first() {
            into[e] = Some(Events::default());
        }
        for &b in &self.order {
            let Some(at) = into[b] else { continue };
            let o = at.plus(own[b]);
            out[b] = Some(o);
            for &s in &self.succ[b] {
                if into[s].is_none_or(|x| key(o) > key(x)) {
                    into[s] = Some(o);
                    from[s] = Some(b);
                }
            }
        }
        (out, from)
    }

    /// The exits (blocks with no successor) that the entry reaches.
    fn exits(&self) -> impl Iterator<Item = usize> + '_ {
        self.order
            .iter()
            .copied()
            .filter(|b| self.succ[*b].is_empty())
    }

    /// The worst case: for each class, the longest path from the entry to
    /// an exit.
    pub fn worst(&self, own: &[Events]) -> Result<Events, Unbounded> {
        let mut w = Events::default();
        for k in 0..6 {
            let (out, _) = self.longest(own, &|e| e.0[k]);
            for x in self.exits() {
                w = w.max(Events::one(k, out[x].map_or(0, |e| e.0[k])));
            }
        }
        Ok(w)
    }

    /// The blocks of a path from the entry to an exit with the most
    /// events of class `k`, in run order.
    pub fn heaviest(&self, own: &[Events], k: usize) -> Vec<usize> {
        let (out, from) = self.longest(own, &|e| e.0[k]);
        let last = self.exits().max_by_key(|x| out[*x].map_or(0, |e| e.0[k]));
        let mut path: Vec<usize> = std::iter::successors(last, |b| from[*b]).collect();
        path.reverse();
        path
    }
}
