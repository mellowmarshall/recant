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
use crate::smtlib::{Script, Sort, app, eq, ite, lit, mul, not};
use recant_mir::ir::{BinOp, Expr, Instr, ShiftOp, UpdateOp, Value};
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

/// What a script knows of its words: the ones known to be 0 or 1, and the
/// steps that undo a defined word.
#[derive(Default)]
pub(crate) struct Known {
    /// The words known to be 0 or 1, each with the `Bool` that it is 1.
    pub(crate) flags: HashMap<String, String>,
    /// `(op, w, k)` (`op` by [`tag`]) to `h` when `w` was defined as
    /// `h op' k` and `op` is [`undoing`] `op'`: `w op k` is `h` itself.
    undo: HashMap<(char, String, String), String>,
}

impl Known {
    /// The word `h op k`: the word before, when `op` undoes the update
    /// that defined `h` with the same operand term `k`; else a new word
    /// defined in `s`, kept so that the update undoing it folds back.
    pub(crate) fn update(&mut self, s: &mut Script, op: UpdateOp, h: &str, k: &str) -> String {
        if let Some(before) = self.undo.get(&(tag(op), h.to_string(), k.to_string())) {
            return before.clone();
        }
        let w = s.define("w", Sort::Bv(32), &update(op, h, k));
        self.undo
            .insert((tag(undoing(op)), w.clone(), k.to_string()), h.to_string());
        w
    }
}

/// Run an update or a swap on the live values `env` of procedure `proc`:
/// the values it consumes leave `env`, the ones it defines enter it (an
/// update's word is defined in `s`). An update that undoes the one that
/// defined its source word (`+` and `-`, `^` and `^`, `rotl` and `rotr`,
/// with the same operand term) gives back the word before it: these are
/// identities of 32-bit words, so the terms keep their meaning, and the
/// inverse of a block folds back to the words it started from. A call is
/// not run here; it is `Malformed`.
pub(crate) fn step(
    s: &mut Script,
    known: &mut Known,
    proc: &str,
    env: &mut HashMap<Value, String>,
    i: &Instr,
) -> Result<(), EncodeError> {
    let read = |env: &HashMap<Value, String>, flags: &HashMap<String, String>, x: &Expr| {
        let words = Words { proc, env, flags };
        Ok::<_, EncodeError>((words.expr(x)?, words.flag(x)?))
    };
    match i {
        Instr::Update { op, dst, src, e: x } => {
            let (k, kflag) = read(env, &known.flags, x)?;
            let (h, _) = read(env, &known.flags, &Expr::Val(*src))?;
            env.remove(src);
            let folds = known.undo.contains_key(&(tag(*op), h.clone(), k.clone()));
            let w = known.update(s, *op, &h, &k);
            // 0 ^ (a 0-or-1 word) is that word
            if let (false, UpdateOp::Xor, Some(f)) = (folds, op, kflag)
                && h == lit(32, 0)
            {
                known.flags.insert(w.clone(), f);
            }
            env.insert(*dst, w);
        }
        Instr::Swap { dst, src } => {
            let (a, _) = read(env, &known.flags, &Expr::Val(src.0))?;
            let (b, _) = read(env, &known.flags, &Expr::Val(src.1))?;
            env.remove(&src.0);
            env.remove(&src.1);
            env.insert(dst.0, b);
            env.insert(dst.1, a);
        }
        Instr::Call { .. } | Instr::Mem { .. } | Instr::Flag { .. } => {
            return Err(EncodeError::Malformed {
                proc: proc.to_string(),
                msg: format!(
                    "`{}` is not an update or a swap",
                    recant_mir::print::instr_word(i)
                ),
            });
        }
    }
    Ok(())
}

/// The update that gives back `h` after `h op k`, for every word `h` and
/// operand `k`: the identities of 32-bit words the encoding folds. This is
/// the encoding's own table, not the inverter's (`recant_mir::invert::op`),
/// so a wrong inverter cannot make its own certificate fold; the `folds`
/// test proves each identity with Z3.
pub(crate) fn undoing(op: UpdateOp) -> UpdateOp {
    match op {
        UpdateOp::Add => UpdateOp::Sub,
        UpdateOp::Sub => UpdateOp::Add,
        UpdateOp::Xor => UpdateOp::Xor,
        UpdateOp::Rotl => UpdateOp::Rotr,
        UpdateOp::Rotr => UpdateOp::Rotl,
    }
}

/// A key for an update operator (`UpdateOp` has no hash).
fn tag(op: UpdateOp) -> char {
    match op {
        UpdateOp::Add => '+',
        UpdateOp::Sub => '-',
        UpdateOp::Xor => '^',
        UpdateOp::Rotl => 'l',
        UpdateOp::Rotr => 'r',
    }
}
