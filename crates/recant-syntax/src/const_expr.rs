//! Compile-time `const` expressions (issue #1054; spec/lang/README.md,
//! Derived forms): `const NAME = e` folds `e` to one 32-bit word when the
//! program is read. `e` is built from numbers, earlier `const` words,
//! parentheses and every expression operator, each with the meaning
//! core.bend's `eval` gives it on words (modulo 2^32; `!`, the comparisons,
//! `&&` and `||` give 0 or 1; a shift by `k` ≥ 32 gives 0, `>>$` by `k` ≥ 31
//! the sign fill); a derived operator folds to the value of its core form.
//! Any other name, a struct field `s.f`, `old(x)`, `m[e]` or `a[e]` is
//! `R-WF-017` (`invalid-const`).
//!
//! The expression is read before the declarations are resolved
//! ([`crate::structs::build_decls`] folds it in declaration order), so a
//! name stays a name until then.

use crate::ast::{BinOp, Name, ShiftOp, Spelled};
use crate::derived_ops::Derived;
use crate::diag::{Code, Diagnostic};
use crate::engine::{Cst, MAX_DEPTH};
use crate::grammar::Rule;
use crate::read::{Reader, leaf, too_deep};
use crate::span::Span;
use crate::structs::{self, ConstWord};
use std::collections::{HashMap, HashSet};

/// A `const` expression as written, its operators by their productions.
#[derive(Clone, Debug)]
pub(crate) enum ConstExpr {
    /// A number.
    Lit(u32),
    /// A name, which must be an earlier `const`.
    Name(Name),
    /// A form that is no constant, and what it is.
    NotConst(Span, String),
    /// A prefix operator: `!`, `~` or `-`.
    Unary(Rule, Box<ConstExpr>),
    /// A binary operator of two words.
    Bin(Rule, Box<ConstExpr>, Box<ConstExpr>),
    /// A shift by a constant amount: `<<`, `>>` or `>>$`.
    Shift(Rule, Box<ConstExpr>, ConstWord),
}

/// The production of an operator node, if `n` is one.
fn op_rule(n: &Cst) -> Option<Rule> {
    let r = leaf(n).rule;
    let known = BinOp::from_rule(r).is_some()
        || ShiftOp::from_rule(r).is_some()
        || Derived::from_rule(r).is_some()
        || matches!(r, Rule::Not | Rule::Complement);
    known.then_some(r)
}

fn bit(b: bool) -> u32 {
    u32::from(b)
}

/// The word of the prefix operator `op` on `a`.
fn unary(op: Rule, a: u32) -> Option<u32> {
    Some(match op {
        Rule::Not => bit(a == 0),
        Rule::Complement => !a,
        Rule::Minus => a.wrapping_neg(),
        _ => return None,
    })
}

/// The word of the binary operator `op` on `a` and `b`.
fn binary(op: Rule, a: u32, b: u32) -> Option<u32> {
    let (sa, sb) = (a as i32, b as i32);
    Some(match op {
        Rule::Plus => a.wrapping_add(b),
        Rule::Minus => a.wrapping_sub(b),
        Rule::Times => a.wrapping_mul(b),
        Rule::Xor => a ^ b,
        Rule::And => a & b,
        Rule::Or => a | b,
        Rule::Equal => bit(a == b),
        Rule::NotEqual => bit(a != b),
        Rule::Less => bit(a < b),
        Rule::LessEqual => bit(a <= b),
        Rule::Greater => bit(a > b),
        Rule::GreaterEqual => bit(a >= b),
        Rule::SignedLess => bit(sa < sb),
        Rule::SignedLessEqual => bit(sa <= sb),
        Rule::SignedGreater => bit(sa > sb),
        Rule::SignedGreaterEqual => bit(sa >= sb),
        Rule::LogicalOr => bit(a != 0 || b != 0),
        Rule::LogicalAnd => bit(a != 0 && b != 0),
        _ => return None,
    })
}

/// The word of the shift `op` of `a` by `k`.
fn shift(op: Rule, a: u32, k: u32) -> Option<u32> {
    Some(match op {
        Rule::ShiftLeft => a.checked_shl(k).unwrap_or(0),
        Rule::ShiftRight => a.checked_shr(k).unwrap_or(0),
        Rule::ArithmeticShiftRight => ((a as i32) >> k.min(31)) as u32,
        _ => return None,
    })
}

impl ConstExpr {
    /// The word of the expression against the `const`s declared so far,
    /// or `None` with every name and form that is no constant diagnosed
    /// (a name whose own `const` failed, in `bad`, is not diagnosed again).
    pub(crate) fn eval(
        &self,
        consts: &HashMap<String, u32>,
        bad: &HashSet<String>,
        errors: &mut Vec<Diagnostic>,
    ) -> Option<u32> {
        match self {
            Self::Lit(v) => Some(*v),
            Self::Name(name) => {
                structs::resolve_const(&ConstWord::Ident(name.clone()), consts, bad, errors)
            }
            Self::NotConst(span, what) => {
                let m = format!(
                    "{what}, not a constant: a `const` expression reads only numbers, earlier `const` words and operators"
                );
                errors.push(Diagnostic::new(Code::InvalidConst, *span, m));
                None
            }
            Self::Unary(op, a) => unary(*op, a.eval(consts, bad, errors)?),
            Self::Bin(op, a, b) => {
                let (a, b) = (a.eval(consts, bad, errors), b.eval(consts, bad, errors));
                binary(*op, a?, b?)
            }
            Self::Shift(op, a, k) => {
                let a = a.eval(consts, bad, errors);
                let k = structs::resolve_const(k, consts, bad, errors);
                shift(*op, a?, k?)
            }
        }
    }
}

impl Reader<'_> {
    /// The `const` expression of the expression production `n`.
    pub(crate) fn const_expr(&self, n: &Cst) -> Result<ConstExpr, Diagnostic> {
        self.const_depth(n).map(|(e, _)| e)
    }

    /// The `const` expression of `n` and the depth of its tree (a long
    /// flat chain is refused at [`MAX_DEPTH`], as in [`Reader::expr`]).
    fn const_depth(&self, n: &Cst) -> Result<(ConstExpr, usize), Diagnostic> {
        let not_const = |what: String| Ok((ConstExpr::NotConst(self.span(n), what), 1));
        match n.rule {
            Rule::Number => return Ok((ConstExpr::Lit(self.number(n)?), 1)),
            Rule::Place => {
                let mut segs = self.place(n)?;
                if segs.len() == 1 {
                    return Ok((ConstExpr::Name(segs.remove(0)), 1));
                }
                let path = segs
                    .iter()
                    .map(|s| s.text.as_str())
                    .collect::<Vec<_>>()
                    .join(".");
                return not_const(format!("`{path}` is a struct field"));
            }
            Rule::OldValue => return not_const("`old` reads an entry state".into()),
            Rule::MemoryRead => return not_const("`m[e]` reads the data memory".into()),
            Rule::ArrayRead => return not_const("`a[e]` reads an array element".into()),
            Rule::DeclassifyValue => {
                return not_const("`declassify` releases a secret when the program runs".into());
            }
            _ => {}
        }
        let parts: Vec<&Cst> = (n.kids.iter())
            .filter(|k| op_rule(k).is_some() || k.rule.terminal().is_none())
            .collect();
        let Some((first, rest)) = parts.split_first() else {
            return Err(self.odd(n));
        };
        if let (Some(op), [a]) = (op_rule(first), rest) {
            let (a, d) = self.const_depth(a)?;
            return Ok((ConstExpr::Unary(op, Box::new(a)), d + 1));
        }
        let (mut acc, mut depth) = self.const_depth(first)?;
        for pair in rest.chunks(2) {
            let ([o, rhs], Some(op)) = (pair, pair.first().and_then(|o| op_rule(o))) else {
                return Err(self.odd(n));
            };
            acc = match op {
                Rule::ShiftLeft | Rule::ShiftRight | Rule::ArithmeticShiftRight => {
                    ConstExpr::Shift(op, Box::new(acc), self.const_word(rhs)?)
                }
                _ => {
                    let (r, d) = self.const_depth(rhs)?;
                    depth = depth.max(d);
                    ConstExpr::Bin(op, Box::new(acc), Box::new(r))
                }
            };
            depth += 1;
            if depth > MAX_DEPTH {
                return Err(too_deep(self.span(o), false));
            }
        }
        Ok((acc, depth))
    }
}
