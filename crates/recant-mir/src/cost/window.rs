use super::bound::{Bound, Rules, Shape, dominates, order};
use super::graph::{Graph, ends};
use super::plan::Node;
use crate::ir::{BinOp, Expr, Fork, Label, Link, Proc};

const WORDS: u64 = 1 << 32;

#[doc = "Magnitudes of modular steps that all move in the same direction."]
pub(super) struct Strides {
    min: u64,
    max: u64,
}

impl Strides {
    pub(super) fn new(lo: u32, hi: u32) -> Option<Self> {
        let half = 1 << 31;
        let (min, max) = if lo == 0 {
            return None;
        } else if hi <= half {
            (lo, hi)
        } else if lo >= half {
            (hi.wrapping_neg(), lo.wrapping_neg())
        } else {
            return None;
        };
        Some(Self {
            min: u64::from(min),
            max: u64::from(max),
        })
    }

    #[doc = "Wrapping back into an interval of width w takes a step of at"]
    #[doc = "least 2^32 - w + 1. Otherwise consecutive successful checks"]
    #[doc = "move monotonically by at least min. Count one final failure."]
    pub(super) fn passes(&self, width: u64) -> Option<u64> {
        (width + self.max <= WORDS).then(|| width.div_ceil(self.min) + 1)
    }
}

fn intervals(f: &Fork) -> Option<(usize, [(Label, u64); 2])> {
    let (cond, negated) = match &f.cond {
        Expr::Not(inner) => (inner.as_ref(), true),
        other => (other, false),
    };
    let Expr::Bin(BinOp::Lt, a, b) = cond else {
        return None;
    };
    let (value, width) = match (a.as_ref(), b.as_ref()) {
        (Expr::Val(v), Expr::Lit(n)) => (v, u64::from(*n)),
        (Expr::Lit(n), Expr::Val(v)) => (v, u64::from(u32::MAX - n)),
        _ => return None,
    };
    let [yes, no] = f.labels;
    let width = if negated { WORDS - width } else { width };
    Some((
        f.values.position(*value)?,
        [(yes, width), (no, WORDS - width)],
    ))
}

pub(super) fn bound(p: &Proc, g: &Graph, s: &Shape, rules: &Rules) -> Option<Bound> {
    let mut best = None;
    for (v, node) in s.inside.nodes.iter().enumerate() {
        let Node::Block(b) = *node else {
            continue;
        };
        let (head, tail) = ends(&p.blocks[b], g.dir);
        for (is_head, link) in [(true, head), (false, tail)] {
            let Link::Fork(f) = link else { continue };
            let Some((slot, choices)) = intervals(f) else {
                continue;
            };
            let required = |label| {
                if is_head {
                    g.succ.iter().enumerate().all(|(from, edges)| {
                        !s.members[from] || edges.iter().all(|e| e.to != b || e.label == label)
                    })
                } else {
                    g.succ[b]
                        .iter()
                        .all(|e| !s.members[e.to] || e.label == label)
                }
            };
            let Some((_, width)) = choices.into_iter().find(|&(label, _)| required(label)) else {
                continue;
            };
            if !dominates(s.inside, v, s.backs) {
                continue;
            }
            let Some((_, step)) = rules.offsets(s, slot) else {
                continue;
            };
            let passes = Strides::new(step, step)
                .and_then(|steps| steps.passes(width))
                .or_else(|| (width < order(step)).then_some(width + 1));
            if let Some(n) = passes {
                best = Some(best.map_or(n, |old: u64| old.min(n)));
            }
        }
    }
    best.map(|n| Bound {
        n,
        full_last: true,
        capped: false,
    })
}
