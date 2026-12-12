//! The words of the core terms in QF_BV, read from spec/core/core.bend's
//! `eval` and `apply` (rules R-EXP, R-MUL, R-SHIFT, R-ROT), for the
//! `lower` certificates. It shares no code with recant-mir, nor with the
//! R-MIR encoding (`rmir_word`): each operator is written here from its
//! core.bend definition, so the two sides of a `lower` certificate are
//! two readings.
//!
//! - `ENot`, `EEq`, `ELt` give 1 for true and 0 for false (`b2w`); `ELt`
//!   is unsigned (`Word.cmp`).
//! - `EShl{a, k}` and `EShr{a, k}` shift by the constant `k` one bit at a
//!   time (`shlk`, `shrk`), so `k` ≥ 32 gives 0: the low `32 - k` bits move
//!   up (down) and zeros come in.
//! - `rotl=` and `rotr=` turn the word by `amt(k)`, the low 5 bits of the
//!   operand, one bit at a time (`rotlk`, `rotrk`; left moves bit i to bit
//!   i + 1): the high (low) half of the word doubled and shifted.
//! - `EMul` is the low 32 bits of the product, `(mul32 a b)`, the product
//!   the scripts define once (`crate::smtlib`).

use crate::core_terms::{Bin, Exp, Op};
use crate::smtlib::{app, eq, extract, ite, lit, mul, not, zext};

/// The word of `e` on a store whose variable `i` is the term `store[i]`;
/// `None` when `e` reads a variable the store has not (core.bend `vars_in`
/// rules this out for a checked term).
pub fn eval(e: &Exp, store: &[String]) -> Option<String> {
    Some(match e {
        Exp::Lit(v) => lit(32, u64::from(*v)),
        Exp::Var(x) => store.get(*x)?.clone(),
        Exp::Bin(op, a, b) => {
            let (a, b) = (eval(a, store)?, eval(b, store)?);
            match op {
                Bin::Add => app("bvadd", &[&a, &b]),
                Bin::Sub => app("bvsub", &[&a, &b]),
                Bin::Xor => app("bvxor", &[&a, &b]),
                Bin::And => app("bvand", &[&a, &b]),
                Bin::Or => app("bvor", &[&a, &b]),
                Bin::Eq => b2w(&eq(&a, &b)),
                Bin::Lt => b2w(&app("bvult", &[&a, &b])),
                Bin::Mul => mul(32, &a, &b),
                Bin::Shl => app("bvshl", &[&a, &b]),
                Bin::Shr => app("bvlshr", &[&a, &b]),
                Bin::Sar => app("bvashr", &[&a, &b]),
            }
        }
        Exp::Not(a) => b2w(&not(&truth(&eval(a, store)?))),
        Exp::Shl(a, k) => {
            let a = eval(a, store)?;
            match *k {
                0 => a,
                k if k >= 32 => lit(32, 0),
                k => app("concat", &[&extract(31 - k, 0, &a), &lit(k, 0)]),
            }
        }
        Exp::Shr(a, k) => {
            let a = eval(a, store)?;
            match *k {
                0 => a,
                k if k >= 32 => lit(32, 0),
                k => app("concat", &[&lit(k, 0), &extract(31, k, &a)]),
            }
        }
    })
}

/// A word is true when it is not zero (core.bend `truth`).
pub fn truth(w: &str) -> String {
    not(&eq(w, &lit(32, 0)))
}

/// 1 for true, 0 for false (core.bend `b2w`).
fn b2w(b: &str) -> String {
    ite(b, &lit(32, 1), &lit(32, 0))
}

/// `apply(op, h, k)`.
pub fn apply(op: Op, h: &str, k: &str) -> String {
    // amt(k): the low 5 bits, widened to the 64-bit doubled word
    let amt = zext(59, &extract(4, 0, k));
    let twice = app("concat", &[h, h]);
    match op {
        Op::Add => app("bvadd", &[h, k]),
        Op::Sub => app("bvsub", &[h, k]),
        Op::Xor => app("bvxor", &[h, k]),
        // bit i of h goes to bit i + amt: the high half of (h h) << amt
        Op::Rotl => extract(63, 32, &app("bvshl", &[&twice, &amt])),
        // bit i of h goes to bit i - amt: the low half of (h h) >> amt
        Op::Rotr => extract(31, 0, &app("bvlshr", &[&twice, &amt])),
    }
}
