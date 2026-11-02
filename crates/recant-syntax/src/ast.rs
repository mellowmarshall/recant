//! The abstract syntax of a Recant v0 program. Each form is one core form of
//! spec/core/core.bend (`lower` writes the core term); positions are kept
//! for diagnostics and take no part in equality.

use crate::diag::Pos;
use crate::grammar::Rule;

/// A source position that every other `Loc` equals, so two trees that
/// differ only in layout are equal.
#[derive(Clone, Copy, Debug)]
pub struct Loc(pub Pos);

impl PartialEq for Loc {
    fn eq(&self, _: &Loc) -> bool {
        true
    }
}

impl Eq for Loc {}

/// A name where it occurs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Name {
    /// The text.
    pub text: String,
    /// Where it occurs.
    pub at: Loc,
}

/// A program: the store's variables (variable i is the i-th name) and the
/// procedures, `main` among them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Program {
    /// The variables, in order.
    pub vars: Vec<Name>,
    /// The procedures, in order.
    pub procs: Vec<Procedure>,
}

/// A procedure declaration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Procedure {
    /// Its name.
    pub name: Name,
    /// Its body (one or more statements).
    pub body: Vec<Stmt>,
}

/// A statement.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stmt {
    /// `skip`: `SSkip{}`
    Skip,
    /// `x op= e`: `SUpd{op, x, e}`
    Update {
        /// The operator.
        op: UpdateOp,
        /// The variable updated.
        x: Name,
        /// The expression.
        e: Expr,
    },
    /// `x <=> y`: `swap(x, y)`
    Swap(Name, Name),
    /// `if c then t else f fi d`: `SIf{c, t, f, d}`
    If {
        /// The entry condition.
        c: Expr,
        /// The then-branch.
        t: Vec<Stmt>,
        /// The else-branch.
        f: Vec<Stmt>,
        /// The exit assertion.
        d: Expr,
    },
    /// `call p`: `SCall{p}`
    Call(Name),
    /// `uncall p`: `SUncall{p}`
    Uncall(Name),
    /// `from a do b loop r until c`: `SLoop{a, b, r, c}`
    Loop {
        /// The entry assertion.
        a: Expr,
        /// The body.
        b: Vec<Stmt>,
        /// The return body.
        r: Vec<Stmt>,
        /// The exit condition.
        c: Expr,
    },
}

/// An update operator: core `Op`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdateOp {
    /// `+=`: `OAdd`
    Add,
    /// `-=`: `OSub`
    Sub,
    /// `^=`: `OXor`
    Xor,
    /// `rotl=`: `ORotl`
    Rotl,
    /// `rotr=`: `ORotr`
    Rotr,
}

/// A binary operator: one core `Exp` constructor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinOp {
    /// `+`: `EAdd`
    Add,
    /// `-`: `ESub`
    Sub,
    /// `^`: `EXor`
    Xor,
    /// `&`: `EAnd`
    And,
    /// `|`: `EOr`
    Or,
    /// `==`: `EEq`
    Eq,
    /// `<` (unsigned): `ELt`
    Lt,
    /// `*` (low 32 bits): `EMul`
    Mul,
}

/// A constant shift: `EShl` or `EShr`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShiftOp {
    /// `<<`: `EShl`
    Left,
    /// `>>` (logical): `EShr`
    Right,
}

/// An expression: core `Exp`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Expr {
    /// A 32-bit literal: `ELit{lit(v)}`
    Lit(u32),
    /// A variable: `EVar{x}`
    Var(Name),
    /// `a op b`
    Bin(BinOp, Box<Expr>, Box<Expr>),
    /// `!a`: `ENot{a}`
    Not(Box<Expr>),
    /// `a << k`, `a >> k`: `EShl{a, k}`, `EShr{a, k}`
    Shift(ShiftOp, Box<Expr>, u32),
}

/// The grammar production of each operator, the one place the AST and the
/// grammar meet: the parser maps a production to its operator and the
/// printer writes the production's terminal.
pub trait Spelled: Sized + Copy + 'static {
    /// Every operator of the kind.
    const ALL: &'static [Self];
    /// The production whose terminal spells it.
    fn rule(self) -> Rule;
    /// The operator a production spells.
    fn from_rule(r: Rule) -> Option<Self> {
        Self::ALL.iter().copied().find(|o| o.rule() == r)
    }
    /// Its text.
    fn text(self) -> &'static str {
        self.rule().terminal().unwrap_or_default()
    }
}

impl Spelled for UpdateOp {
    const ALL: &'static [Self] = &[Self::Add, Self::Sub, Self::Xor, Self::Rotl, Self::Rotr];
    fn rule(self) -> Rule {
        match self {
            Self::Add => Rule::AddAssign,
            Self::Sub => Rule::SubtractAssign,
            Self::Xor => Rule::XorAssign,
            Self::Rotl => Rule::RotateLeftAssign,
            Self::Rotr => Rule::RotateRightAssign,
        }
    }
}

impl Spelled for BinOp {
    const ALL: &'static [Self] = &[
        Self::Add,
        Self::Sub,
        Self::Xor,
        Self::And,
        Self::Or,
        Self::Eq,
        Self::Lt,
        Self::Mul,
    ];
    fn rule(self) -> Rule {
        match self {
            Self::Add => Rule::Plus,
            Self::Sub => Rule::Minus,
            Self::Xor => Rule::Xor,
            Self::And => Rule::And,
            Self::Or => Rule::Or,
            Self::Eq => Rule::Equal,
            Self::Lt => Rule::Less,
            Self::Mul => Rule::Times,
        }
    }
}

impl Spelled for ShiftOp {
    const ALL: &'static [Self] = &[Self::Left, Self::Right];
    fn rule(self) -> Rule {
        match self {
            Self::Left => Rule::ShiftLeft,
            Self::Right => Rule::ShiftRight,
        }
    }
}
