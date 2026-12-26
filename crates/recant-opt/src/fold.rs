//! Block-local reversible identity elimination, inverse-pair cancellation,
//! and modular constant-update folding.

use crate::cost;
use crate::emit;
use crate::park_safe::barrier;
use crate::pass::Place;
use crate::pipeline_flags::{self, FlagGuard};
use crate::target_score::Strategy;
use recant_mir::ir::{Block, Expr, Instr, Link, Module, UpdateOp, Value};
use std::collections::HashMap;
use std::sync::Arc;

fn is_inverse_pair(op1: UpdateOp, e1: &Expr, op2: UpdateOp, e2: &Expr) -> bool {
    e1 == e2
        && matches!(
            (op1, op2),
            (UpdateOp::Add, UpdateOp::Sub)
                | (UpdateOp::Sub, UpdateOp::Add)
                | (UpdateOp::Xor, UpdateOp::Xor)
                | (UpdateOp::Rotl, UpdateOp::Rotr)
                | (UpdateOp::Rotr, UpdateOp::Rotl)
        )
}

fn fold_const_updates(
    op1: UpdateOp,
    c1: u32,
    op2: UpdateOp,
    c2: u32,
) -> Option<Option<(UpdateOp, u32)>> {
    match (op1, op2) {
        (UpdateOp::Add | UpdateOp::Sub, UpdateOp::Add | UpdateOp::Sub) => {
            let s1 = if op1 == UpdateOp::Add {
                c1
            } else {
                c1.wrapping_neg()
            };
            let s2 = if op2 == UpdateOp::Add {
                c2
            } else {
                c2.wrapping_neg()
            };
            let net = s1.wrapping_add(s2);
            if net == 0 {
                Some(None)
            } else if net.wrapping_neg() <= 0x7fff && net > 0x7fff {
                Some(Some((UpdateOp::Sub, net.wrapping_neg())))
            } else {
                Some(Some((UpdateOp::Add, net)))
            }
        }
        (UpdateOp::Xor, UpdateOp::Xor) => {
            let net = c1 ^ c2;
            Some((net != 0).then_some((UpdateOp::Xor, net)))
        }
        (UpdateOp::Rotl | UpdateOp::Rotr, UpdateOp::Rotl | UpdateOp::Rotr) => {
            let l1 = if op1 == UpdateOp::Rotl {
                c1 & 31
            } else {
                (32 - (c1 & 31)) & 31
            };
            let l2 = if op2 == UpdateOp::Rotl {
                c2 & 31
            } else {
                (32 - (c2 & 31)) & 31
            };
            let net = (l1 + l2) & 31;
            Some((net != 0).then_some((UpdateOp::Rotl, net)))
        }
        _ => None,
    }
}

#[derive(Clone, Copy)]
enum Use {
    Once(usize),
    Many,
}

fn block_index(b: &Block) -> (HashMap<Value, Use>, Vec<u32>) {
    let mut uses: HashMap<Value, Use> = HashMap::new();
    let mut record = |v: Value, slot: Option<usize>| {
        uses.entry(v)
            .and_modify(|u| *u = Use::Many)
            .or_insert(match slot {
                Some(idx) => Use::Once(idx),
                None => Use::Many,
            });
    };
    let mut span = Vec::with_capacity(b.body.len());
    let mut cur_span = 0u32;
    for (idx, ins) in b.body.iter().enumerate() {
        cur_span += u32::from(barrier(ins));
        span.push(cur_span);
        match ins {
            Instr::Update { src, e, .. } => {
                record(*src, Some(idx));
                e.each_value(&mut |v| record(v, None));
            }
            Instr::Swap { src, .. } => {
                record(src.0, Some(idx));
                record(src.1, Some(idx));
            }
            Instr::Call { args, .. } => {
                args.iter().for_each(|v| record(v, None));
            }
            Instr::Mem { src, addr, .. } => {
                record(*src, None);
                addr.each_value(&mut |v| record(v, None));
            }
            Instr::Flag { src, .. } => {
                record(*src, None);
            }
        }
    }
    match &b.tail {
        Link::Ends(vs) | Link::Jump(_, vs) => vs.iter().for_each(|v| record(v, None)),
        Link::Fork(f) => {
            f.cond.each_value(&mut |v| record(v, None));
            f.values.iter().for_each(|v| record(v, None));
        }
    }
    (uses, span)
}

struct FoldEffect {
    sources: [Option<Value>; 2],
    renames_to: [Option<Value>; 2],
    dropped_vals: Vec<Value>,
}

impl FoldEffect {
    fn has_watched_def(&self, v: Value) -> bool {
        self.sources.contains(&Some(v)) || self.dropped_vals.contains(&v)
    }

    fn has_renamed(&self, v: Value) -> bool {
        self.renames_to.contains(&Some(v))
    }
}

fn safe_resume_pos(
    body: &[Instr],
    i: usize,
    first_rejected: Option<usize>,
    effect: &FoldEffect,
) -> usize {
    let limit = first_rejected.map_or(i, |r| r.min(i));
    if limit == 0 {
        return 0;
    }
    let check_renames = effect.renames_to.iter().any(Option::is_some);
    for (k, ins) in body[..limit].iter().enumerate() {
        let defines_watched = match ins {
            Instr::Update { dst, .. } | Instr::Mem { dst, .. } | Instr::Flag { dst, .. } => {
                effect.has_watched_def(*dst)
            }
            Instr::Swap { dst: (a, b), .. } => {
                effect.has_watched_def(*a) || effect.has_watched_def(*b)
            }
            Instr::Call { results, .. } => results.iter().any(|v| effect.has_watched_def(v)),
        };
        if defines_watched {
            return k;
        }
        if check_renames && let Instr::Update { e, .. } = ins {
            let mut reads_renamed = false;
            e.each_value(&mut |v| {
                if effect.has_renamed(v) {
                    reads_renamed = true;
                }
            });
            if reads_renamed {
                return k;
            }
        }
    }
    limit
}

fn try_fold_at(
    m: &Module,
    place: Place,
    block: usize,
    i: usize,
    uses: &HashMap<Value, Use>,
    span: &[u32],
) -> Option<(Arc<Module>, FoldEffect)> {
    let b = &place.of(m).blocks[block];
    if barrier(&b.body[i]) {
        return None;
    }
    match &b.body[i] {
        Instr::Update {
            op: op1,
            dst: v1,
            src: v0,
            e: e1,
        } => {
            let Some(&Use::Once(j)) = uses.get(v1) else {
                return None;
            };
            if j <= i || span[i] != span[j] {
                return None;
            }
            let Instr::Update {
                op: op2,
                dst: v2,
                src: s2,
                e: e2,
            } = &b.body[j]
            else {
                return None;
            };
            if *s2 != *v1 {
                return None;
            }
            if is_inverse_pair(*op1, e1, *op2, e2) {
                let mut dropped_vals = Vec::new();
                e1.each_value(&mut |v| {
                    if !dropped_vals.contains(&v) {
                        dropped_vals.push(v);
                    }
                });
                let mut next = m.clone();
                let nb = Arc::make_mut(&mut place.of_mut(&mut next).blocks[block]);
                nb.body.remove(j);
                nb.body.remove(i);
                emit::rename_rest(nb, j - 1, &HashMap::from([(*v2, *v0)]));
                return Some((
                    Arc::new(next),
                    FoldEffect {
                        sources: [Some(*v0), None],
                        renames_to: [Some(*v0), None],
                        dropped_vals,
                    },
                ));
            }
            if let (Expr::Lit(c1), Expr::Lit(c2)) = (e1, e2)
                && let Some(folded) = fold_const_updates(*op1, *c1, *op2, *c2)
            {
                let mut next = m.clone();
                let nb = Arc::make_mut(&mut place.of_mut(&mut next).blocks[block]);
                let renames_to = match folded {
                    None => {
                        nb.body.remove(j);
                        nb.body.remove(i);
                        emit::rename_rest(nb, j - 1, &HashMap::from([(*v2, *v0)]));
                        [Some(*v0), None]
                    }
                    Some((op, k)) => {
                        nb.body[j] = Instr::Update {
                            op,
                            dst: *v2,
                            src: *v0,
                            e: Expr::Lit(k),
                        };
                        nb.body.remove(i);
                        [None, None]
                    }
                };
                return Some((
                    Arc::new(next),
                    FoldEffect {
                        sources: [Some(*v0), None],
                        renames_to,
                        dropped_vals: Vec::new(),
                    },
                ));
            }
            None
        }
        Instr::Swap {
            dst: (a1, b1),
            src: (a0, b0),
        } => {
            let (Some(&Use::Once(ja)), Some(&Use::Once(jb))) = (uses.get(a1), uses.get(b1)) else {
                return None;
            };
            if ja != jb || ja <= i || span[i] != span[ja] {
                return None;
            }
            let Instr::Swap {
                dst: (a2, b2),
                src: (sa, sb),
            } = b.body[ja]
            else {
                return None;
            };
            let map = if (sa, sb) == (*a1, *b1) {
                HashMap::from([(a2, *a0), (b2, *b0)])
            } else if (sa, sb) == (*b1, *a1) {
                HashMap::from([(a2, *b0), (b2, *a0)])
            } else {
                return None;
            };
            let mut next = m.clone();
            let nb = Arc::make_mut(&mut place.of_mut(&mut next).blocks[block]);
            nb.body.remove(ja);
            nb.body.remove(i);
            emit::rename_rest(nb, ja - 1, &map);
            Some((
                Arc::new(next),
                FoldEffect {
                    sources: [Some(*a0), Some(*b0)],
                    renames_to: [Some(*a0), Some(*b0)],
                    dropped_vals: Vec::new(),
                },
            ))
        }
        _ => None,
    }
}

pub(crate) fn optimize_parked(
    m: &Module,
    guard: Option<&FlagGuard>,
    accept: &mut dyn FnMut(&Module, &Module) -> bool,
    strategy: Strategy,
) -> (Module, usize) {
    if pipeline_flags::tracks_charge(m) && guard.is_none() {
        return (m.clone(), 0);
    }
    let Some(mut base) = cost::costed_for(m, strategy.weights.is_none()) else {
        return (m.clone(), 0);
    };
    let mut cur = Arc::new(m.clone());
    let mut kept = 0usize;
    for place in Place::all(m) {
        let blocks = place.of(&cur).blocks.len();
        for block in 0..blocks {
            if strategy.skips(&place.of(&cur).blocks[block]) {
                continue;
            }
            let mut start_i = 0usize;
            loop {
                let (uses, span) = block_index(&place.of(&cur).blocks[block]);
                let len = place.of(&cur).blocks[block].body.len();
                let mut next_start = None;
                let mut first_rejected = None;
                for i in start_i..len {
                    let Some((cand, effect)) = try_fold_at(&cur, place, block, i, &uses, &span)
                    else {
                        continue;
                    };
                    let Some((after, chk)) = base.changed_checked(&cand, place) else {
                        first_rejected.get_or_insert(i);
                        continue;
                    };
                    let flags_ok = !strategy
                        .rank(
                            base.cost,
                            after.cost,
                            &place.of(&cur).blocks[block].body,
                            &place.of(&cand).blocks[block].body,
                        )
                        .rejected
                        && guard.is_none_or(|g| {
                            let preserved = place == Place::Main && !g.main_borrowed;
                            debug_assert!(!preserved || g.allows(&chk, place));
                            preserved || g.allows(&chk, place)
                        });
                    drop(chk);
                    if flags_ok && accept(&cur, &cand) {
                        next_start = Some(safe_resume_pos(
                            &place.of(&cur).blocks[block].body,
                            i,
                            first_rejected,
                            &effect,
                        ));
                        cur = cand;
                        base = after;
                        kept += 1;
                        break;
                    }
                    first_rejected.get_or_insert(i);
                }
                let Some(next) = next_start else {
                    break;
                };
                start_i = next;
            }
        }
    }
    drop(base);
    (Arc::unwrap_or_clone(cur), kept)
}
