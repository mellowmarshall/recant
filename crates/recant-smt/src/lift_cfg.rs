//! The control flow and the inverse the structural lift check
//! (`crate::lift_struct`) computes for itself, apart from the lifter:
//! immediate post-dominators of an acyclic function, core.bend's `inv`.
//! Trusted code, pinned by the `lift_checker` tests.

use crate::llvm_ir::{Func, Term};
use recant_ast::ast::{Stmt, StmtKind, UpdateOp};
use std::collections::{BTreeSet, HashMap};

/// Does block `b` of `f` jump to itself (an in-place loop,
/// `crate::lift_loop`)?
pub(crate) fn self_loop(f: &Func, b: usize) -> bool {
    let l = &f.blocks[b].label;
    match &f.blocks[b].term {
        Term::Br(t) => t == l,
        Term::CondBr(_, t, e) => t == l || e == l,
        Term::Ret(_) | Term::Beyond => false,
    }
}

/// The immediate post-dominator of each block of `f`, acyclic but for
/// blocks that jump to themselves and the store loops' back edges `back`
/// (latch, header; `crate::llvm_store_loop`), each such edge left out;
/// refused on any other cycle. A stop past an unrolling (`Term::Beyond`)
/// has every block as a post-dominator.
pub(crate) fn ipdoms(
    f: &Func,
    index: &HashMap<&str, usize>,
    back: &[(usize, usize)],
) -> Result<Vec<Option<usize>>, String> {
    let n = f.blocks.len();
    let succ = |b: usize| -> Result<Vec<usize>, String> {
        let ls: Vec<&String> = match &f.blocks[b].term {
            Term::Br(l) => vec![l],
            Term::CondBr(_, t, e) => vec![t, e],
            Term::Ret(_) | Term::Beyond => vec![],
        };
        let all: Vec<usize> = ls
            .iter()
            .filter(|l| **l != &f.blocks[b].label)
            .map(|l| {
                index
                    .get(l.as_str())
                    .copied()
                    .ok_or(format!("no block `%{l}`"))
            })
            .collect::<Result<_, _>>()?;
        Ok(all
            .into_iter()
            .filter(|t| !back.contains(&(b, *t)))
            .collect())
    };
    // post-order by depth-first search, refusing a back edge
    let (mut state, mut post) = (vec![0u8; n], Vec::new());
    let mut stack = vec![(0usize, false)];
    while let Some((b, done)) = stack.pop() {
        if done {
            state[b] = 2;
            post.push(b);
            continue;
        }
        match state[b] {
            1 => return Err(format!("a cycle through `%{}`", f.blocks[b].label)),
            2 => continue,
            _ => {}
        }
        state[b] = 1;
        stack.push((b, true));
        for s in succ(b)? {
            match state[s] {
                1 => return Err(format!("a loop at `%{}`", f.blocks[s].label)),
                0 => stack.push((s, false)),
                _ => {}
            }
        }
    }
    let mut pdom: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); n + 1];
    pdom[n].insert(n);
    for &b in &post {
        let ss = succ(b)?;
        let mut set = match ss.first() {
            // a stop past an unrolling ends no arm: no run goes on from
            // it, so every block post-dominates it
            None if f.blocks[b].term == Term::Beyond => (0..=n).collect(),
            None => pdom[n].clone(),
            Some(&s0) => ss.iter().fold(pdom[s0].clone(), |acc, s| {
                acc.intersection(&pdom[*s]).copied().collect()
            }),
        };
        set.insert(b);
        pdom[b] = set;
    }
    Ok((0..n)
        .map(|b| {
            pdom[b]
                .iter()
                .filter(|p| **p != b)
                .max_by_key(|p| pdom[**p].len())
                .copied()
                .filter(|p| *p != n)
        })
        .collect())
}

/// core.bend's `inv` of a statement list: each inverted, in reverse. A
/// burn has no inverse statement (core.bend's `SUnburn` stops with
/// `SHorizon`, and the surface language has no form for it), so a list
/// with a burn is an error; lifted code holds none.
pub fn inv(body: &[Stmt]) -> Result<Vec<Stmt>, String> {
    body.iter()
        .rev()
        .map(|s| {
            Ok(Stmt {
                span: s.span,
                kind: match &s.kind {
                    StmtKind::Update { op, x, e } => StmtKind::Update {
                        op: match op {
                            UpdateOp::Add => UpdateOp::Sub,
                            UpdateOp::Sub => UpdateOp::Add,
                            UpdateOp::Xor => UpdateOp::Xor,
                            UpdateOp::Rotl => UpdateOp::Rotr,
                            UpdateOp::Rotr => UpdateOp::Rotl,
                        },
                        x: x.clone(),
                        e: e.clone(),
                    },
                    StmtKind::If { c, t, f, d } => StmtKind::If {
                        c: d.clone(),
                        t: inv(t)?,
                        f: inv(f)?,
                        d: c.clone(),
                    },
                    StmtKind::Loop { a, b, r, c } => StmtKind::Loop {
                        a: c.clone(),
                        b: inv(b)?,
                        r: inv(r)?,
                        c: a.clone(),
                    },
                    StmtKind::Call(p) => StmtKind::Uncall(p.clone()),
                    StmtKind::Uncall(p) => StmtKind::Call(p.clone()),
                    StmtKind::Park { z, x } => StmtKind::Wake {
                        z: *z,
                        x: x.clone(),
                    },
                    StmtKind::Wake { z, x } => StmtKind::Park {
                        z: *z,
                        x: x.clone(),
                    },
                    // a memory access is its own inverse
                    k @ (StmtKind::Skip | StmtKind::Swap(..) | StmtKind::Mem { .. }) => k.clone(),
                    StmtKind::InExch(_) | StmtKind::InEnd(_) | StmtKind::OutCommit(_) => {
                        return Err("an I/O horizon has no inverse statement".into());
                    }
                    StmtKind::Burn(x) => {
                        return Err(format!(
                            "`burn {}` has no inverse statement: its inverse stops with SHorizon",
                            x.text
                        ));
                    }
                },
            })
        })
        .collect()
}

/// The values `f` defines.
pub(crate) fn defined(f: &Func) -> impl Iterator<Item = &String> {
    f.blocks.iter().flat_map(|b| {
        b.phis
            .iter()
            .map(|p| &p.name)
            .chain(b.insts.iter().filter_map(|i| i.name.as_ref()))
    })
}
