//! A reader of the core terms that `recant_syntax::lower` writes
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

use recant_syntax::lower::CoreTerms;
use std::collections::HashMap;
use std::fmt;

/// spec/core/core.bend, where the derived forms are defined.
const CORE: &str = include_str!("../../../spec/core/core.bend");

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
    }
}

/// Does variable `x` occur in `e` (core.bend `occurs`)?
fn occurs(x: usize, e: &Exp) -> bool {
    match e {
        Exp::Lit(_) => false,
        Exp::Var(y) => x == *y,
        Exp::Bin(_, a, b) => occurs(x, a) || occurs(x, b),
        Exp::Not(a) | Exp::Shl(a, _) | Exp::Shr(a, _) => occurs(x, a),
    }
}

/// Does every variable `e` reads lie below `n` (core.bend `vars_in`)?
fn vars_in(n: usize, e: &Exp) -> bool {
    match e {
        Exp::Lit(_) => true,
        Exp::Var(y) => *y < n,
        Exp::Bin(_, a, b) => vars_in(n, a) && vars_in(n, b),
        Exp::Not(a) | Exp::Shl(a, _) | Exp::Shr(a, _) => vars_in(n, a),
    }
}

/// core.bend `wf(n, np, c)`.
fn wf(n: usize, np: usize, c: &Stmt) -> bool {
    match c {
        Stmt::Skip => true,
        Stmt::Upd(_, x, e) => !occurs(*x, e) && *x < n && vars_in(n, e),
        Stmt::Seq(a, b) => wf(n, np, a) && wf(n, np, b),
        Stmt::If { c, t, f, d, .. } => {
            vars_in(n, c) && vars_in(n, d) && wf(n, np, t) && wf(n, np, f)
        }
        Stmt::Call(p) | Stmt::Uncall(p) => *p < np,
        Stmt::Loop { a, b, r, c, .. } => {
            vars_in(n, a) && vars_in(n, c) && wf(n, np, b) && wf(n, np, r)
        }
    }
}

/// A reader of one term: its tokens, the `Nat` parameters bound in it, and
/// the forms numbered so far in the procedure.
struct Reader {
    tokens: Vec<String>,
    at: usize,
    bound: HashMap<String, usize>,
    forms: u32,
}

impl Reader {
    fn new(text: &str, bound: HashMap<String, usize>) -> Self {
        let mut tokens = Vec::new();
        let mut cur = String::new();
        for ch in text.chars() {
            if ch.is_ascii_alphanumeric() || ch == '_' {
                cur.push(ch);
                continue;
            }
            if !cur.is_empty() {
                tokens.push(std::mem::take(&mut cur));
            }
            if !ch.is_whitespace() {
                tokens.push(ch.to_string());
            }
        }
        if !cur.is_empty() {
            tokens.push(cur);
        }
        Reader {
            tokens,
            at: 0,
            bound,
            forms: 0,
        }
    }

    fn next(&mut self) -> Result<String, ReadError> {
        let t = self.tokens.get(self.at).cloned();
        self.at += 1;
        t.ok_or_else(|| ReadError("the term ends early".to_string()))
    }

    fn punct(&mut self, p: &str) -> Result<(), ReadError> {
        match self.next()? {
            t if t == p => Ok(()),
            t => Err(ReadError(format!("`{t}` where `{p}` belongs"))),
        }
    }

    fn ident(&mut self) -> Result<String, ReadError> {
        self.next()
    }

    fn end(&self) -> Result<(), ReadError> {
        match self.tokens.get(self.at) {
            None => Ok(()),
            Some(t) => Err(ReadError(format!("`{t}` after the term"))),
        }
    }

    /// A `Nat`: `<digits>n`, or a bound parameter.
    fn nat(&mut self) -> Result<usize, ReadError> {
        let t = self.next()?;
        if let Some(v) = self.bound.get(&t) {
            return Ok(*v);
        }
        t.strip_suffix('n')
            .and_then(|d| d.parse().ok())
            .ok_or_else(|| ReadError(format!("`{t}` is not a Nat")))
    }

    /// The arguments of a constructor, after its name: `{a, b, ...}`.
    fn args<T>(
        &mut self,
        n: usize,
        mut each: impl FnMut(&mut Self, usize) -> Result<T, ReadError>,
    ) -> Result<Vec<T>, ReadError> {
        self.punct("{")?;
        let mut out = Vec::new();
        for i in 0..n {
            if i > 0 {
                self.punct(",")?;
            }
            out.push(each(self, i)?);
        }
        self.punct("}")?;
        Ok(out)
    }

    fn stmt(&mut self) -> Result<Stmt, ReadError> {
        let name = self.ident()?;
        let form = |r: &mut Self| {
            r.forms += 1;
            Form {
                k: r.forms - 1,
                inverted: false,
            }
        };
        Ok(match name.as_str() {
            "SSkip" => {
                self.args(0, |_, _| Ok(()))?;
                Stmt::Skip
            }
            "SUpd" => {
                self.punct("{")?;
                let op = match self.ident()?.as_str() {
                    "OAdd" => Op::Add,
                    "OSub" => Op::Sub,
                    "OXor" => Op::Xor,
                    "ORotl" => Op::Rotl,
                    "ORotr" => Op::Rotr,
                    o => return Err(ReadError(format!("`{o}` is not an `Op`"))),
                };
                self.args(0, |_, _| Ok(()))?;
                self.punct(",")?;
                let x = self.nat()?;
                self.punct(",")?;
                let e = self.exp()?;
                self.punct("}")?;
                Stmt::Upd(op, x, e)
            }
            "SSeq" => {
                let mut v = self.args(2, |r, _| r.stmt())?.into_iter();
                let (a, b) = (v.next(), v.next());
                Stmt::Seq(
                    Box::new(a.unwrap_or(Stmt::Skip)),
                    Box::new(b.unwrap_or(Stmt::Skip)),
                )
            }
            "SIf" => {
                let form = form(self);
                self.punct("{")?;
                let c = self.exp()?;
                self.punct(",")?;
                let t = Box::new(self.stmt()?);
                self.punct(",")?;
                let f = Box::new(self.stmt()?);
                self.punct(",")?;
                let d = self.exp()?;
                self.punct("}")?;
                Stmt::If { c, t, f, d, form }
            }
            "SLoop" => {
                let form = form(self);
                self.punct("{")?;
                let a = self.exp()?;
                self.punct(",")?;
                let b = Box::new(self.stmt()?);
                self.punct(",")?;
                let r = Box::new(self.stmt()?);
                self.punct(",")?;
                let c = self.exp()?;
                self.punct("}")?;
                Stmt::Loop { a, b, r, c, form }
            }
            "SCall" | "SUncall" => {
                let p = self.args(1, |r, _| r.nat())?[0];
                match name.as_str() {
                    "SCall" => Stmt::Call(p),
                    _ => Stmt::Uncall(p),
                }
            }
            _ => self.derived(&name)?,
        })
    }

    /// A call of a core.bend definition that gives a `Stmt`, read from its
    /// body there with its `Nat` arguments bound.
    fn derived(&mut self, name: &str) -> Result<Stmt, ReadError> {
        let head = format!("\ndef {name}(");
        let at = CORE
            .find(&head)
            .ok_or_else(|| ReadError(format!("`{name}` is not a core.bend definition")))?;
        let def = &CORE[at + head.len()..];
        let (sig, rest) = def
            .split_once('\n')
            .ok_or_else(|| ReadError(format!("core.bend `{name}` has no body")))?;
        let (params, ret) = sig
            .split_once(')')
            .ok_or_else(|| ReadError(format!("core.bend `{name}`: no parameter list")))?;
        if ret.trim() != "-> Stmt:" {
            return Err(ReadError(format!(
                "core.bend `{name}` does not give a Stmt"
            )));
        }
        let names: Vec<String> = params
            .split(',')
            .map(|p| {
                let (n, ty) = p.split_once(':').unwrap_or((p, ""));
                (n.trim().trim_start_matches('+').to_string(), ty.trim())
            })
            .map(|(n, ty)| match ty {
                "Nat" => Ok(n),
                _ => Err(ReadError(format!(
                    "core.bend `{name}`: parameter `{n}: {ty}`"
                ))),
            })
            .collect::<Result<_, _>>()?;
        let args = self.call_args(names.len())?;
        let body: String = rest
            .lines()
            .take_while(|l| l.starts_with(' '))
            .collect::<Vec<_>>()
            .join("\n");
        let mut inner = Reader::new(&body, names.into_iter().zip(args).collect());
        inner.forms = self.forms;
        let s = inner.stmt()?;
        inner.end()?;
        self.forms = inner.forms;
        Ok(s)
    }

    /// `(n1, n2, ...)`: `n` `Nat` arguments.
    fn call_args(&mut self, n: usize) -> Result<Vec<usize>, ReadError> {
        self.punct("(")?;
        let mut out = Vec::new();
        for i in 0..n {
            if i > 0 {
                self.punct(",")?;
            }
            out.push(self.nat()?);
        }
        self.punct(")")?;
        Ok(out)
    }

    fn exp(&mut self) -> Result<Exp, ReadError> {
        let name = self.ident()?;
        let bin = |b| Some(b);
        let kind = match name.as_str() {
            "EAdd" => bin(Bin::Add),
            "ESub" => bin(Bin::Sub),
            "EXor" => bin(Bin::Xor),
            "EAnd" => bin(Bin::And),
            "EOr" => bin(Bin::Or),
            "EEq" => bin(Bin::Eq),
            "ELt" => bin(Bin::Lt),
            "EMul" => bin(Bin::Mul),
            _ => None,
        };
        if let Some(b) = kind {
            let mut v = self.args(2, |r, _| r.exp())?.into_iter();
            let (x, y) = (v.next(), v.next());
            return Ok(Exp::Bin(
                b,
                Box::new(x.unwrap_or(Exp::Lit(0))),
                Box::new(y.unwrap_or(Exp::Lit(0))),
            ));
        }
        Ok(match name.as_str() {
            "ELit" => {
                self.punct("{")?;
                if self.ident()? != "lit" {
                    return Err(ReadError("a literal is not `lit(v)`".to_string()));
                }
                self.punct("(")?;
                let t = self.next()?;
                let v = t
                    .parse()
                    .map_err(|e| ReadError(format!("`{t}` is not a U32: {e}")))?;
                self.punct(")")?;
                self.punct("}")?;
                Exp::Lit(v)
            }
            "EVar" => Exp::Var(self.args(1, |r, _| r.nat())?[0]),
            "ENot" => Exp::Not(Box::new(self.args(1, |r, _| r.exp())?.remove(0))),
            "EShl" | "EShr" => {
                self.punct("{")?;
                let a = Box::new(self.exp()?);
                self.punct(",")?;
                let k = self.nat()?;
                self.punct("}")?;
                let k = u32::try_from(k).unwrap_or(u32::MAX);
                match name.as_str() {
                    "EShl" => Exp::Shl(a, k),
                    _ => Exp::Shr(a, k),
                }
            }
            e => return Err(ReadError(format!("`{e}` is not an `Exp`"))),
        })
    }
}
