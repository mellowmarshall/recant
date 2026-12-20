//! Block-local reversible identity elimination, inverse-pair cancellation,
//! and modular constant-update folding.

use crate::cost;
use crate::emit;
use crate::pass::Place;
use crate::pipeline;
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
        match ins {
            Instr::Update { src, e, .. } => {
                record(*src, Some(idx));
                e.each_value(&mut |v| record(v, None));
                span.push(cur_span);
            }
            Instr::Swap { src, .. } => {
                record(src.0, Some(idx));
                record(src.1, Some(idx));
                span.push(cur_span);
            }
            Instr::Call { args, .. } => {
                args.iter().for_each(|v| record(v, None));
                cur_span += 1;
                span.push(cur_span);
            }
            Instr::Mem { src, addr, .. } => {
                record(*src, None);
                addr.each_value(&mut |v| record(v, None));
                cur_span += 1;
                span.push(cur_span);
            }
            Instr::Flag { src, .. } => {
                record(*src, None);
                cur_span += 1;
                span.push(cur_span);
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

fn try_fold_at(
    m: &Module,
    place: Place,
    block: usize,
    i: usize,
    uses: &HashMap<Value, Use>,
    span: &[u32],
) -> Option<Arc<Module>> {
    let b = &place.of(m).blocks[block];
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
                let mut next = m.clone();
                let nb = Arc::make_mut(&mut place.of_mut(&mut next).blocks[block]);
                nb.body.remove(j);
                nb.body.remove(i);
                emit::rename_rest(nb, j - 1, &HashMap::from([(*v2, *v0)]));
                return Some(Arc::new(next));
            }
            if let (Expr::Lit(c1), Expr::Lit(c2)) = (e1, e2)
                && let Some(folded) = fold_const_updates(*op1, *c1, *op2, *c2)
            {
                let mut next = m.clone();
                let nb = Arc::make_mut(&mut place.of_mut(&mut next).blocks[block]);
                match folded {
                    None => {
                        nb.body.remove(j);
                        nb.body.remove(i);
                        emit::rename_rest(nb, j - 1, &HashMap::from([(*v2, *v0)]));
                    }
                    Some((op, k)) => {
                        nb.body[j] = Instr::Update {
                            op,
                            dst: *v2,
                            src: *v0,
                            e: Expr::Lit(k),
                        };
                        nb.body.remove(i);
                    }
                }
                return Some(Arc::new(next));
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
            Some(Arc::new(next))
        }
        _ => None,
    }
}

pub(crate) fn optimize_parked(
    m: &Module,
    guard: Option<&pipeline::FlagGuard>,
    accept: &mut dyn FnMut(&Module, &Module) -> bool,
) -> (Module, usize) {
    if pipeline::tracks_charge(m) && guard.is_none() {
        return (m.clone(), 0);
    }
    let Some(mut base) = cost::costed(m) else {
        return (m.clone(), 0);
    };
    let mut cur = Arc::new(m.clone());
    let mut kept = 0usize;
    for place in Place::all(m) {
        let blocks = place.of(&cur).blocks.len();
        for block in 0..blocks {
            if pipeline::block_skips(&place.of(&cur).blocks[block]) {
                continue;
            }
            loop {
                let (uses, span) = block_index(&place.of(&cur).blocks[block]);
                let len = place.of(&cur).blocks[block].body.len();
                let mut accepted = false;
                for i in 0..len {
                    let Some(cand) = try_fold_at(&cur, place, block, i, &uses, &span) else {
                        continue;
                    };
                    let Some((after, chk)) = base.changed_checked(&cand, place) else {
                        continue;
                    };
                    let flags_ok = after.cost.improves(&base.cost)
                        && guard.is_none_or(|g| {
                            let preserved = place == Place::Main && !g.main_borrowed;
                            debug_assert!(!preserved || g.allows(&chk, place));
                            preserved || g.allows(&chk, place)
                        });
                    drop(chk);
                    if flags_ok && accept(&cur, &cand) {
                        cur = cand;
                        base = after;
                        kept += 1;
                        accepted = true;
                        break;
                    }
                }
                if !accepted {
                    break;
                }
            }
        }
    }
    drop(base);
    (Arc::unwrap_or_clone(cur), kept)
}
