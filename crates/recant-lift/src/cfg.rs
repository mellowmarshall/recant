//! The control-flow facts the structuring needs: block indices, the
//! self-loops (a block that jumps to itself is a loop of one block), the
//! immediate post-dominator of each branch (where its two arms meet), and
//! the users of each value. Any other cycle is refused: the lifter unrolls
//! every other loop first (`crate::unroll`), or keeps it as a store loop,
//! whose back edge the facts leave out (`crate::store_loop`). A stop block
//! (`Term::Stop`) ends no arm, so every block post-dominates it.

use crate::error::Error;
use crate::llvm::{Function, Operand, Term};
use std::collections::{BTreeSet, HashMap};

/// Where a value is used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Use {
    /// By instruction `i` of block `b`.
    Inst(usize, usize),
    /// By a phi of block `b`, or by its terminator, or in another way that
    /// is not an instruction.
    Other(usize),
}

/// The control-flow facts of a function.
pub struct Cfg {
    /// Block index by label.
    pub index: HashMap<String, usize>,
    /// For each block, its immediate post-dominator (`None`: the exit).
    pub ipdom: Vec<Option<usize>>,
    /// For each block, whether it jumps to itself.
    pub self_loop: Vec<bool>,
    /// The users of each value.
    pub uses: HashMap<String, Vec<Use>>,
}

impl Cfg {
    /// The facts of `f`, or why its control flow is refused.
    pub fn new(f: &Function) -> Result<Cfg, Error> {
        Cfg::looped(f, &[])
    }

    /// [`Cfg::new`] with the store loops' back edges `back` (from, to)
    /// left out.
    pub(crate) fn looped(f: &Function, back: &[(usize, usize)]) -> Result<Cfg, Error> {
        let index: HashMap<String, usize> = f
            .blocks
            .iter()
            .enumerate()
            .map(|(i, b)| (b.label.clone(), i))
            .collect();
        let refuse = |msg: String| Error::Unstructured {
            func: f.name.clone(),
            msg,
        };
        let mut succs = Vec::new();
        for b in &f.blocks {
            let mut s = Vec::new();
            for l in b.succs() {
                let j = *index
                    .get(l)
                    .ok_or_else(|| refuse(format!("jump to a missing label `%{l}`")))?;
                s.push(j);
            }
            succs.push(s);
        }
        // a phi's every incoming edge comes from a block (#516: a value
        // name there made the in-place walk index no block and panic)
        for p in f.blocks.iter().flat_map(|b| &b.phis) {
            if let Some((_, l)) = p.incoming.iter().find(|(_, l)| !index.contains_key(l)) {
                return Err(refuse(format!(
                    "line {}: a `phi` that comes from `%{l}`, which names no block",
                    p.line
                )));
            }
        }
        let n = f.blocks.len();
        let self_loop: Vec<bool> = (0..n).map(|i| succs[i].contains(&i)).collect();
        // the forward graph: self edges removed
        let fwd: Vec<Vec<usize>> = (0..n)
            .map(|i| {
                let kept = |j: &usize| *j != i && !back.contains(&(i, *j));
                succs[i].iter().copied().filter(kept).collect()
            })
            .collect();
        if let Some((from, to)) = back_edge(&fwd) {
            return Err(refuse(format!(
                "a loop of more than one block (`%{}` jumps back to `%{}`)",
                f.blocks[from].label, f.blocks[to].label
            )));
        }
        Ok(Cfg {
            index,
            ipdom: ipdoms(&fwd, &stops(f)),
            self_loop,
            uses: uses(f),
        })
    }
}

/// An edge to a block on the depth-first path from the entry, if any.
fn back_edge(g: &[Vec<usize>]) -> Option<(usize, usize)> {
    let mut state = vec![0u8; g.len()]; // 0 new, 1 on the path, 2 done
    let mut stack = vec![(0usize, 0usize)];
    if !g.is_empty() {
        state[0] = 1;
    }
    while let Some(&mut (v, ref mut k)) = stack.last_mut() {
        if let Some(&w) = g[v].get(*k) {
            *k += 1;
            match state[w] {
                1 => return Some((v, w)),
                0 => {
                    state[w] = 1;
                    stack.push((w, 0));
                }
                _ => {}
            }
        } else {
            state[v] = 2;
            stack.pop();
        }
    }
    None
}

/// Which blocks stop the run (`Term::Stop`).
fn stops(f: &Function) -> Vec<bool> {
    f.blocks.iter().map(|b| b.term == Term::Stop).collect()
}

/// The immediate post-dominator of each block of the acyclic graph `g`
/// (`None` for a block whose only post-dominator is the exit). A stop
/// block keeps every block as a post-dominator: no run goes on from it,
/// so it constrains no join.
fn ipdoms(g: &[Vec<usize>], stop: &[bool]) -> Vec<Option<usize>> {
    let n = g.len();
    let all: BTreeSet<usize> = (0..n).collect();
    let mut pdom: Vec<BTreeSet<usize>> = vec![all; n];
    let mut changed = true;
    while changed {
        changed = false;
        for v in (0..n).rev().filter(|&v| !stop[v]) {
            let mut s = g[v]
                .iter()
                .map(|&w| pdom[w].clone())
                .reduce(|a, b| a.intersection(&b).copied().collect())
                .unwrap_or_default();
            s.insert(v);
            if s != pdom[v] {
                pdom[v] = s;
                changed = true;
            }
        }
    }
    (0..n)
        .map(|v| {
            pdom[v]
                .iter()
                .copied()
                .find(|&d| d != v && pdom[d].len() + 1 == pdom[v].len())
        })
        .collect()
}

/// The users of every local value.
fn uses(f: &Function) -> HashMap<String, Vec<Use>> {
    let mut out: HashMap<String, Vec<Use>> = HashMap::new();
    let mut add = |o: &Operand, u: Use| {
        if let Operand::Local(n) = o {
            out.entry(n.clone()).or_default().push(u);
        }
    };
    for (b, blk) in f.blocks.iter().enumerate() {
        for p in &blk.phis {
            p.incoming.iter().for_each(|(o, _)| add(o, Use::Other(b)));
        }
        for (i, inst) in blk.insts.iter().enumerate() {
            inst.op
                .operands()
                .into_iter()
                .for_each(|o| add(o, Use::Inst(b, i)));
        }
        match &blk.term {
            Term::CondBr(c, _, _) => add(c, Use::Other(b)),
            Term::Ret(vs) => vs.iter().for_each(|v| add(v, Use::Other(b))),
            Term::Br(_) | Term::Stop => {}
        }
    }
    out
}
