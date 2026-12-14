//! The linear reading of R-MIR: which expressions and instructions are
//! affine maps over GF(2) on the words they touch, and which maps they
//! are. The operators' meanings are R-MIR's (`recant_mir::eval`, core.bend
//! `eval` and `apply`); this module reads only those that are affine:
//!
//! | Form | Affine because |
//! |---|---|
//! | a literal, a value | constant, identity |
//! | `a ^ b` | sum |
//! | `a << k`, `a >> k` | a fixed bit move (0 past the word) |
//! | `a & k`, `k & a` with `k` constant | keeps the bits of `k` |
//! | `a \| b` with `a` or `b` constant | sets the constant's bits |
//! | `a \| b` with no bit that both can set | then `a \| b` is `a ^ b` |
//! | any operator on constants only | a constant (`recant_mir::eval`) |
//! | any operator, `!` and `e < 2^j` on words that depend on one bit (with [`expr_under`]'s `one_bit`) | a function of one bit (`crate::onebit`) |
//! | `x ^= e` with `e` affine | sum |
//! | `x rotl= k`, `x rotr= k` with `k` constant | a bit permutation (low 5 bits of `k`) |
//! | `swap(a, b)` | a word permutation |
//!
//! Everything else (`+`, `-`, `*`, compares and logical not on words that
//! depend on more than one bit, an `|` whose operands can share a set bit
//! and depend on more than one bit, a rotation by a variable amount, `+=`,
//! `-=`, a call) is not read: it ends a region.
//!
//! **The one-bit forms are read under an entry contract only** (issue
//! #336, `crate::region::find_under`), though each is exact on every
//! word: from every entry they also lengthen regions of other real
//! programs (the lifter's sign extension `0 - (x >> 31)` in `ops_signed`,
//! for one), and recant-smt's tests pin those programs' regions and
//! certify their candidates. Reading them from every entry waits on those
//! tests being updated with it (the follow-up of #336).

use crate::gf2::Bits;
use crate::onebit;
use recant_mir::eval::eval;
use recant_mir::ir::{BinOp, Expr, ShiftOp, UpdateOp};

/// A word as an affine function of a region's input bits: bit `r` of the
/// word is the parity of `rows[r]` and the input, then `^` bit `r` of `k`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Form {
    /// One row per bit of the word, over the input bits.
    pub rows: Vec<Bits>,
    /// The constant.
    pub k: u32,
}

impl Form {
    /// The constant word `k` over `n` input bits.
    pub fn constant(n: usize, k: u32) -> Form {
        Form {
            rows: vec![Bits::zero(n); 32],
            k,
        }
    }

    /// Input slot `j` itself, over `n` input bits.
    pub fn input(n: usize, j: usize) -> Form {
        Form::input_under(n, j, 0)
    }

    /// Input slot `j` when the bits of `zero` are known to be 0 (an entry
    /// contract, `crate::region::find_under`): those rows are 0.
    pub fn input_under(n: usize, j: usize, zero: u32) -> Form {
        Form {
            rows: (0..32)
                .map(|r| match zero >> r & 1 {
                    0 => Bits::unit(n, 32 * j + r),
                    _ => Bits::zero(n),
                })
                .collect(),
            k: 0,
        }
    }

    /// Does the word depend on no input bit?
    pub fn is_constant(&self) -> bool {
        self.rows.iter().all(Bits::is_zero)
    }

    /// Can bit `r` be 1?
    fn can_set(&self, r: usize) -> bool {
        !self.rows[r].is_zero() || self.k >> r & 1 == 1
    }

    fn zero_row(&self) -> Bits {
        Bits::zero(self.rows[0].width())
    }

    /// `self ^ o`.
    pub fn xor(&self, o: &Form) -> Form {
        let mut out = self.clone();
        for (a, b) in out.rows.iter_mut().zip(&o.rows) {
            a.xor(b);
        }
        out.k ^= o.k;
        out
    }

    /// The word shifted by `k` (left or right, logical; 0 for `k` ≥ 32).
    pub fn shift(&self, op: ShiftOp, k: u32) -> Form {
        let at = |r: usize| -> Option<usize> {
            let r = r as i64
                + if op == ShiftOp::Left {
                    -(k as i64)
                } else {
                    k as i64
                };
            (0..32).contains(&r).then_some(r as usize)
        };
        Form {
            rows: (0..32)
                .map(|r| at(r).map_or_else(|| self.zero_row(), |s| self.rows[s].clone()))
                .collect(),
            k: match op {
                ShiftOp::Left => self.k.checked_shl(k).unwrap_or(0),
                ShiftOp::Right => self.k.checked_shr(k).unwrap_or(0),
            },
        }
    }

    /// The word rotated left by `k mod 32`.
    pub fn rotl(&self, k: u32) -> Form {
        let k = (k % 32) as usize;
        Form {
            rows: (0..32)
                .map(|r| self.rows[(r + 32 - k) % 32].clone())
                .collect(),
            k: self.k.rotate_left(k as u32),
        }
    }

    /// `self & m` for a constant `m`.
    fn and_const(&self, m: u32) -> Form {
        let mut out = self.clone();
        for r in (0..32).filter(|r| m >> r & 1 == 0) {
            out.rows[r] = self.zero_row();
        }
        out.k &= m;
        out
    }

    /// `self | m` for a constant `m`.
    fn or_const(&self, m: u32) -> Form {
        let mut out = self.clone();
        for r in (0..32).filter(|r| m >> r & 1 == 1) {
            out.rows[r] = self.zero_row();
        }
        out.k |= m;
        out
    }
}

/// The affine form of `e` over `n` input bits, reading each value's form
/// with `read`; `None` when `e` is not affine (module documentation).
/// The one-bit forms are not read ([`expr_under`]).
pub fn expr(e: &Expr, n: usize, read: &impl Fn(recant_mir::ir::Value) -> Form) -> Option<Form> {
    expr_under(e, n, read, false)
}

/// [`expr`], reading the one-bit forms too when `one_bit` (under an entry
/// contract, module documentation).
pub fn expr_under(
    e: &Expr,
    n: usize,
    read: &impl Fn(recant_mir::ir::Value) -> Form,
    one_bit: bool,
) -> Option<Form> {
    let sub = |a: &Expr| expr_under(a, n, read, one_bit);
    match e {
        Expr::Lit(k) => Some(Form::constant(n, *k)),
        Expr::Val(v) => Some(read(*v)),
        Expr::Bin(op, a, b) => {
            let (fa, fb) = (sub(a)?, sub(b)?);
            match op {
                BinOp::Xor => Some(fa.xor(&fb)),
                BinOp::And if fb.is_constant() => Some(fa.and_const(fb.k)),
                BinOp::And if fa.is_constant() => Some(fb.and_const(fa.k)),
                BinOp::Or if fb.is_constant() => Some(fa.or_const(fb.k)),
                BinOp::Or if fa.is_constant() => Some(fb.or_const(fa.k)),
                BinOp::Or if (0..32).all(|r| !(fa.can_set(r) && fb.can_set(r))) => {
                    Some(fa.xor(&fb))
                }
                _ if fa.is_constant() && fb.is_constant() => {
                    let lits = Expr::Bin(*op, Box::new(Expr::Lit(fa.k)), Box::new(Expr::Lit(fb.k)));
                    Some(Form::constant(n, eval(&lits, &|_| None)?))
                }
                _ if one_bit => onebit::bin(*op, &fa, &fb),
                _ => None,
            }
        }
        Expr::Not(a) => {
            let fa = sub(a)?;
            if !fa.is_constant() {
                return one_bit.then(|| onebit::not(&fa)).flatten();
            }
            let lit = Expr::Not(Box::new(Expr::Lit(fa.k)));
            eval(&lit, &|_| None).map(|k| Form::constant(n, k))
        }
        Expr::Shift(op, a, k) => Some(sub(a)?.shift(*op, *k)),
        Expr::Wide(lane, args) => {
            let [a0, a1, b0, b1] = args.each_ref().map(|a| sub(a).filter(Form::is_constant));
            let words = [a0?.k, a1?.k, b0?.k, b1?.k];
            Some(Form::constant(n, lane.word(words)?))
        }
    }
}

/// The form of `h op e` for an update, given the forms of `h` and of the
/// operand `e`; `None` when the update is not affine.
pub fn update(op: UpdateOp, h: &Form, e: &Form) -> Option<Form> {
    match op {
        UpdateOp::Xor => Some(h.xor(e)),
        UpdateOp::Rotl if e.is_constant() => Some(h.rotl(e.k & 31)),
        UpdateOp::Rotr if e.is_constant() => Some(h.rotl((32 - (e.k & 31)) % 32)),
        _ => None,
    }
}
