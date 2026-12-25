//! The control-flow facts the structuring needs: block indices, the
//! self-loops (a block that jumps to itself is a loop of one block), the
//! immediate post-dominator of each branch (where its two arms meet), and
//! the users of each value. Any other cycle is refused: the lifter unrolls
//! every other loop first (`crate::unroll`), or keeps it as a store loop,
//! whose back edge the facts leave out (`crate::store_loop`). A stop block
//! (`Term::Stop`) ends no arm, so every block post-dominates it.

use crate::error::Error;
use crate::llvm::{Function, Operand, Term};
use std::cmp::Ordering;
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

fn lca(
    mut a: Option<usize>,
    mut b: Option<usize>,
    ipdom: &[Option<usize>],
    depth: &[usize],
) -> Option<usize> {
    while a != b {
        let (Some(u), Some(v)) = (a, b) else {
            return None;
        };
        match depth[u].cmp(&depth[v]) {
            Ordering::Greater => a = ipdom[u],
            Ordering::Less => b = ipdom[v],
            Ordering::Equal => {
                a = ipdom[u];
                b = ipdom[v];
            }
        }
    }
    a
}

fn ipdoms_fixpoint(g: &[Vec<usize>], stop: &[bool]) -> Vec<Option<usize>> {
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

/// The immediate post-dominator of each block of the acyclic graph `g`
/// (`None` for a block whose only post-dominator is the exit). A stop
/// block keeps every block as a post-dominator: no run goes on from it,
/// so it constrains no join.
fn ipdoms(g: &[Vec<usize>], stop: &[bool]) -> Vec<Option<usize>> {
    let n = g.len();
    let mut state = vec![0u8; n];
    let mut rev_topo = Vec::with_capacity(n);
    let mut stack = Vec::new();
    for start in 0..n {
        if state[start] != 0 {
            continue;
        }
        state[start] = 1;
        stack.push((start, 0usize));
        while let Some(&mut (v, ref mut k)) = stack.last_mut() {
            if let Some(&w) = g[v].get(*k) {
                *k += 1;
                match state[w] {
                    1 => return ipdoms_fixpoint(g, stop),
                    0 => {
                        state[w] = 1;
                        stack.push((w, 0));
                    }
                    _ => {}
                }
            } else {
                state[v] = 2;
                rev_topo.push(v);
                stack.pop();
            }
        }
    }
    let mut ipdom = vec![None; n];
    let mut depth = vec![0usize; n];
    let mut is_top = vec![false; n];
    let mut top_count = 0usize;
    for v in rev_topo {
        if stop[v] {
            is_top[v] = true;
            top_count += 1;
            continue;
        }
        if g[v].is_empty() {
            depth[v] = 1;
            continue;
        }
        let mut acc: Option<usize> = None;
        let mut has_non_top = false;
        for &w in &g[v] {
            if is_top[w] {
                continue;
            }
            if !has_non_top {
                acc = Some(w);
                has_non_top = true;
            } else {
                acc = lca(acc, Some(w), &ipdom, &depth);
            }
        }
        if !has_non_top {
            is_top[v] = true;
            top_count += 1;
        } else {
            ipdom[v] = acc;
            depth[v] = acc.map_or(1, |p| depth[p] + 1);
        }
    }
    if top_count == 1 {
        let top_ipdom = is_top
            .iter()
            .zip(&depth)
            .position(|(&top, &d)| !top && d + 1 == n);
        for (slot, &top) in ipdom.iter_mut().zip(&is_top) {
            if top {
                *slot = top_ipdom;
            }
        }
    }
    ipdom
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

#[cfg(test)]
mod tests {
    use super::{ipdoms, ipdoms_fixpoint};

    fn next_u64(state: &mut u64) -> u64 {
        let mut x = *state;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        *state = x;
        x
    }

    #[test]
    fn ipdoms_matches_reference_on_random_dags_with_stops() {
        let edge_cases: [(&[&[usize]], &[bool]); 7] = [
            (&[], &[]),
            (&[&[]], &[false]),
            (&[&[]], &[true]),
            (&[&[], &[]], &[false, true]),
            (&[&[1], &[], &[]], &[false, false, true]),
            (&[&[1, 2], &[], &[]], &[false, true, true]),
            (&[&[1, 2], &[3], &[3], &[]], &[false, false, true, false]),
        ];
        for (raw_g, stop) in edge_cases {
            let g: Vec<Vec<usize>> = raw_g.iter().map(|s| s.to_vec()).collect();
            assert_eq!(ipdoms(&g, stop), ipdoms_fixpoint(&g, stop));
        }
        let mut rng = 0x5EED_C0DE_1234_5678u64;
        let edge_pcts = [5u64, 15, 30, 60];
        let stop_pcts = [0u64, 15, 35, 70, 100];
        for trial in 0..1200 {
            let n = 1 + (next_u64(&mut rng) as usize % 24);
            let mut perm: Vec<usize> = (0..n).collect();
            for i in (1..n).rev() {
                let j = next_u64(&mut rng) as usize % (i + 1);
                perm.swap(i, j);
            }
            let edge_pct = edge_pcts[trial % edge_pcts.len()];
            let stop_pct = stop_pcts[(trial / edge_pcts.len()) % stop_pcts.len()];
            let mut g = vec![Vec::new(); n];
            for (i, &from) in perm.iter().enumerate() {
                for &to in &perm[i + 1..] {
                    if next_u64(&mut rng) % 100 < edge_pct {
                        g[from].push(to);
                    }
                }
            }
            let stop: Vec<bool> = (0..n)
                .map(|_| next_u64(&mut rng) % 100 < stop_pct)
                .collect();
            assert_eq!(
                ipdoms(&g, &stop),
                ipdoms_fixpoint(&g, &stop),
                "trial {trial}: g={g:?} stop={stop:?}"
            );
        }
    }

    #[test]
    fn ipdoms_handles_unreachable_cycles() {
        type Case<'a> = (&'a [&'a [usize]], &'a [bool], &'a [Option<usize>]);
        let cases: [Case<'_>; 3] = [
            (&[&[], &[2], &[1]], &[false; 3], &[None; 3]),
            (
                &[&[], &[2], &[1, 0]],
                &[false; 3],
                &[None, Some(2), Some(0)],
            ),
            (
                &[&[], &[2], &[1], &[4], &[3], &[1, 3]],
                &[false; 6],
                &[None; 6],
            ),
        ];
        for (raw_g, stop, want) in cases {
            let g: Vec<Vec<usize>> = raw_g.iter().map(|s| s.to_vec()).collect();
            let got = ipdoms(&g, stop);
            assert_eq!(got.as_slice(), want);
            assert_eq!(got, ipdoms_fixpoint(&g, stop));
        }
    }
}
