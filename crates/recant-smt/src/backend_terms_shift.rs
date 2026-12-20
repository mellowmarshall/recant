//! Conditional-swap term representation (`T::Mux`) and barrel-shifter
//! normalization for [`crate::backend_struct`] (#2306).
//!
//! During a step's straight-line execution, [`cswap`] produces `O(1)`
//! [`T::Mux`] nodes so that `inverse(Cswap)` restores every scratch register
//! across all five barrel-shifter stages and the wide-count guard (`<<`,
//! `>>`, `>>$`) by same-condition cancellation instead of expanding `prev`
//! three times per stage. At step boundaries (and before memory/address
//! checks), [`normalize_mux`] collapses exact 5-stage barrel shifters back to
//! `T::Bin(op_code(Shl|Shr|Sar), a, count)` and expands every other `T::Mux`
//! back to `e ^ (flag * (e ^ t))`.

use crate::backend_terms::{T, add, bin, not, op_code, scale, shift, update, xor};
use recant_mir::ir::{BinOp, ShiftOp, UpdateOp};
use std::borrow::Cow;
use std::collections::BTreeMap;

const BIN_OPS: [BinOp; 15] = [
    BinOp::Add,
    BinOp::Sub,
    BinOp::Xor,
    BinOp::Eq,
    BinOp::And,
    BinOp::Or,
    BinOp::Lt,
    BinOp::Mul,
    BinOp::Shl,
    BinOp::Shr,
    BinOp::Sar,
    BinOp::Div,
    BinOp::Rem,
    BinOp::SDiv,
    BinOp::SRem,
];

fn op_from_code(code: u8) -> Option<BinOp> {
    BIN_OPS.into_iter().find(|op| op_code(*op) == code)
}

/// Canonical `if cond != 0 { then_ } else { else_ }`, collapsing constant
/// conditions, equal branches, and redundant same-condition nesting so
/// `inverse(Cswap)` cancels directly.
pub(crate) fn mux(cond: &T, then_: &T, else_: &T) -> T {
    let f = not(&not(cond));
    match f {
        T::Const(0) => return else_.clone(),
        T::Const(_) => return then_.clone(),
        _ => {}
    }
    let t = match then_ {
        T::Mux(f2, t1, _) if f2.as_ref() == &f => t1.as_ref(),
        other => other,
    };
    let e = match else_ {
        T::Mux(f2, _, e2) if f2.as_ref() == &f => e2.as_ref(),
        other => other,
    };
    if t == e {
        return t.clone();
    }
    T::Mux(Box::new(f), Box::new(t.clone()), Box::new(e.clone()))
}

/// Result pair `(a', b')` of `Cswap(a, b, c)` in `O(1)` term size.
pub(crate) fn cswap(a: &T, b: &T, c: &T) -> (T, T) {
    (mux(c, b, a), mux(c, a, b))
}

/// Whether `t` contains any [`T::Mux`] node.
pub(crate) fn has_mux(t: &T) -> bool {
    match t {
        T::Const(_) | T::Atom(_) => false,
        T::Mux(..) => true,
        T::Sum(_, vs) => vs.iter().any(|(x, _)| has_mux(x)),
        T::Xor(_, vs) => vs.iter().any(has_mux),
        T::Bin(_, a, b) | T::Rot(_, a, b) => has_mux(a) || has_mux(b),
        T::Not(a) | T::Shift(_, a, _) => has_mux(a),
    }
}

/// Borrow `t` unchanged when it contains no [`T::Mux`], else normalize it.
pub(crate) fn normalize_if_mux(t: &T) -> Cow<'_, T> {
    if has_mux(t) {
        Cow::Owned(normalize_mux(t))
    } else {
        Cow::Borrowed(t)
    }
}

/// Normalize every [`T::Mux`] in `regs` and `mem` in place.
pub(crate) fn normalize_mux_state(regs: &mut [T], mem: &mut BTreeMap<u32, T>) {
    for r in regs {
        if has_mux(r) {
            *r = normalize_mux(r);
        }
    }
    let mut changed = false;
    for v in mem.values_mut() {
        if has_mux(v) {
            *v = normalize_mux(v);
            changed = true;
        }
    }
    if changed {
        mem.retain(|_, v| *v != T::Const(0));
    }
}

fn sar_step(prev: &T, n: u32) -> T {
    let shifted = shift(ShiftOp::Right, prev, n);
    let sign = shift(ShiftOp::Right, prev, 31);
    let mask = T::Const(u32::MAX << (32 - n));
    add(&shifted, &bin(BinOp::Mul, &sign, &mask))
}

fn barrel_step(op: BinOp, prev: &T, n: u32) -> T {
    match op {
        BinOp::Shl => shift(ShiftOp::Left, prev, n),
        BinOp::Shr => shift(ShiftOp::Right, prev, n),
        BinOp::Sar => sar_step(prev, n),
        _ => unreachable!(),
    }
}

fn wide_count(cond: &T) -> Option<&T> {
    let inner = match cond {
        T::Not(a) => match a.as_ref() {
            T::Not(b) => b.as_ref(),
            _ => return None,
        },
        other => other,
    };
    let T::Shift(false, count, 5) = inner else {
        return None;
    };
    (cond == &not(&not(&shift(ShiftOp::Right, count, 5)))).then_some(count.as_ref())
}

fn match_barrel_shift(t: &T) -> Option<T> {
    let T::Mux(cond, fill, stage4) = t else {
        return None;
    };
    let count = wide_count(cond)?;
    for op in [BinOp::Shl, BinOp::Shr, BinOp::Sar] {
        let mut cur = stage4.as_ref();
        let mut ok = true;
        for i in (0..5u32).rev() {
            let T::Mux(bit, cand, prev) = cur else {
                ok = false;
                break;
            };
            let want_bit = shift(ShiftOp::Right, &shift(ShiftOp::Left, count, 31 - i), 31);
            if bit.as_ref() != &want_bit || cand.as_ref() != &barrel_step(op, prev, 1 << i) {
                ok = false;
                break;
            }
            cur = prev.as_ref();
        }
        if !ok {
            continue;
        }
        let want_fill = match op {
            BinOp::Sar => scale(&shift(ShiftOp::Right, cur, 31), u32::MAX),
            _ => T::Const(0),
        };
        if fill.as_ref() == &want_fill {
            return Some(bin(op, &normalize_mux(cur), &normalize_mux(count)));
        }
    }
    None
}

/// Eliminate every [`T::Mux`] in `t`: collapse exact 5-stage barrel shifters
/// to `T::Bin(op_code(Shl|Shr|Sar), a, count)` and expand all others to
/// `e ^ (flag * (e ^ t))`, rebuilding parents through smart constructors.
pub(crate) fn normalize_mux(t: &T) -> T {
    if !has_mux(t) {
        return t.clone();
    }
    match t {
        T::Const(_) | T::Atom(_) => t.clone(),
        T::Mux(c, then_, else_) => {
            if let Some(collapsed) = match_barrel_shift(t) {
                return collapsed;
            }
            let nc = normalize_mux(c);
            let nt = normalize_mux(then_);
            let ne = normalize_mux(else_);
            xor(&ne, &bin(BinOp::Mul, &nc, &xor(&ne, &nt)))
        }
        T::Sum(k, vs) => vs.iter().fold(T::Const(*k), |acc, (x, c)| {
            add(&acc, &scale(&normalize_mux(x), *c))
        }),
        T::Xor(k, vs) => vs
            .iter()
            .fold(T::Const(*k), |acc, x| xor(&acc, &normalize_mux(x))),
        T::Bin(code, a, b) => match op_from_code(*code) {
            Some(op) => bin(op, &normalize_mux(a), &normalize_mux(b)),
            None => T::Bin(
                *code,
                Box::new(normalize_mux(a)),
                Box::new(normalize_mux(b)),
            ),
        },
        T::Not(a) => not(&normalize_mux(a)),
        T::Shift(left, a, k) => {
            let op = if *left { ShiftOp::Left } else { ShiftOp::Right };
            shift(op, &normalize_mux(a), *k)
        }
        T::Rot(left, a, n) => {
            let op = if *left {
                UpdateOp::Rotl
            } else {
                UpdateOp::Rotr
            };
            update(op, &normalize_mux(a), &normalize_mux(n))
        }
    }
}
