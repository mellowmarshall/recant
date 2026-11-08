//! Words that depend on one bit: the lifter's selects and bit tests in
//! the linear reading (`crate::linear`, issue #336).
//!
//! A word *depends on one bit* when each row of its affine form is 0 or
//! one row `s` (one parity of the input bits): then the word is
//! `w0 ^ (s ? d : 0)`, with `w0` its constant and `d` the rows that are
//! `s`. An operator on words that are constants or depend on the same bit
//! `s` is a function of `s` alone, and a function of one bit is affine:
//! `op(a, b) = f0 ^ (s ? f0 ^ f1 : 0)`, with `f0 = op(a0, b0)` and
//! `f1 = op(a0 ^ da, b0 ^ db)`, both computed by R-MIR's own evaluator
//! (`recant_mir::eval`). So the reading is exact for every operator, on
//! every word, wherever it applies. The forms the lifter writes for "a bit
//! times a word":
//!
//! | Lifted form | Why it depends on one bit |
//! |---|---|
//! | `y ^ b * (x ^ y)`, `b` one bit, `x ^ y` constant | the select `b ? x : y` |
//! | `!(e == 0)`, `!!e`, `e == k`, `e` one bit | a bit test |
//! | `(0 - b) & k`, `b` one bit | a mask of `b` |
//! | `e < 2^j` with `e >> j` one bit | `e < 2^j` is `(e >> j) == 0` (unsigned) |
//!
//! The last one reads the lifter's signed byte test `(x ^ 128) < 128`
//! when `x`'s bits above 7 are known to be 0 (an entry contract,
//! `crate::region::find_under`); on a free word it is not affine and is
//! refused.

use crate::gf2::Bits;
use crate::linear::Form;
use recant_mir::eval::eval;
use recant_mir::ir::{BinOp, Expr, ShiftOp};

/// `w`'s bit and the rows that are it: `Some((Some(s), d))` when every
/// row of `w` is 0 or `s`, `Some((None, 0))` for a constant, `None` when
/// `w` depends on more than one bit.
fn bit_of(w: &Form) -> Option<(Option<&Bits>, u32)> {
    let mut s: Option<&Bits> = None;
    let mut d = 0;
    for (r, row) in w.rows.iter().enumerate() {
        if row.is_zero() {
            continue;
        }
        match s {
            Some(t) if t != row => return None,
            _ => s = Some(row),
        }
        d |= 1 << r;
    }
    Some((s, d))
}

/// `f` of the words `ws`, as a form, when they depend on one bit (the
/// same one; constants are free); `None` when they do not, when all are
/// constants (the caller folds those) or when `f` refuses a word.
fn of_one_bit(ws: &[&Form], f: impl Fn(&[u32]) -> Option<u32>) -> Option<Form> {
    let mut s: Option<&Bits> = None;
    let mut d = Vec::with_capacity(ws.len());
    for w in ws {
        let (t, dw) = bit_of(w)?;
        if let Some(t) = t {
            if s.is_some_and(|s| s != t) {
                return None;
            }
            s = Some(t);
        }
        d.push(dw);
    }
    let s = s?;
    let w0: Vec<u32> = ws.iter().map(|w| w.k).collect();
    let w1: Vec<u32> = ws.iter().zip(&d).map(|(w, d)| w.k ^ d).collect();
    let (f0, f1) = (f(&w0)?, f(&w1)?);
    let mut out = Form::constant(s.width(), f0);
    for r in (0..32).filter(|r| (f0 ^ f1) >> r & 1 == 1) {
        out.rows[r] = s.clone();
    }
    Some(out)
}

/// `op` on two literals, by R-MIR's evaluator.
fn lits(op: BinOp, x: u32, y: u32) -> Option<u32> {
    let e = Expr::Bin(op, Box::new(Expr::Lit(x)), Box::new(Expr::Lit(y)));
    eval(&e, &|_| None)
}

/// `a op b` when it is a function of one bit (module documentation).
pub fn bin(op: BinOp, a: &Form, b: &Form) -> Option<Form> {
    if let Some(f) = of_one_bit(&[a, b], |w| lits(op, w[0], w[1])) {
        return Some(f);
    }
    // `a < 2^j` is `(a >> j) == 0` on unsigned words
    if op == BinOp::Lt && b.is_constant() && b.k.is_power_of_two() {
        let hi = a.shift(ShiftOp::Right, b.k.trailing_zeros());
        return of_one_bit(&[&hi], |w| lits(BinOp::Eq, w[0], 0));
    }
    None
}

/// `!a` (logical: 1 when `a` is 0, else 0) when `a` depends on one bit.
pub fn not(a: &Form) -> Option<Form> {
    of_one_bit(&[a], |w| {
        eval(&Expr::Not(Box::new(Expr::Lit(w[0]))), &|_| None)
    })
}
