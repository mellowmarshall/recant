//! R-MIR's words in QF_BV: expressions and the update operators on 32-bit
//! bit-vectors, read from the operators' definitions in the R-MIR
//! documentation (core.bend `eval` and `apply`), not from the
//! interpreter's code.
//!
//! A product with a factor that is 0 or 1 (a compare, a logical not, or a
//! word known to hold one: `0 ^ flag`, or a join of two) is encoded as a
//! choice, `ite(factor = 1, other, 0)`: the same word, without a multiplier
//! for the solver to bit-blast. The lifter builds `select` and the
//! variable shifts from such products.

use crate::rmir::EncodeError;
use crate::smtlib::{app, eq, ite, lit, mul, not};
use recant_mir::ir::{BinOp, Expr, ShiftOp, UpdateOp, Value};
use std::collections::HashMap;

/// The words a block's expressions read.
pub(crate) struct Words<'r> {
    /// The procedure, for errors.
    pub(crate) proc: &'r str,
    /// The live values' words.
    pub(crate) env: &'r HashMap<Value, String>,
    /// The words known to be 0 or 1, each with the `Bool` that it is 1.
    pub(crate) flags: &'r HashMap<String, String>,
}

impl Words<'_> {
    /// The word of live value `v`.
    pub(crate) fn read(&self, v: Value) -> Result<String, EncodeError> {
        self.env
            .get(&v)
            .cloned()
            .ok_or_else(|| EncodeError::Malformed {
                proc: self.proc.to_string(),
                msg: format!("%{} is not live", v.0),
            })
    }

    /// The word of an expression.
    pub(crate) fn expr(&self, x: &Expr) -> Result<String, EncodeError> {
        Ok(match x {
            Expr::Lit(v) => lit(32, u64::from(*v)),
            Expr::Val(v) => self.read(*v)?,
            Expr::Bin(op, xa, xb) => {
                let (a, b) = (self.expr(xa)?, self.expr(xb)?);
                match op {
                    BinOp::Add => app("bvadd", &[&a, &b]),
                    BinOp::Sub => app("bvsub", &[&a, &b]),
                    BinOp::Xor => app("bvxor", &[&a, &b]),
                    BinOp::And => app("bvand", &[&a, &b]),
                    BinOp::Or => app("bvor", &[&a, &b]),
                    BinOp::Mul => match (self.flag(xa)?, self.flag(xb)?) {
                        (Some(c), _) => ite(&c, &b, &lit(32, 0)),
                        (_, Some(c)) => ite(&c, &a, &lit(32, 0)),
                        _ => mul(32, &a, &b),
                    },
                    BinOp::Eq => b2w(&eq(&a, &b)),
                    BinOp::Lt => b2w(&app("bvult", &[&a, &b])),
                }
            }
            Expr::Not(a) => b2w(&eq(&self.expr(a)?, &lit(32, 0))),
            Expr::Shift(op, a, k) => {
                let a = self.expr(a)?;
                match (*k >= 32, op) {
                    (true, _) => lit(32, 0),
                    (false, ShiftOp::Left) => app("bvshl", &[&a, &lit(32, u64::from(*k))]),
                    (false, ShiftOp::Right) => app("bvlshr", &[&a, &lit(32, u64::from(*k))]),
                }
            }
        })
    }

    /// When `x` is 0 or 1: the `Bool` that it is 1.
    pub(crate) fn flag(&self, x: &Expr) -> Result<Option<String>, EncodeError> {
        Ok(match x {
            Expr::Bin(BinOp::Eq, a, b) => Some(eq(&self.expr(a)?, &self.expr(b)?)),
            Expr::Bin(BinOp::Lt, a, b) => Some(app("bvult", &[&self.expr(a)?, &self.expr(b)?])),
            Expr::Not(a) => Some(eq(&self.expr(a)?, &lit(32, 0))),
            Expr::Val(v) => self.flags.get(&self.read(*v)?).cloned(),
            _ => None,
        })
    }
}

/// `w != 0` (a word is true when it is not zero).
pub(crate) fn truth(w: &str) -> String {
    not(&eq(w, &lit(32, 0)))
}

/// 1 when `b`, else 0.
fn b2w(b: &str) -> String {
    ite(b, &lit(32, 1), &lit(32, 0))
}

/// `h op k`: the rotations turn `h` by the low five bits of `k`.
pub(crate) fn update(op: UpdateOp, h: &str, k: &str) -> String {
    let n = app("bvand", &[k, &lit(32, 31)]);
    let back = app("bvsub", &[&lit(32, 32), &n]);
    match op {
        UpdateOp::Add => app("bvadd", &[h, k]),
        UpdateOp::Sub => app("bvsub", &[h, k]),
        UpdateOp::Xor => app("bvxor", &[h, k]),
        UpdateOp::Rotl => app(
            "bvor",
            &[&app("bvshl", &[h, &n]), &app("bvlshr", &[h, &back])],
        ),
        UpdateOp::Rotr => app(
            "bvor",
            &[&app("bvlshr", &[h, &n]), &app("bvshl", &[h, &back])],
        ),
    }
}
