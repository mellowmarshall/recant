//! SSA block rewriting and value substitution for Pass 2 (`crate::pebble`,
//! `crate::park_opt`).

use super::Candidate;
use recant_mir::ir::{Block, Expr, FlagOp, Instr, Link, Value};
use std::collections::HashMap;

fn resolve(mut v: Value, map: &HashMap<Value, Value>) -> Value {
    while let Some(&next) = map.get(&v) {
        v = next;
    }
    v
}

fn subst_expr(e: &mut Expr, map: &HashMap<Value, Value>) {
    match e {
        Expr::Lit(_) => {}
        Expr::Val(v) => *v = resolve(*v, map),
        Expr::Bin(_, a, b) => {
            subst_expr(a, map);
            subst_expr(b, map);
        }
        Expr::Not(a) | Expr::Shift(_, a, _) => subst_expr(a, map),
        Expr::Wide(_, args) => args.iter_mut().for_each(|a| subst_expr(a, map)),
    }
}

pub(crate) fn subst_instr(i: &mut Instr, map: &HashMap<Value, Value>) {
    match i {
        Instr::Update { src, e, .. } => {
            *src = resolve(*src, map);
            subst_expr(e, map);
        }
        Instr::Swap { src, .. } => {
            src.0 = resolve(src.0, map);
            src.1 = resolve(src.1, map);
        }
        Instr::Call { args, .. } => {
            for v in args {
                *v = resolve(*v, map);
            }
        }
        Instr::Mem { src, addr, .. } => {
            *src = resolve(*src, map);
            subst_expr(addr, map);
        }
        Instr::Flag { src, .. } => {
            *src = resolve(*src, map);
        }
    }
}

pub(crate) fn subst_link(l: &mut Link, map: &HashMap<Value, Value>) {
    match l {
        Link::Ends(vs) | Link::Jump(_, vs) => {
            for v in vs {
                *v = resolve(*v, map);
            }
        }
        Link::Fork(f) => {
            subst_expr(&mut f.cond, map);
            for v in &mut f.values {
                *v = resolve(*v, map);
            }
        }
    }
}

/// `block`'s body and tail with each burned region's tail or `uncall` replaced
/// by explicit burns, substituting unmodified call results straight through.
pub(super) fn rewrite_block(
    rs: &[Candidate],
    cuts: &[Option<usize>],
    block: &Block,
) -> (Vec<Instr>, Link) {
    let body = &block.body;
    let mut drop = vec![false; body.len()];
    let mut replace: Vec<Vec<Instr>> = vec![Vec::new(); body.len()];
    let mut subst: HashMap<Value, Value> = HashMap::new();
    for (c, j) in rs.iter().zip(cuts) {
        let Some(j) = *j else { continue };
        match c {
            Candidate::Update(a) => {
                a.chain[j..].iter().for_each(|&p| drop[p] = true);
                replace[a.chain[j]].push(Instr::Flag {
                    op: FlagOp::Burn,
                    dst: a.vals[a.len()],
                    src: a.vals[j],
                });
            }
            Candidate::Call(pair) => {
                drop[pair.uncall] = true;
                if let Instr::Call { args, results, .. } = &body[pair.uncall] {
                    for s in 0..args.len() {
                        if pair.slots.contains(&s) {
                            replace[pair.uncall].push(Instr::Flag {
                                op: FlagOp::Burn,
                                dst: results[s],
                                src: args[s],
                            });
                        } else {
                            subst.insert(results[s], args[s]);
                        }
                    }
                }
            }
        }
    }
    let mut out = Vec::with_capacity(body.len());
    for pos in 0..body.len() {
        if !replace[pos].is_empty() {
            out.extend(replace[pos].iter().cloned());
        } else if !drop[pos] {
            out.push(body[pos].clone());
        }
    }
    let mut tail = block.tail.clone();
    if !subst.is_empty() {
        for i in &mut out {
            subst_instr(i, &subst);
        }
        subst_link(&mut tail, &subst);
    }
    (out, tail)
}
