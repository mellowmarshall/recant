//! Procedure contracts (#33 slice 1, issue #916; spec/lang/README.md,
//! Contracts): `requires e` and `ensures e` clauses between a procedure's
//! header and its body.
//!
//! The reader reads each clause with the procedure's parameters in scope
//! into a [`Term`] and checks it (`R-WF-021` to `R-WF-024`), then **erases**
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

use crate::arrays::{ArrayLayout, Param, ParamKind};
use crate::ast::StmtKind as K;
use crate::ast::{BinOp, Expr, ExprKind, Name, Procedure, Program, ShiftOp, Spelled, Stmt};
use crate::check::{MAIN, check};
use crate::diag::{Code, Diagnostic};
use crate::engine::{Cst, MAX_DEPTH};
use crate::grammar::Rule;
use crate::params::{RawProc, RawStmt};
use crate::read::{Reader, kids, leaf, too_deep};
use crate::span::Span;
use crate::specialize::peel_proc;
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
struct Template {
    words: Vec<String>,
    body: Vec<Stmt>,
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
    template: Result<Option<Template>, String>,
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

/// An operator node of an expression production.
enum Op {
    Bin(BinOp),
    Shift(ShiftOp),
    Not,
    Complement,
}

fn op(n: &Cst) -> Option<Op> {
    let r = leaf(n).rule;
    (BinOp::from_rule(r).map(Op::Bin))
        .or(ShiftOp::from_rule(r).map(Op::Shift))
        .or((r == Rule::Not).then_some(Op::Not))
        .or((r == Rule::Complement).then_some(Op::Complement))
}

fn err(code: Code, span: Span, message: String) -> Diagnostic {
    Diagnostic::new(code, span, message)
}

impl Reader<'_> {
    /// The clauses of procedure `p`, read with its parameters open; each
    /// violation into `errors`.
    pub(crate) fn clauses(
        &self,
        p: &Cst,
        errors: &mut Vec<Diagnostic>,
    ) -> Result<Vec<Clause>, Diagnostic> {
        let mut out = Vec::new();
        for c in kids(p, Rule::ContractClause) {
            let side = match c.kids.as_slice() {
                [k] if k.rule == Rule::RequiresClause => Side::Requires,
                [k] if k.rule == Rule::EnsuresClause => Side::Ensures,
                _ => return Err(self.odd(c)),
            };
            let cond = c.kids.iter().flat_map(|k| kids(k, Rule::ContractCondition));
            let Some(form) = cond.flat_map(|k| k.kids.first()).next() else {
                return Err(self.odd(c));
            };
            let span = self.span(form);
            let what = match form.rule {
                Rule::Expression => None,
                Rule::ContractAssignment => {
                    Some("`x = e` would assign `x`; write `x == e` for the equality")
                }
                Rule::Swap => Some("a swap would write both its words"),
                _ => Some("an update would write its word"),
            };
            if let Some(what) = what {
                let m = format!("a contract clause is a condition, proved and never run: {what}");
                errors.push(err(Code::ContractEffect, span, m));
                continue;
            }
            let term = self.term(form, side, errors)?.0;
            out.push(Clause { side, term, span });
        }
        Ok(out)
    }

    /// The term of an expression production `n` and its depth (the
    /// reading of [`Reader::expr`], with `old` and memory reads).
    fn term(
        &self,
        n: &Cst,
        side: Side,
        errors: &mut Vec<Diagnostic>,
    ) -> Result<(Term, usize), Diagnostic> {
        match n.rule {
            Rule::Number => return Ok((Term::Lit(self.number(n)?), 1)),
            Rule::Place => return Ok((self.word(n, errors)?.unwrap_or(Term::Lit(0)), 1)),
            Rule::OldValue => return Ok((self.old(n, side, errors)?, 1)),
            Rule::MemoryRead => {
                let e = n.kids.iter().flat_map(|w| kids(w, Rule::Expression)).next();
                let e = e.ok_or_else(|| self.odd(n))?;
                if self.has_arrays.get() {
                    let m = "raw `m[e]` in a program that declares an `array`: declared arrays own the data memory".to_string();
                    errors.push(err(Code::RawMemoryMix, self.span(n), m));
                }
                let (a, d) = self.term(e, side, errors)?;
                return Ok((Term::Mem(Box::new(a)), d + 1));
            }
            _ => {}
        }
        let parts: Vec<&Cst> = (n.kids.iter())
            .filter(|k| op(k).is_some() || k.rule.terminal().is_none())
            .collect();
        let Some((first, rest)) = parts.split_first() else {
            return Err(self.odd(n));
        };
        match (op(first), rest) {
            (Some(Op::Not), [a]) => {
                let (a, d) = self.term(a, side, errors)?;
                return Ok((Term::Not(Box::new(a)), d + 1));
            }
            (Some(Op::Complement), [a]) => {
                let (a, d) = self.term(a, side, errors)?;
                let t = Term::Bin(BinOp::Xor, Box::new(a), Box::new(Term::Lit(u32::MAX)));
                return Ok((t, d + 1));
            }
            _ => {}
        }
        let (mut acc, mut depth) = self.term(first, side, errors)?;
        for pair in rest.chunks(2) {
            let [o, rhs] = pair else {
                return Err(self.odd(n));
            };
            acc = match op(o) {
                Some(Op::Bin(b)) => {
                    let (r, d) = self.term(rhs, side, errors)?;
                    depth = depth.max(d);
                    Term::Bin(b, Box::new(acc), Box::new(r))
                }
                Some(Op::Shift(s)) => {
                    let cw = self.const_word(rhs)?;
                    let k = self.locals.borrow_mut().const_word(&cw).unwrap_or(0);
                    Term::Shift(s, Box::new(acc), k)
                }
                _ => return Err(self.odd(o)),
            };
            depth += 1;
            if depth > MAX_DEPTH {
                return Err(too_deep(self.span(o), false));
            }
        }
        Ok((acc, depth))
    }

    /// A place in a clause: a parameter, declared word or `const`, or
    /// `None` (diagnosed) for any other name.
    fn word(&self, n: &Cst, errors: &mut Vec<Diagnostic>) -> Result<Option<Term>, Diagnostic> {
        let (base, field) = self.place(n)?;
        let known = {
            let l = self.locals.borrow();
            let (s, x) = (&l.structs, base.text.as_str());
            l.is_param(x)
                || l.arrays.contains_key(x)
                || s.scalar_vars.contains(x)
                || s.consts.contains_key(x)
                || s.bad_consts.contains(x)
                || s.types.contains_key(x)
                || s.vars.contains_key(x)
                || s.bad_vars.contains(x)
        };
        if !known {
            let m = format!(
                "`{}` is neither a parameter of the procedure nor a declared variable, struct or `const`: a contract reads only the procedure's interface",
                base.text
            );
            errors.push(err(Code::ContractScope, base.span, m));
            return Ok(None);
        }
        let e: Expr = self.locals.borrow_mut().read_place(base, field);
        match e.kind {
            ExprKind::Lit(w) => Ok(Some(Term::Lit(w))),
            ExprKind::Var(x) => Ok(Some(Term::Var(x.text))),
            _ => Err(self.odd(n)),
        }
    }

    /// `old(x)`: only in an `ensures` clause, and not of a `const`.
    fn old(&self, n: &Cst, side: Side, errors: &mut Vec<Diagnostic>) -> Result<Term, Diagnostic> {
        let [place] = kids(n, Rule::Place)[..] else {
            return Err(self.odd(n));
        };
        let span = self.span(n);
        let word = self.word(place, errors)?;
        if side == Side::Requires {
            let m = "`old` in a `requires` clause: the clause is read on the entry state already; `old` belongs in an `ensures` clause".to_string();
            errors.push(err(Code::MisplacedOld, span, m));
        }
        Ok(match word {
            Some(Term::Var(x)) if side == Side::Ensures => Term::Old(x),
            Some(Term::Lit(w)) => {
                let m = "`old` of a `const`: a `const` has no entry state".to_string();
                errors.push(err(Code::MisplacedOld, span, m));
                Term::Lit(w)
            }
            other => other.unwrap_or(Term::Lit(0)),
        })
    }

    /// Diagnose `old(x)` and `m[e]` read as a value in a procedure body.
    pub(crate) fn stray_contract_forms(&self, n: &Cst, errors: &mut Vec<Diagnostic>) {
        let (code, m) = match n.rule {
            Rule::OldValue => (
                Code::MisplacedOld,
                "`old` in a statement: only an `ensures` clause has an entry state to read",
            ),
            Rule::MemoryRead => (
                Code::MemoryRead,
                "`m[e]` is not a value in a statement: move the word with `x <=> m[e]` (or `x ^= m[e]`), use it, and move it back",
            ),
            _ => {
                n.kids
                    .iter()
                    .for_each(|k| self.stray_contract_forms(k, errors));
                return;
            }
        };
        errors.push(err(code, self.span(n), m.to_string()));
    }

    /// Record the contract of a procedure with `clauses`, if any.
    pub(crate) fn record_contract(&self, p: &RawProc, clauses: Vec<Clause>, layout: &ArrayLayout) {
        if clauses.is_empty() {
            return;
        }
        let template = match p.params.is_empty() {
            true => Ok(None),
            false => self.template(p, layout).map(Some),
        };
        self.contracts.borrow_mut().list.push(Contract {
            proc: p.name.clone(),
            clauses,
            template,
        });
    }

    /// The template of parameterized `p`, or why slice 1 does not prove it.
    fn template(&self, p: &RawProc, layout: &ArrayLayout) -> Result<Template, String> {
        let l = self.locals.borrow();
        let mut words = Vec::new();
        for Param { name, kind } in &p.params {
            match kind {
                ParamKind::Scalar => words.push(name.text.clone()),
                ParamKind::Struct { type_name, .. } => {
                    let def = l.structs.types.get(type_name);
                    let def = def.ok_or_else(|| format!("no struct type `{type_name}`"))?;
                    words.extend(def.fields.iter().map(|f| format!("{}.{f}", name.text)));
                }
                ParamKind::Array { .. } => {
                    return Err(format!(
                        "`{}` has the array parameter `{}`",
                        p.name.text, name.text
                    ));
                }
            }
        }
        if !plain(&p.body) {
            return Err(format!(
                "`{}` has an array statement or a call with arguments",
                p.name.text
            ));
        }
        let body = peel_proc(p.clone(), layout).body;
        Ok(Template { words, body })
    }
}

/// No array statement and no call with arguments, at any depth.
fn plain(body: &[RawStmt]) -> bool {
    body.iter().all(|s| match s {
        RawStmt::Core(_) => true,
        RawStmt::ArrayAccess { .. } => false,
        RawStmt::Call { args, .. } => args.is_empty(),
        RawStmt::If { t, f, .. } => plain(t) && plain(f),
        RawStmt::Loop { b, r, .. } => plain(b) && plain(r),
    })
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
