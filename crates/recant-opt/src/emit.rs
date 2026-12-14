//! Steps (`crate::synth`) as R-MIR instructions, and the values that the
//! rest of the block reads after a rewritten region.
//!
//! A linear map on a word is written as shifted, masked copies of it, one
//! per diagonal: the bits that move `d` places left are `(x & m) << d`
//! (`x << d` when every bit that can move does), and those that move `d`
//! places right `(x & m) >> d`. A rotation by `k` is `(x << k) ^ (x >>
//! (32 - k))`, which PISA-T selects as `SLLX` and `SRLX` into the target.

use crate::gf2::Mat32;
use crate::synth::{Mask, Step};
use recant_mir::ir::{BinOp, Block, Expr, Instr, Link, ShiftOp, UpdateOp, Value};
use std::collections::HashMap;

/// `a ^ b`, or the other when one is absent.
fn xor(a: Option<Expr>, b: Expr) -> Expr {
    match a {
        None => b,
        Some(a) => Expr::Bin(BinOp::Xor, Box::new(a), Box::new(b)),
    }
}

fn shift(op: ShiftOp, e: Expr, k: u32) -> Expr {
    Expr::Shift(op, Box::new(e), k)
}

fn and(e: Expr, m: u32) -> Expr {
    Expr::Bin(BinOp::And, Box::new(e), Box::new(Expr::Lit(m)))
}

/// `t` applied to the word of `v`, as an expression; `None` for the 0 map.
pub fn term(t: &Mat32, v: Value, acc: Option<Expr>) -> Option<Expr> {
    let mut out = acc;
    for d in 0..32u32 {
        // bits r ≥ d that take bit r - d (left by d)
        let left = (d..32).fold(0u32, |m, r| m | (t[r as usize] >> (r - d) & 1) << r);
        if left != 0 {
            let full = u32::MAX << d;
            let base = match left == full {
                true => Expr::Val(v),
                false => and(Expr::Val(v), left >> d),
            };
            out = Some(xor(
                out,
                if d == 0 {
                    base
                } else {
                    shift(ShiftOp::Left, base, d)
                },
            ));
        }
        if d == 0 {
            continue;
        }
        // bits r ≤ 31 - d that take bit r + d (right by d)
        let right = (0..32 - d).fold(0u32, |m, r| m | (t[r as usize] >> (r + d) & 1) << r);
        if right != 0 {
            let full = u32::MAX >> d;
            let base = match right == full {
                true => Expr::Val(v),
                false => and(Expr::Val(v), right << d),
            };
            out = Some(xor(out, shift(ShiftOp::Right, base, d)));
        }
    }
    out
}

/// The operand of a `^=` step: its terms on the slots' current values,
/// then its constant; `None` when it adds nothing.
pub fn operand(terms: &[(usize, Mat32)], k: u32, cur: &[Value]) -> Option<Expr> {
    let e = terms.iter().fold(None, |acc, (j, t)| term(t, cur[*j], acc));
    match k {
        0 => e,
        k => Some(xor(e, Expr::Lit(k))),
    }
}

/// `cur[slot] op= e`, defining a fresh value; `cur` then holds it.
fn update(
    cur: &mut [Value],
    slot: usize,
    op: UpdateOp,
    e: Expr,
    fresh: &mut impl FnMut() -> Value,
) -> Instr {
    let dst = fresh();
    let src = std::mem::replace(&mut cur[slot], dst);
    Instr::Update { op, dst, src, e }
}

/// One step as instructions on the slots' current values `cur`, defining
/// fresh values from `fresh`; `cur` then holds the values they define.
/// Empty for a step that does nothing. A [`Step::Masked`] is three:
/// `t ^= x >> 31; x ^= (0 - t) & mask; t ^= x >> 31`.
pub fn instr(s: &Step, cur: &mut [Value], fresh: &mut impl FnMut() -> Value) -> Vec<Instr> {
    match s {
        Step::Xor { slot, terms, k } => operand(terms, *k, cur)
            .map(|e| update(cur, *slot, UpdateOp::Xor, e, fresh))
            .into_iter()
            .collect(),
        Step::Rot { slot, k } => vec![update(cur, *slot, UpdateOp::Rotl, Expr::Lit(*k), fresh)],
        Step::Swap(a, b) => {
            let dst = (fresh(), fresh());
            let src = (cur[*a], cur[*b]);
            cur[*a] = dst.0;
            cur[*b] = dst.1;
            vec![Instr::Swap { dst, src }]
        }
        Step::Masked { slot, temp, mask } => {
            let top = |cur: &[Value]| shift(ShiftOp::Right, Expr::Val(cur[*slot]), 31);
            let first = update(cur, *temp, UpdateOp::Xor, top(cur), fresh);
            let m = match mask {
                Mask::Lit(k) => Expr::Lit(*k),
                Mask::Slot(h) => Expr::Val(cur[*h]),
            };
            let all = Expr::Bin(
                BinOp::Sub,
                Box::new(Expr::Lit(0)),
                Box::new(Expr::Val(cur[*temp])),
            );
            let e = Expr::Bin(BinOp::And, Box::new(all), Box::new(m));
            let step = update(cur, *slot, UpdateOp::Xor, e, fresh);
            let last = update(cur, *temp, UpdateOp::Xor, top(cur), fresh);
            vec![first, step, last]
        }
    }
}

/// The steps as instructions from the region's start values `inputs`;
/// gives them and, for each slot, the value it ends with.
pub fn instrs(
    steps: &[Step],
    inputs: &[Value],
    fresh: &mut impl FnMut() -> Value,
) -> (Vec<Instr>, Vec<Value>) {
    let mut cur = inputs.to_vec();
    let out = steps
        .iter()
        .flat_map(|s| instr(s, &mut cur, fresh))
        .collect();
    (out, cur)
}

/// `v` renamed by `map`.
fn renamed(map: &HashMap<Value, Value>, v: Value) -> Value {
    map.get(&v).copied().unwrap_or(v)
}

pub(crate) fn rename_expr(map: &HashMap<Value, Value>, e: &mut Expr) {
    match e {
        Expr::Lit(_) => {}
        Expr::Val(v) => *v = renamed(map, *v),
        Expr::Bin(_, a, b) => {
            rename_expr(map, a);
            rename_expr(map, b);
        }
        Expr::Not(a) | Expr::Shift(_, a, _) => rename_expr(map, a),
        Expr::Wide(_, args) => args.iter_mut().for_each(|a| rename_expr(map, a)),
    }
}

/// Rename the values that the instructions of `b` from index `from`, and
/// its tail, read or consume. Their definitions are other values (SSA),
/// so only uses change.
pub fn rename_rest(b: &mut Block, from: usize, map: &HashMap<Value, Value>) {
    for i in &mut b.body[from..] {
        match i {
            Instr::Update { src, e, .. } => {
                *src = renamed(map, *src);
                rename_expr(map, e);
            }
            Instr::Swap { src, .. } => *src = (renamed(map, src.0), renamed(map, src.1)),
            Instr::Call { args, .. } => args.iter_mut().for_each(|a| *a = renamed(map, *a)),
            Instr::Mem { src, addr, .. } => {
                *src = renamed(map, *src);
                rename_expr(map, addr);
            }
            Instr::Flag { src, .. } => *src = renamed(map, *src),
        }
    }
    match &mut b.tail {
        Link::Ends(vs) | Link::Jump(_, vs) => vs.iter_mut().for_each(|v| *v = renamed(map, *v)),
        Link::Fork(f) => {
            f.values.iter_mut().for_each(|v| *v = renamed(map, *v));
            rename_expr(map, &mut f.cond);
        }
    }
}
