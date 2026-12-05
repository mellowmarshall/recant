//! The signed derived forms (issue #938; spec/lang/README.md, Expressions):
//! the two's-complement comparisons `<$`, `<=$`, `>$`, `>=$` and the
//! arithmetic right shift `>>$`. Core has only the unsigned `ELt` and the
//! logical `EShr`, so the reader writes each form as core operators, as it
//! writes `~e`: the tree, the check, the printer, the lowerings to core.bend
//! and R-MIR, PISA-T and the contract prover see core operators only.
//!
//! - `a <$ b` is `(a ^ 0x80000000) < (b ^ 0x80000000)`: flipping the sign
//!   bit maps the signed order onto the unsigned one. `a >$ b` is `b <$ a`,
//!   `a <=$ b` is `!(b <$ a)` and `a >=$ b` is `!(a <$ b)`. A literal
//!   operand (a number or a `const`) is biased when it is read:
//!   `x >$ 5` is `0x80000005 < (x ^ 0x80000000)`.
//! - `a >>$ k` is `((a ^ 0x80000000) >> j) - (0x80000000 >> j)` with
//!   `j = min(k, 31)`. The biased word `a ^ 0x80000000` is `a + 2^31` as an
//!   unsigned number, and `2^j` divides `2^31`, so the logical shift of it
//!   less `2^(31 - j)` is `floor(a / 2^j)`: the arithmetic shift, for every
//!   `j` from 0 (the word itself) to 31 (the sign fill). A shift by `k` ≥ 31
//!   is the sign fill, as `>>` by `k` ≥ 32 gives 0.

use recant_ast::ast::{BinOp, Expr, ExprKind, ShiftOp};
use recant_ast::contracts::Term;
use recant_ast::span::Span;

/// The sign bit: the bias of the signed forms.
const SIGN_BIT: u32 = 0x8000_0000;

/// The largest arithmetic shift that is not the sign fill of a larger one.
const LAST_SHIFT: u32 = 31;

/// A signed comparison.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Signed {
    /// `<$`
    Less,
    /// `<=$`
    LessEqual,
    /// `>$`
    Greater,
    /// `>=$`
    GreaterEqual,
}

impl Signed {
    /// Surface operator spelling for diagnostics.
    pub(crate) const fn symbol(self) -> &'static str {
        match self {
            Signed::Less => "<$",
            Signed::LessEqual => "<=$",
            Signed::Greater => ">$",
            Signed::GreaterEqual => ">=$",
        }
    }
}

/// Where a derived form is written: its operator token (the place of the
/// literals it adds) and its whole text (the place of the operators).
#[derive(Clone, Copy, Debug)]
pub(crate) struct At {
    /// The operator token.
    pub(crate) op: Span,
    /// The whole form.
    pub(crate) whole: Span,
}

/// A tree of core operators: an expression of a statement, or a term of a
/// contract.
pub(crate) trait Core: Sized {
    /// Its value, if it is a literal.
    fn value(&self) -> Option<u32>;
    /// A literal.
    fn lit(v: u32, at: At) -> Self;
    /// `a op b`.
    fn bin(op: BinOp, a: Self, b: Self, at: At) -> Self;
    /// `!a`.
    fn not(a: Self, at: At) -> Self;
    /// `a >> k`, logical.
    fn shr(a: Self, k: u32, at: At) -> Self;
    /// Whether its value is always 0 or 1: a literal 0 or 1, a `!`, `==`
    /// or `<`, or a `&` or `|` of two such words.
    fn is_bool(&self) -> bool;
    /// `Ok(a)` for `!a` with `a` itself 0 or 1 (so `!` of it is `a`),
    /// else the word back.
    fn unnot(self) -> Result<Self, Self>;
}

impl Core for Expr {
    fn value(&self) -> Option<u32> {
        match self.kind {
            ExprKind::Lit(v) => Some(v),
            _ => None,
        }
    }
    fn lit(v: u32, at: At) -> Self {
        Expr {
            kind: ExprKind::Lit(v),
            span: at.op,
        }
    }
    fn bin(op: BinOp, a: Self, b: Self, at: At) -> Self {
        let kind = ExprKind::Bin(op, Box::new(a), Box::new(b));
        Expr {
            kind,
            span: at.whole,
        }
    }
    fn not(a: Self, at: At) -> Self {
        Expr {
            kind: ExprKind::Not(Box::new(a)),
            span: at.whole,
        }
    }
    fn shr(a: Self, k: u32, at: At) -> Self {
        let kind = ExprKind::Shift(ShiftOp::Right, Box::new(a), k);
        Expr {
            kind,
            span: at.whole,
        }
    }
    fn is_bool(&self) -> bool {
        match &self.kind {
            ExprKind::Lit(v) => *v <= 1,
            ExprKind::Not(_) | ExprKind::Bin(BinOp::Eq | BinOp::Lt, ..) => true,
            ExprKind::Bin(BinOp::And | BinOp::Or, a, b) => a.is_bool() && b.is_bool(),
            _ => false,
        }
    }
    fn unnot(self) -> Result<Self, Self> {
        match self.kind {
            ExprKind::Not(a) if a.is_bool() => Ok(*a),
            kind => Err(Expr { kind, ..self }),
        }
    }
}

impl Core for Term {
    fn value(&self) -> Option<u32> {
        match self {
            Term::Lit(v) => Some(*v),
            _ => None,
        }
    }
    fn lit(v: u32, _: At) -> Self {
        Term::Lit(v)
    }
    fn bin(op: BinOp, a: Self, b: Self, _: At) -> Self {
        Term::Bin(op, Box::new(a), Box::new(b))
    }
    fn not(a: Self, _: At) -> Self {
        Term::Not(Box::new(a))
    }
    fn shr(a: Self, k: u32, _: At) -> Self {
        Term::Shift(ShiftOp::Right, Box::new(a), k)
    }
    fn is_bool(&self) -> bool {
        match self {
            Term::Lit(v) => *v <= 1,
            Term::Not(_) | Term::Bin(BinOp::Eq | BinOp::Lt, ..) => true,
            Term::Bin(BinOp::And | BinOp::Or, a, b) => a.is_bool() && b.is_bool(),
            _ => false,
        }
    }
    fn unnot(self) -> Result<Self, Self> {
        match self {
            Term::Not(a) if a.is_bool() => Ok(*a),
            t => Err(t),
        }
    }
}

/// `w ^ 0x80000000`: the signed word as an unsigned one in the same order
/// (the biased value itself for a literal `w`).
fn biased<W: Core>(w: W, at: At) -> W {
    match w.value() {
        Some(v) => W::lit(v ^ SIGN_BIT, at),
        None => W::bin(BinOp::Xor, w, W::lit(SIGN_BIT, at), at),
    }
}

/// The core form of the signed comparison `a op b`.
pub(crate) fn compare<W: Core>(op: Signed, a: W, b: W, at: At) -> W {
    let less = |x, y| W::bin(BinOp::Lt, biased(x, at), biased(y, at), at);
    match op {
        Signed::Less => less(a, b),
        Signed::Greater => less(b, a),
        Signed::LessEqual => W::not(less(b, a), at),
        Signed::GreaterEqual => W::not(less(a, b), at),
    }
}

/// The core form of `a >>$ k`.
pub(crate) fn shift_right<W: Core>(a: W, k: u32, at: At) -> W {
    let j = k.min(LAST_SHIFT);
    let shifted = W::shr(biased(a, at), j, at);
    W::bin(BinOp::Sub, shifted, W::lit(SIGN_BIT >> j, at), at)
}
