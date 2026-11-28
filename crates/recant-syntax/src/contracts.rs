//! Procedure contracts (#33 slice 1, issue #916; spec/lang/README.md,
//! Contracts): `requires e` and `ensures e` clauses between a procedure's
//! header and its body.
//!
//! The reader (`crate::contracts_read`) reads each clause with the
//! procedure's parameters in scope into a [`Term`] and checks it
//! (`R-WF-021` to `R-WF-024`), then **erases**
//! it: the [`Program`] that [`crate::parse`] gives has no trace of the
//! clauses, so its core terms, R-MIR, PISA-T and energy are those of the
//! same program written without them. [`parse`] gives the program and its
//! contracts, for the prover (recant-smt `spec_cert`), and
//! [`Contracted::subject`] the program each contract is about.
//!
//! - A `requires` clause is read on the entry state, an `ensures` clause on
//!   the exit state; `old(x)` (ensures only) reads `x` at entry. `m[e]`
//!   reads data-memory word `e` of the clause's state. A clause holds when
//!   its word is not zero (core.bend `truth`), and the operators are
//!   core.bend's (`eval`).
//! - **Subject.** A procedure without parameters is proved in the program
//!   itself, as `main`. A parameterized procedure is proved once, on its
//!   template: its body with a store word for each parameter word (a scalar
//!   parameter, or each field of a struct parameter); L2 disjoint aliasing
//!   makes every call site a renaming of it. Slice 1 proves no template
//!   with an array parameter, an array statement, or a call with arguments.

use crate::ast::StmtKind as K;
use crate::ast::{BinOp, Expr, ExprKind, Name, Procedure, Program, ShiftOp, Stmt};
use crate::check::{MAIN, check};
use crate::diag::Diagnostic;
use crate::span::Span;
use std::collections::{HashMap, HashSet};

/// A contract word (an expression of core.bend `Exp`, with `old` and
/// memory reads).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Term {
    /// A literal (a `const` is its value).
    Lit(u32),
    /// A store word on the clause's state.
    Var(String),
    /// `old(x)`: a store word on the entry state.
    Old(String),
    /// `m[e]`: a data-memory word on the clause's state.
    Mem(Box<Term>),
    /// `a op b`.
    Bin(BinOp, Box<Term>, Box<Term>),
    /// `!a`.
    Not(Box<Term>),
    /// `a << k`, `a >> k`.
    Shift(ShiftOp, Box<Term>, u32),
}

/// The state a clause is read on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    /// `requires`: the entry state.
    Requires,
    /// `ensures`: the exit state (`old` reads the entry state).
    Ensures,
}

/// One clause.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Clause {
    /// `requires` or `ensures`.
    pub side: Side,
    /// Its condition.
    pub term: Term,
    /// The condition's source text.
    pub span: Span,
}

/// A parameterized procedure's template: its parameter words and body.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Template {
    pub(crate) words: Vec<String>,
    pub(crate) body: Vec<Stmt>,
}

/// The contract of one procedure.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Contract {
    /// The procedure.
    pub proc: Name,
    /// Its clauses, in source order.
    pub clauses: Vec<Clause>,
    /// `None` for a procedure without parameters; why a template is not
    /// proved in slice 1.
    pub(crate) template: Result<Option<Template>, String>,
}

/// What one reading finds: the declared store words (before the slots)
/// and the contracts.
#[derive(Debug, Default)]
pub(crate) struct Found {
    pub(crate) declared: usize,
    pub(crate) list: Vec<Contract>,
}

/// A checked program and its contracts.
#[derive(Clone, Debug)]
pub struct Contracted {
    /// The program, contracts erased (what [`crate::parse`] gives).
    pub program: Program,
    /// The contracts, in procedure order.
    pub contracts: Vec<Contract>,
    declared: usize,
}

/// The program a contract is about: the procedure as `main`.
#[derive(Clone, Debug)]
pub struct Subject {
    /// The program; its last store words are the parameter words.
    pub program: Program,
    /// The store words that are slots (README.md, Derived forms): zero at
    /// the procedure's entry.
    pub zero: Vec<usize>,
    /// The clauses, naming the program's store words.
    pub clauses: Vec<Clause>,
}

/// Parse and check `src`, keeping its contracts: [`crate::parse_checked`]
/// and what it erases.
pub fn parse(src: &str) -> Result<Contracted, Vec<Diagnostic>> {
    let (program, found) = crate::parse::parse_contracted(src)?;
    check(&program)?;
    Ok(Contracted {
        program,
        contracts: found.list,
        declared: found.declared,
    })
}

impl Contracted {
    /// The subject of `c` (module documentation), or why it has none.
    pub fn subject(&self, c: &Contract) -> Result<Subject, String> {
        let zero = (self.declared..self.program.vars.len()).collect();
        let Some(t) = c.template.clone()? else {
            let body = (self.program.procs.iter())
                .find(|q| q.name.text == c.proc.text)
                .ok_or_else(|| format!("no procedure `{}`", c.proc.text))?
                .body
                .clone();
            return Ok(Subject {
                program: self.with_main(body, Vec::new()),
                zero,
                clauses: c.clauses.clone(),
            });
        };
        let mut taken: HashSet<String> = self.program.vars.iter().map(|v| v.text.clone()).collect();
        let mut env = HashMap::new();
        let mut words = Vec::new();
        for w in &t.words {
            let stem = w.replace('.', "__");
            let (mut text, mut k) = (stem.clone(), 0);
            while taken.contains(&text) {
                k += 1;
                text = format!("{stem}_{k}");
            }
            taken.insert(text.clone());
            env.insert(w.clone(), text.clone());
            words.push(Name {
                text,
                span: c.proc.span,
            });
        }
        let clauses = (c.clauses.iter())
            .map(|cl| Clause {
                term: cl.term.renamed(&env),
                ..cl.clone()
            })
            .collect();
        Ok(Subject {
            program: self.with_main(body(&t.body, &env), words),
            zero,
            clauses,
        })
    }

    /// The program with `body` as `main` and `extra` store words after
    /// the program's.
    fn with_main(&self, body: Vec<Stmt>, extra: Vec<Name>) -> Program {
        let mut vars = self.program.vars.clone();
        vars.extend(extra);
        let main = Name {
            text: MAIN.to_string(),
            span: Span::default(),
        };
        let mut procs: Vec<Procedure> = (self.program.procs.iter())
            .filter(|q| q.name.text != MAIN)
            .cloned()
            .collect();
        procs.push(Procedure {
            name: main,
            body,
            span: Span::default(),
        });
        Program {
            vars,
            procs,
            span: self.program.span,
        }
    }
}

/// A store and data memory, concretely: what [`Clause::holds`] reads.
#[derive(Clone, Copy, Debug)]
pub struct Words<'a> {
    /// The store's names, in order.
    pub names: &'a [Name],
    /// The store's words.
    pub words: &'a [u32],
    /// The data memory.
    pub mem: &'a [u32],
}

impl Words<'_> {
    fn word(&self, x: &str) -> Option<u32> {
        let i = self.names.iter().position(|n| n.text == x)?;
        self.words.get(i).copied()
    }
}

impl Clause {
    /// Whether the clause holds on a run from `entry` to `exit` (`None`
    /// when it reads a word or memory address the states have not).
    pub fn holds(&self, entry: &Words, exit: &Words) -> Option<bool> {
        let now = match self.side {
            Side::Requires => entry,
            Side::Ensures => exit,
        };
        self.term.value(now, entry).map(|v| v != 0)
    }
}

impl Term {
    /// The word on `now`, `old` reading `entry` (core.bend `eval`).
    pub fn value(&self, now: &Words, entry: &Words) -> Option<u32> {
        let v = |t: &Term| t.value(now, entry);
        Some(match self {
            Term::Lit(w) => *w,
            Term::Var(x) => now.word(x)?,
            Term::Old(x) => entry.word(x)?,
            Term::Mem(a) => *now.mem.get(usize::try_from(v(a)?).ok()?)?,
            Term::Bin(op, a, b) => {
                let (a, b) = (v(a)?, v(b)?);
                match op {
                    BinOp::Add => a.wrapping_add(b),
                    BinOp::Sub => a.wrapping_sub(b),
                    BinOp::Xor => a ^ b,
                    BinOp::And => a & b,
                    BinOp::Or => a | b,
                    BinOp::Eq => u32::from(a == b),
                    BinOp::Lt => u32::from(a < b),
                    BinOp::Mul => a.wrapping_mul(b),
                }
            }
            Term::Not(a) => u32::from(v(a)? == 0),
            Term::Shift(ShiftOp::Left, a, k) => v(a)?.checked_shl(*k).unwrap_or(0),
            Term::Shift(ShiftOp::Right, a, k) => v(a)?.checked_shr(*k).unwrap_or(0),
        })
    }

    fn renamed(&self, env: &HashMap<String, String>) -> Term {
        let r = |t: &Term| Box::new(t.renamed(env));
        let name = |x: &String| env.get(x).unwrap_or(x).clone();
        match self {
            Term::Lit(w) => Term::Lit(*w),
            Term::Var(x) => Term::Var(name(x)),
            Term::Old(x) => Term::Old(name(x)),
            Term::Mem(a) => Term::Mem(r(a)),
            Term::Bin(op, a, b) => Term::Bin(*op, r(a), r(b)),
            Term::Not(a) => Term::Not(r(a)),
            Term::Shift(op, a, k) => Term::Shift(*op, r(a), *k),
        }
    }
}

/// `b` with each store name renamed by `env`.
fn body(b: &[Stmt], env: &HashMap<String, String>) -> Vec<Stmt> {
    let n = |x: &Name| Name {
        text: env.get(&x.text).unwrap_or(&x.text).clone(),
        span: x.span,
    };
    let e = |x: &Expr| expr(x, env);
    let one = |s: &Stmt| Stmt {
        kind: match &s.kind {
            K::Update { op, x, e: v } => K::Update {
                op: *op,
                x: n(x),
                e: e(v),
            },
            K::Swap(x, y) => K::Swap(n(x), n(y)),
            K::Mem { op, x, e: v } => K::Mem {
                op: *op,
                x: n(x),
                e: e(v),
            },
            K::Park { z, x } => K::Park { z: *z, x: n(x) },
            K::Wake { z, x } => K::Wake { z: *z, x: n(x) },
            K::Burn(x) => K::Burn(n(x)),
            K::If { c, t, f, d } => K::If {
                c: e(c),
                t: body(t, env),
                f: body(f, env),
                d: e(d),
            },
            K::Loop { a, b, r, c } => K::Loop {
                a: e(a),
                b: body(b, env),
                r: body(r, env),
                c: e(c),
            },
            K::Skip | K::Call(_) | K::Uncall(_) => s.kind.clone(),
        },
        span: s.span,
    };
    b.iter().map(one).collect()
}

/// `x` with each store name renamed by `env`.
fn expr(x: &Expr, env: &HashMap<String, String>) -> Expr {
    let r = |a: &Expr| Box::new(expr(a, env));
    let kind = match &x.kind {
        ExprKind::Lit(w) => ExprKind::Lit(*w),
        ExprKind::Var(v) => ExprKind::Var(Name {
            text: env.get(&v.text).unwrap_or(&v.text).clone(),
            span: v.span,
        }),
        ExprKind::Bin(op, a, b) => ExprKind::Bin(*op, r(a), r(b)),
        ExprKind::Not(a) => ExprKind::Not(r(a)),
        ExprKind::Shift(op, a, k) => ExprKind::Shift(*op, r(a), *k),
    };
    Expr { kind, span: x.span }
}
