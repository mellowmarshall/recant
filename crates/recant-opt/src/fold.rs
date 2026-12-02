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

fn count_uses(b: &Block) -> HashMap<Value, usize> {
    let mut uses: HashMap<Value, usize> = HashMap::new();
    let mut bump = |v: Value| *uses.entry(v).or_insert(0) += 1;
    for ins in &b.body {
        match ins {
            Instr::Update { src, e, .. } => {
                bump(*src);
                e.each_value(&mut bump);
            }
            Instr::Swap { src, .. } => {
                bump(src.0);
                bump(src.1);
            }
            Instr::Call { args, .. } => args.iter().for_each(|v| bump(*v)),
            Instr::Mem { src, addr, .. } => {
                bump(*src);
                addr.each_value(&mut bump);
            }
            Instr::Flag { src, .. } => bump(*src),
        }
    }
    match &b.tail {
        Link::Ends(vs) | Link::Jump(_, vs) => vs.iter().for_each(|v| bump(*v)),
        Link::Fork(f) => {
            f.cond.each_value(&mut bump);
            f.values.iter().for_each(|v| bump(*v));
        }
    }
    uses
}

fn pure_between(body: &[Instr], i: usize, j: usize) -> bool {
    body[i + 1..j]
        .iter()
        .all(|ins| matches!(ins, Instr::Update { .. } | Instr::Swap { .. }))
}

fn next_candidates(m: &Module, place: Place, block: usize) -> Vec<Arc<Module>> {
    let b = &place.of(m).blocks[block];
    let uses = count_uses(b);
    let mut out = Vec::new();
    for i in 0..b.body.len() {
        match &b.body[i] {
            Instr::Update {
                op: op1,
                dst: v1,
                src: v0,
                e: e1,
            } if uses.get(v1) == Some(&1) => {
                for j in (i + 1)..b.body.len() {
                    if !pure_between(&b.body, i, j) {
                        break;
                    }
                    let Instr::Update {
                        op: op2,
                        dst: v2,
                        src: s2,
                        e: e2,
                    } = &b.body[j]
                    else {
                        continue;
                    };
                    if *s2 != *v1 {
                        continue;
                    }
                    if is_inverse_pair(*op1, e1, *op2, e2) {
                        let mut next = m.clone();
                        let nb = Arc::make_mut(&mut place.of_mut(&mut next).blocks[block]);
                        nb.body.remove(j);
                        nb.body.remove(i);
                        emit::rename_rest(nb, j - 1, &HashMap::from([(*v2, *v0)]));
                        out.push(Arc::new(next));
                    } else if let (Expr::Lit(c1), Expr::Lit(c2)) = (e1, e2)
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
                        out.push(Arc::new(next));
                    }
                    break;
                }
            }
            Instr::Swap {
                dst: (a1, b1),
                src: (a0, b0),
            } if uses.get(a1) == Some(&1) && uses.get(b1) == Some(&1) => {
                for j in (i + 1)..b.body.len() {
                    if !pure_between(&b.body, i, j) {
                        break;
                    }
                    let Instr::Swap {
                        dst: (a2, b2),
                        src: (sa, sb),
                    } = b.body[j]
                    else {
                        continue;
                    };
                    let map = if (sa, sb) == (*a1, *b1) {
                        Some(HashMap::from([(a2, *a0), (b2, *b0)]))
                    } else if (sa, sb) == (*b1, *a1) {
                        Some(HashMap::from([(a2, *b0), (b2, *a0)]))
                    } else {
                        None
                    };
                    if let Some(map) = map {
                        let mut next = m.clone();
                        let nb = Arc::make_mut(&mut place.of_mut(&mut next).blocks[block]);
                        nb.body.remove(j);
                        nb.body.remove(i);
                        emit::rename_rest(nb, j - 1, &map);
                        out.push(Arc::new(next));
                        break;
                    }
                }
            }
            _ => {}
        }
    }
    out
}

pub(crate) fn optimize_parked(
    m: &Module,
    accept: &mut dyn FnMut(&Module, &Module) -> bool,
) -> (Module, usize) {
    let flagged = pipeline::has_flags(m);
    if flagged && !pipeline::parks_safe(m) {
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
            loop {
                let mut accepted = false;
                for cand in next_candidates(&cur, place, block) {
                    let Some(after) = base.changed(&cand, place) else {
                        continue;
                    };
                    if after.cost.improves(&base.cost)
                        && (!flagged || pipeline::flags_kept(&cur, &cand))
                        && accept(&cur, &cand)
                    {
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
