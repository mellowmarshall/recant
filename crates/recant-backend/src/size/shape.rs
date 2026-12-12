//! CFG-shape diffing and threaded-block neighborhood expansion for
//! incremental target recounts ([`super::target`]).

use super::Whole;
use crate::flow::Graph;
use crate::{Target, callees};
use recant_mir::ir::{Block, Link, Proc, Region};
use std::collections::BTreeSet;
use std::sync::Arc;

/// The emission positions of the blocks of `new` whose code may differ
/// from `old`'s (module docs).
pub(super) fn changed(
    old: &[Arc<Block>],
    new: &[Arc<Block>],
    graph: &Graph,
    stops: bool,
) -> Result<BTreeSet<usize>, Whole> {
    let shape = |l: &Link| {
        let fork = match l {
            Link::Fork(f) => {
                let looped = f.region == Region::Loop;
                Some((
                    f.region,
                    crate::flow::order::prefers_negate(&f.cond),
                    looped && crate::regs::single_trip(&f.cond),
                    looped && crate::select::is_nonzero_eq(&f.cond),
                    looped && stops && crate::select::is_zero_eq(&f.cond),
                ))
            }
            _ => None,
        };
        (std::mem::discriminant(l), l.labels().to_vec(), fork)
    };
    let calls = |b: &Arc<Block>| -> Vec<Target> {
        callees(&Proc {
            borrowed: Vec::new(),
            name: String::new(),
            blocks: vec![Arc::clone(b)],
        })
        .collect()
    };
    if old.len() != new.len() {
        return Err(Whole::Shape);
    }
    let diff: Vec<usize> = (0..new.len())
        .filter(|k| !Arc::ptr_eq(&old[*k], &new[*k]) && old[*k] != new[*k])
        .collect();
    let (a, b) = (|k: &usize| &old[*k], |k: &usize| &new[*k]);
    if diff
        .iter()
        .any(|k| shape(&a(k).head) != shape(&b(k).head) || shape(&a(k).tail) != shape(&b(k).tail))
    {
        return Err(Whole::Shape);
    }
    let mut out = BTreeSet::new();
    for k in &diff {
        let (a, b) = (a(k), b(k));
        if calls(a) != calls(b) {
            return Err(Whole::Calls);
        }
        out.insert(graph.pos(*k));
        if a.head != b.head {
            out.extend(graph.ends(b.head.labels(), false));
        }
        if a.tail != b.tail {
            out.extend(graph.ends(b.tail.labels(), true));
        }
        if stops {
            out.extend(threads(new, graph, b));
        }
    }
    Ok(out)
}

/// In a module with stops, the emission positions whose code may change
/// with whether a block next to `b` is threaded (`flow::thread`).
pub(super) fn threads(blocks: &[Arc<Block>], graph: &Graph, b: &Block) -> Vec<usize> {
    let jumps = |x: &Block| matches!((&x.head, &x.tail), (Link::Jump(..), Link::Jump(..)));
    let near = |x: &Block| {
        let ends = graph.ends(x.head.labels(), false);
        ends.chain(graph.ends(x.tail.labels(), true))
            .collect::<Vec<_>>()
    };
    let mut out = near(b);
    for k in out.clone() {
        let x = &blocks[graph.order()[k]];
        if jumps(x) {
            out.extend(near(x));
        }
    }
    out
}
