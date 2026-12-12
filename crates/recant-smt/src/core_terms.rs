//! A reader of the core terms that `recant_ast::lower` writes
//! ([`CoreTerms`]: core.bend's own syntax), for the `lower` certificates.
//! It shares no code with recant-mir: the terms are read from their text,
//! and each form means what spec/core/core.bend says.
//!
//! - **Derived forms.** A call of a core.bend definition that gives a
//!   `Stmt` (the lowering writes `swap(x, y)`) is read from that
//!   definition's body in core.bend, with its `Nat` parameters bound; the
//!   expansion is written once, in core.bend.
//! - **Forms.** Each `SIf` and `SLoop` gets its number in its procedure:
//!   the `k`-th one in the order the term writes them (a form before the
//!   forms inside it), the order in which `recant_mir::lower` numbers them.
//!   [`inv`] keeps each form's number and marks it inverted.
//! - **Checks.** [`read`] refuses a term that is not well formed (core.bend
//!   `wf` and `wf_procs`), so no run of it stops with `SCheck` (core law
//!   `no_check_stop`).

use crate::core_terms_read::Reader;
use crate::core_terms_wf::wf;
use recant_ast::lower::CoreTerms;
use std::collections::HashMap;
use std::fmt;

/// An update operator (core.bend `Op`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    /// `OAdd`
    Add,
    /// `OSub`
    Sub,
    /// `OXor`
    Xor,
    /// `ORotl`
    Rotl,
    /// `ORotr`
    Rotr,
}

impl Op {
    /// The operator that undoes this one (core.bend `op_inv`).
    pub fn inv(self) -> Op {
        match self {
            Op::Add => Op::Sub,
            Op::Sub => Op::Add,
            Op::Xor => Op::Xor,
            Op::Rotl => Op::Rotr,
            Op::Rotr => Op::Rotl,
        }
    }
}

/// A binary expression constructor (core.bend `Exp`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bin {
    /// `EAdd`
    Add,
    /// `ESub`
    Sub,
    /// `EXor`
    Xor,
    /// `EAnd`
    And,
    /// `EOr`
    Or,
    /// `EEq`
    Eq,
    /// `ELt`
    Lt,
    /// `EMul`
    Mul,
    #[doc = "`EShlw`"]
    Shl,
    #[doc = "`EShrw`"]
    Shr,
    #[doc = "`ESarw`"]
    Sar,
}

/// An expression (core.bend `Exp`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Exp {
    /// `ELit{lit(v)}`
    Lit(u32),
    /// `EVar{x}`
    Var(usize),
    /// A binary constructor.
    Bin(Bin, Box<Exp>, Box<Exp>),
    /// `ENot{a}`
    Not(Box<Exp>),
    /// `EShl{a, k}`
    Shl(Box<Exp>, u32),
    /// `EShr{a, k}`
    Shr(Box<Exp>, u32),
}

/// Which `if` or loop of its procedure a form is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Form {
    /// Its number (the module documentation).
    pub k: u32,
    /// Whether [`inv`] made it (an odd number of times).
    pub inverted: bool,
}

/// A statement (core.bend `Stmt`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stmt {
    /// `SSkip{}`
    Skip,
    /// `SUpd{op, x, e}`
    Upd(Op, usize, Exp),
    /// `SSeq{a, b}`
    Seq(Box<Stmt>, Box<Stmt>),
    /// `SIf{c, t, f, d}`
    If {
        /// The entry condition.
        c: Exp,
        /// The then-branch.
        t: Box<Stmt>,
        /// The else-branch.
        f: Box<Stmt>,
        /// The exit assertion.
        d: Exp,
        /// Which form it is.
        form: Form,
    },
    /// `SCall{p}`
    Call(usize),
    /// `SUncall{p}`
    Uncall(usize),
    /// `SLoop{a, b, r, c}`
    Loop {
        /// The entry assertion.
        a: Exp,
        /// The body.
        b: Box<Stmt>,
        /// The return body.
        r: Box<Stmt>,
        /// The exit condition.
        c: Exp,
        /// Which form it is.
        form: Form,
    },
    /// `SExch{x, e}`: `x <=> m[e]`.
    Exch(usize, Exp),
    /// `SMxor{x, e}`: `x ^= m[e]`.
    Mxor(usize, Exp),
    /// `SPark{z, x}`.
    Park(bool, usize),
    /// `SWake{z, x}`.
    Wake(bool, usize),
    /// `SBurn{x}`.
    Burn(usize),
    /// `SUnburn{x}`.
    Unburn(usize),
}

/// A program read from its core terms.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Core {
    /// The number of store variables.
    pub vars: usize,
    /// The procedure table (core.bend `Procs`).
    pub procs: Vec<Stmt>,
    /// `main`'s body.
    pub main: Stmt,
}

/// Why core terms are not read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReadError(pub String);

impl fmt::Display for ReadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "core terms: {}", self.0)
    }
}

impl std::error::Error for ReadError {}

/// Read `t` and check it (core.bend `wf_procs` and `wf`).
pub fn read(t: &CoreTerms) -> Result<Core, ReadError> {
    let mut procs = Vec::new();
    let mut r = Reader::new(&t.procs, HashMap::new());
    loop {
        match r.ident()?.as_str() {
            "PNil" => {
                r.punct("{")?;
                r.punct("}")?;
                break;
            }
            "PCon" => {
                r.punct("{")?;
                r.forms = 0;
                procs.push(r.stmt()?);
                r.punct(",")?;
            }
            other => return Err(ReadError(format!("`{other}` is not a `Procs` constructor"))),
        }
    }
    for _ in 0..procs.len() {
        r.punct("}")?;
    }
    r.end()?;
    let mut m = Reader::new(&t.prog, HashMap::new());
    let main = m.stmt()?;
    m.end()?;
    let core = Core {
        vars: t.vars,
        procs,
        main,
    };
    for (i, s) in core.procs.iter().chain([&core.main]).enumerate() {
        if !wf(core.vars, core.procs.len(), s) {
            return Err(ReadError(format!(
                "body {i} is not well formed (core.bend wf)"
            )));
        }
    }
    Ok(core)
}

/// The syntactic inverse (core.bend `inv`).
pub fn inv(c: &Stmt) -> Stmt {
    let flip = |form: &Form| Form {
        k: form.k,
        inverted: !form.inverted,
    };
    match c {
        Stmt::Skip => Stmt::Skip,
        Stmt::Upd(op, x, e) => Stmt::Upd(op.inv(), *x, e.clone()),
        Stmt::Seq(a, b) => Stmt::Seq(Box::new(inv(b)), Box::new(inv(a))),
        Stmt::If { c, t, f, d, form } => Stmt::If {
            c: d.clone(),
            t: Box::new(inv(t)),
            f: Box::new(inv(f)),
            d: c.clone(),
            form: flip(form),
        },
        Stmt::Call(p) => Stmt::Uncall(*p),
        Stmt::Uncall(p) => Stmt::Call(*p),
        Stmt::Loop { a, b, r, c, form } => Stmt::Loop {
            a: c.clone(),
            b: Box::new(inv(b)),
            r: Box::new(inv(r)),
            c: a.clone(),
            form: flip(form),
        },
        Stmt::Exch(..) | Stmt::Mxor(..) => c.clone(),
        Stmt::Park(z, x) => Stmt::Wake(*z, *x),
        Stmt::Wake(z, x) => Stmt::Park(*z, *x),
        Stmt::Burn(x) => Stmt::Unburn(*x),
        Stmt::Unburn(x) => Stmt::Burn(*x),
    }
}
