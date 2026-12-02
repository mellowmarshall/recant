//! The derived expression operators (issues #938 and #1054;
//! spec/lang/README.md, Expressions): every operator of an expression
//! production that core.bend's `Exp` does not have, written as core
//! operators when it is read, in a statement and in a contract clause
//! alike. The tree, the check, the printer, the lowerings to core.bend and
//! R-MIR, PISA-T and the contract prover see core operators only.
//!
//! - The unsigned comparisons: `a != b` is `!(a == b)`, `a > b` is
//!   `b < a`, `a <= b` is `!(b < a)` and `a >= b` is `!(a < b)`.
//! - The signed comparisons and `>>$` ([`crate::signed`]).
//! - The logical connectives, pure words with no control flow (both
//!   operands are always evaluated): `a || b` is `!!(a | b)` and
//!   `a && b` is `!(!a | !b)`, each exactly 0 or 1 for any words. When both
//!   operands are already 0 or 1 (a comparison, a `!`, a literal 0 or 1)
//!   they are `a | b` and `a & b`, the words a program would write by hand;
//!   when one is, the other is made 0 or 1 by `!!`.
//! - The negation `-e`: `0 - e`, the two's-complement negation modulo
//!   2^32; a literal `e` folds to its negation (`-1` is `0xFFFFFFFF`).

use crate::ast::BinOp;
use crate::grammar::Rule;
use crate::signed::{self, At, Core, Signed};

/// An unsigned comparison that core does not have.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Unsigned {
    /// `!=`
    NotEqual,
    /// `>`
    Greater,
    /// `<=`
    LessEqual,
    /// `>=`
    GreaterEqual,
}

/// A logical connective.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Logic {
    /// `||`
    Or,
    /// `&&`
    And,
}

/// A derived operator whose right side is an expression.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Binary {
    /// A signed comparison.
    Signed(Signed),
    /// An unsigned comparison.
    Unsigned(Unsigned),
    /// A logical connective.
    Logic(Logic),
}

/// A derived operator of an expression production.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Derived {
    /// An operator of two words.
    Binary(Binary),
    /// `>>$`, whose right side is a constant ([`signed::shift_right`]).
    ShiftRight,
}

impl Derived {
    /// The derived operator a production spells.
    pub(crate) fn from_rule(r: Rule) -> Option<Self> {
        let b = match r {
            Rule::ArithmeticShiftRight => return Some(Self::ShiftRight),
            Rule::SignedLess => Binary::Signed(Signed::Less),
            Rule::SignedLessEqual => Binary::Signed(Signed::LessEqual),
            Rule::SignedGreater => Binary::Signed(Signed::Greater),
            Rule::SignedGreaterEqual => Binary::Signed(Signed::GreaterEqual),
            Rule::NotEqual => Binary::Unsigned(Unsigned::NotEqual),
            Rule::Greater => Binary::Unsigned(Unsigned::Greater),
            Rule::LessEqual => Binary::Unsigned(Unsigned::LessEqual),
            Rule::GreaterEqual => Binary::Unsigned(Unsigned::GreaterEqual),
            Rule::LogicalOr => Binary::Logic(Logic::Or),
            Rule::LogicalAnd => Binary::Logic(Logic::And),
            _ => return None,
        };
        Some(Self::Binary(b))
    }

    /// The most operator levels its core form nests, past those of its
    /// operands.
    pub(crate) fn depth(self) -> usize {
        match self {
            Self::Binary(Binary::Unsigned(Unsigned::Greater)) => 1,
            Self::Binary(Binary::Unsigned(_) | Binary::Signed(Signed::Less | Signed::Greater)) => 2,
            Self::Binary(Binary::Signed(_) | Binary::Logic(_)) | Self::ShiftRight => 3,
        }
    }
}

impl Binary {
    /// The core form of `a op b`.
    pub(crate) fn apply<W: Core>(self, a: W, b: W, at: At) -> W {
        match self {
            Self::Signed(c) => signed::compare(c, a, b, at),
            Self::Unsigned(c) => unsigned(c, a, b, at),
            Self::Logic(c) => logic(c, a, b, at),
        }
    }
}

/// The core form of the unsigned comparison `a op b`.
fn unsigned<W: Core>(op: Unsigned, a: W, b: W, at: At) -> W {
    let lt = |x, y| W::bin(BinOp::Lt, x, y, at);
    match op {
        Unsigned::NotEqual => W::not(W::bin(BinOp::Eq, a, b, at), at),
        Unsigned::Greater => lt(b, a),
        Unsigned::LessEqual => W::not(lt(b, a), at),
        Unsigned::GreaterEqual => W::not(lt(a, b), at),
    }
}

/// `!w`: a literal folded, and `!!a` of a word `a` that is 0 or 1 as `a`.
fn not<W: Core>(w: W, at: At) -> W {
    if let Some(v) = w.value() {
        return W::lit(u32::from(v == 0), at);
    }
    match w.unnot() {
        Ok(a) => a,
        Err(w) => W::not(w, at),
    }
}

/// `w` as 0 or 1: itself when it is, else `!!w`.
fn truth<W: Core>(w: W, at: At) -> W {
    match w.is_bool() {
        true => w,
        false => W::not(W::not(w, at), at),
    }
}

/// The core form of the logical connective `a op b`.
fn logic<W: Core>(op: Logic, a: W, b: W, at: At) -> W {
    let word = match op {
        Logic::Or => BinOp::Or,
        Logic::And => BinOp::And,
    };
    if let (Some(x), Some(y)) = (a.value(), b.value()) {
        let (x, y) = (x != 0, y != 0);
        let v = match op {
            Logic::Or => x || y,
            Logic::And => x && y,
        };
        return W::lit(u32::from(v), at);
    }
    match (a.is_bool(), b.is_bool()) {
        // both 0 or 1 already: the bitwise operator is the logical one
        (true, true) => W::bin(word, a, b, at),
        // one is: the other made 0 or 1
        (true, false) | (false, true) => W::bin(word, truth(a, at), truth(b, at), at),
        // neither is: `a | b` is zero iff both are zero, so `||` needs only `!!`;
        // `&&` uses De Morgan `!(!a | !b)`.
        (false, false) => match op {
            Logic::Or => not(not(W::bin(BinOp::Or, a, b, at), at), at),
            Logic::And => not(W::bin(BinOp::Or, not(a, at), not(b, at), at), at),
        },
    }
}

/// The core form of `-a`: `0 - a`, a literal folded.
pub(crate) fn negate<W: Core>(a: W, at: At) -> W {
    match a.value() {
        Some(v) => W::lit(v.wrapping_neg(), at),
        None => W::bin(BinOp::Sub, W::lit(0, at), a, at),
    }
}
