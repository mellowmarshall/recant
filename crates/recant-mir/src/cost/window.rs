use super::bound::{Bound, Rules, Shape, dominates, order};
use super::graph::{Graph, ends};
use super::plan::Node;
use crate::ir::{BinOp, Expr, Fork, Link, Proc};

fn checked_slot(fork: &Fork) -> Option<(usize, u64)> {
    let Expr::Bin(BinOp::Lt, a, b) = &fork.cond else {
        return None;
    };
    let (Expr::Val(value), Expr::Lit(limit)) = (a.as_ref(), b.as_ref()) else {
        return None;
    };
    let slot = fork.values.iter().position(|v| v == value)?;
    Some((slot, u64::from(*limit)))
}

pub(super) fn bound(p: &Proc, g: &Graph, s: &Shape, rules: &Rules) -> Option<Bound> {
    let mut best = None;
    for (v, node) in s.inside.nodes.iter().enumerate() {
        let Node::Block(b) = *node else {
            continue;
        };
        let (head, tail) = ends(&p.blocks[b], g.dir);
        let head_check = match head {
            Link::Fork(f) if b != s.top => checked_slot(f).filter(|_| {
                g.succ.iter().enumerate().all(|(from, edges)| {
                    !s.members[from] || edges.iter().all(|e| e.to != b || e.label == f.labels[0])
                })
            }),
            _ => None,
        };
        let tail_check = match tail {
            Link::Fork(f) => checked_slot(f).filter(|_| {
                g.succ[b]
                    .iter()
                    .all(|e| !s.members[e.to] || e.label == f.labels[0])
            }),
            _ => None,
        };
        for (slot, limit) in head_check.into_iter().chain(tail_check) {
            if best.is_some_and(|n| n <= limit + 1) || !dominates(s.inside, v, s.backs) {
                continue;
            }
            if let Some((_, step)) = rules.offsets(s, slot)
                && limit < order(step)
            {
                best = Some(limit + 1);
            }
        }
    }
    best.map(|n| Bound {
        n,
        full_last: true,
        capped: false,
    })
}
