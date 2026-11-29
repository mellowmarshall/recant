//! Procedure contracts (#33 slices 1 and 2, issues #916 and #946;
//! spec/lang/README.md, Contracts): `requires e` and `ensures e` clauses
//! between a procedure's header and its body.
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
//!   template ([`crate::contracts_template`]): its body with a store word
//!   for each parameter word (a scalar parameter, or each field of a struct
//!   parameter), each call with arguments specialized as the compiler
//!   specializes it, and the specialized callees run, not assumed; L2
//!   disjoint aliasing makes every call site a renaming of it. No template
//!   with an array parameter, or an array statement in its own body, is
//!   proved yet; a callee's array statements are lowered and proved
//!   against a free data memory, bounds checks included.
//! - **Zero slots.** The subject presumes zero at entry exactly the slots
//!   of the procedures it runs ([`crate::contracts_template::entry_zero`]).

use crate::ast::{BinOp, Name, Procedure, Program, ShiftOp, Stmt};
use crate::check::{MAIN, check};
use crate::contracts_template::entry_zero;
use crate::diag::Diagnostic;
use crate::span::Span;
use std::collections::HashMap;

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

/// A parameterized procedure's template ([`crate::contracts_template`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Template {
    /// The fresh store words of its parameter words, in parameter order.
    pub(crate) words: Vec<Name>,
    /// Each parameter word (`a`, `s.f`) to its store word.
    pub(crate) env: HashMap<String, String>,
    /// The specialized body.
    pub(crate) body: Vec<Stmt>,
    /// The specialized callees the body calls.
    pub(crate) procs: Vec<Procedure>,
}

/// The contract of one procedure.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Contract {
    /// The procedure.
    pub proc: Name,
    /// Its clauses, in source order.
    pub clauses: Vec<Clause>,
    /// `None` for a procedure without parameters; why a template is not
    /// proved (set once the program expands,
    /// [`crate::contracts_template::build`]).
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
    /// The store words that are slots (README.md, Derived forms) of the
    /// procedures the subject runs: zero at the procedure's entry.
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
        let slots = self.declared..self.program.vars.len();
        let Some(t) = c.template.clone()? else {
            let body = (self.program.procs.iter())
                .find(|q| q.name.text == c.proc.text)
                .ok_or_else(|| format!("no procedure `{}`", c.proc.text))?
                .body
                .clone();
            let program = self.with_main(body, Vec::new(), Vec::new());
            return Ok(Subject {
                zero: entry_zero(&program, slots, Some(&c.proc.text)),
                program,
                clauses: c.clauses.clone(),
            });
        };
        let clauses = (c.clauses.iter())
            .map(|cl| Clause {
                term: cl.term.renamed(&t.env),
                ..cl.clone()
            })
            .collect();
        let program = self.with_main(t.body, t.words, t.procs);
        Ok(Subject {
            zero: entry_zero(&program, slots, None),
            program,
            clauses,
        })
    }

    /// The program with `body` as `main`, `extra` store words after the
    /// program's and the procedures `callees` before `main`.
    fn with_main(&self, body: Vec<Stmt>, extra: Vec<Name>, callees: Vec<Procedure>) -> Program {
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
        procs.extend(callees);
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
