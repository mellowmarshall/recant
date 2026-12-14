//! The abstract syntax of a Recant v0 program. Each form is one core form of
//! spec/core/core.bend (`lower` writes the core term). Every node has the
//! [`Span`] of its source text: a name its token, a statement or a
//! procedure all its tokens, an expression its tokens with the parentheses
//! it is written in, the program its first to its last token.
//!
//! Equality compares spans too. Two trees that differ only in layout (a
//! program and its printed form) are compared through
//! [`Program::unspanned`], the same tree with every span empty.

use crate::span::Span;

/// A name where it occurs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Name {
    /// The text.
    pub text: String,
    /// Its token.
    pub span: Span,
}

/// A program: the store's variables (variable i is the i-th name) and the
/// procedures, `main` among them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Program {
    /// The variables, in order.
    pub vars: Vec<Name>,
    /// The procedures, in order.
    pub procs: Vec<Procedure>,
    /// From the first token to the last.
    pub span: Span,
}

/// A procedure declaration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Procedure {
    /// Its name.
    pub name: Name,
    /// Its body (one or more statements).
    pub body: Vec<Stmt>,
    /// From `procedure` to the end of the body.
    pub span: Span,
}

/// A statement.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stmt {
    /// Its form.
    pub kind: StmtKind,
    /// Its tokens.
    pub span: Span,
}

/// The form of a statement.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StmtKind {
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
    /// `x <=> m[e]`: `SExch{x, e}`; `x ^= m[e]`: `SMxor{x, e}`
    Mem {
        /// The operator.
        op: MemOp,
        /// The variable.
        x: Name,
        /// The address.
        e: Expr,
    },
    /// `park x`, `parkz x` (`z`): `SPark{z, x}`
    Park {
        /// NullZero.
        z: bool,
        /// The variable.
        x: Name,
    },
    /// `wake x`, `wakez x` (`z`): `SWake{z, x}`
    Wake {
        /// NullZero.
        z: bool,
        /// The variable.
        x: Name,
    },
    /// `burn x`: `SBurn{x}`
    Burn(Name),
    #[doc = "Read one input word into a zero variable."]
    InExch(Name),
    #[doc = "XOR 1 into a variable when no input word is left, else 0."]
    InEnd(Name),
    #[doc = "Append a variable's word to the output log."]
    OutCommit(Name),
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

/// A data-memory statement: core `SExch` or `SMxor`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MemOp {
    /// `x <=> m[e]` (PISA-T `EXCH`).
    Exch,
    /// `x ^= m[e]` (PISA-T `MXOR`).
    Xor,
}

/// An update operator: core `Op`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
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
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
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
    #[doc = "Logical left shift by a word."]
    Shl,
    #[doc = "Logical right shift by a word."]
    Shr,
    #[doc = "Arithmetic right shift by a word."]
    Sar,
    #[doc = "Unsigned quotient."]
    Div,
    #[doc = "Unsigned remainder."]
    Rem,
    #[doc = "Signed quotient."]
    SDiv,
    #[doc = "Signed remainder."]
    SRem,
}

#[doc = "A 64-bit operation on two lane pairs: quotient, remainder or the high half of the full product."]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum WideOp {
    #[doc = "Unsigned quotient."]
    Div,
    #[doc = "Unsigned remainder."]
    Rem,
    #[doc = "Signed quotient."]
    SDiv,
    #[doc = "Signed remainder."]
    SRem,
    #[doc = "High 64 bits of the unsigned 128-bit product."]
    MulHi,
    #[doc = "High 64 bits of the signed 128-bit product."]
    SMulHi,
}

#[doc = "One 32-bit lane of a 64-bit operation: the low lane, or the high lane when `hi`."]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Lane {
    #[doc = "The operation."]
    pub op: WideOp,
    #[doc = "Whether this is the high lane."]
    pub hi: bool,
}

/// A constant shift: `EShl` or `EShr`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ShiftOp {
    /// `<<`: `EShl`
    Left,
    /// `>>` (logical): `EShr`
    Right,
}

/// An expression.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Expr {
    /// Its form.
    pub kind: ExprKind,
    /// Its tokens, with the parentheses it is written in.
    pub span: Span,
}

/// The form of an expression: core `Exp`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExprKind {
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
    #[doc = "One lane of a 64-bit operation on the lane pairs `(a.lo, a.hi)` and `(b.lo, b.hi)`, in that order."]
    Wide(Lane, Box<[Expr; 4]>),
}

#[doc = "The canonical text of a core operator."]
pub trait Spelled: Sized + Copy + 'static {
    #[doc = "Every operator of the kind."]
    const ALL: &'static [Self];
    #[doc = "Its text."]
    fn spelling(&self) -> &'static str;
}

#[doc = "The logical not operator."]
pub const NOT_OP: &str = "!";

impl MemOp {
    #[doc = "Its text."]
    pub fn spelling(&self) -> &'static str {
        match self {
            Self::Exch => "<=>",
            Self::Xor => "^=",
        }
    }
}

impl Spelled for UpdateOp {
    const ALL: &'static [Self] = &[Self::Add, Self::Sub, Self::Xor, Self::Rotl, Self::Rotr];
    fn spelling(&self) -> &'static str {
        match self {
            Self::Add => "+=",
            Self::Sub => "-=",
            Self::Xor => "^=",
            Self::Rotl => "rotl=",
            Self::Rotr => "rotr=",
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
        Self::Shl,
        Self::Shr,
        Self::Sar,
        Self::Div,
        Self::Rem,
        Self::SDiv,
        Self::SRem,
    ];
    fn spelling(&self) -> &'static str {
        match self {
            Self::Add => "+",
            Self::Sub => "-",
            Self::Xor => "^",
            Self::And => "&",
            Self::Or => "|",
            Self::Eq => "==",
            Self::Lt => "<",
            Self::Mul => "*",
            Self::Shl => "<<",
            Self::Shr => ">>",
            Self::Sar => ">>$",
            Self::Div => "/",
            Self::Rem => "%",
            Self::SDiv => "/$",
            Self::SRem => "%$",
        }
    }
}

impl Spelled for ShiftOp {
    const ALL: &'static [Self] = &[Self::Left, Self::Right];
    fn spelling(&self) -> &'static str {
        match self {
            Self::Left => "<<",
            Self::Right => ">>",
        }
    }
}

impl Program {
    /// The span-free view: the same tree with every span empty, so two
    /// trees that differ only in layout are equal.
    pub fn unspanned(&self) -> Program {
        let mut p = self.clone();
        p.span = Span::default();
        p.vars.iter_mut().for_each(Name::unspan);
        for q in &mut p.procs {
            q.span = Span::default();
            q.name.unspan();
            unspan_body(&mut q.body);
        }
        p
    }
}

impl Name {
    fn unspan(&mut self) {
        self.span = Span::default();
    }
}

fn unspan_body(body: &mut [Stmt]) {
    for s in body {
        s.span = Span::default();
        match &mut s.kind {
            StmtKind::Skip => {}
            StmtKind::Update { x, e, .. } => {
                x.unspan();
                unspan_expr(e);
            }
            StmtKind::Swap(x, y) => {
                x.unspan();
                y.unspan();
            }
            StmtKind::Mem { x, e, .. } => {
                x.unspan();
                unspan_expr(e);
            }
            StmtKind::Park { x, .. }
            | StmtKind::Wake { x, .. }
            | StmtKind::Burn(x)
            | StmtKind::InExch(x)
            | StmtKind::InEnd(x)
            | StmtKind::OutCommit(x) => x.unspan(),
            StmtKind::If { c, t, f, d } => {
                unspan_expr(c);
                unspan_body(t);
                unspan_body(f);
                unspan_expr(d);
            }
            StmtKind::Call(p) | StmtKind::Uncall(p) => p.unspan(),
            StmtKind::Loop { a, b, r, c } => {
                unspan_expr(a);
                unspan_body(b);
                unspan_body(r);
                unspan_expr(c);
            }
        }
    }
}

fn unspan_expr(e: &mut Expr) {
    e.span = Span::default();
    match &mut e.kind {
        ExprKind::Lit(_) => {}
        ExprKind::Var(x) => x.unspan(),
        ExprKind::Bin(_, a, b) => {
            unspan_expr(a);
            unspan_expr(b);
        }
        ExprKind::Not(a) | ExprKind::Shift(_, a, _) => unspan_expr(a),
        ExprKind::Wide(_, args) => args.iter_mut().for_each(unspan_expr),
    }
}
