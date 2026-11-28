//! The reading of procedure contracts ([`crate::contracts`]): each clause
//! of a procedure, read with its parameters open into a [`Term`] and
//! checked (`R-WF-021` to `R-WF-024`), `old` and memory reads found in a
//! body, and the record of a contract with its template.

use crate::arrays::{ArrayLayout, Param, ParamKind};
use crate::ast::{BinOp, Expr, ExprKind, ShiftOp, Spelled};
use crate::contracts::{Clause, Contract, Side, Template, Term};
use crate::diag::{Code, Diagnostic};
use crate::engine::{Cst, MAX_DEPTH};
use crate::grammar::Rule;
use crate::params::{RawProc, RawStmt};
use crate::read::{Reader, kids, leaf, too_deep};
use crate::signed::{self, At, Derived};
use crate::span::Span;
use crate::specialize::peel_proc;

/// An operator node of an expression production.
enum Op {
    Bin(BinOp),
    Shift(ShiftOp),
    Signed(Derived),
    Not,
    Complement,
}

fn op(n: &Cst) -> Option<Op> {
    let r = leaf(n).rule;
    (BinOp::from_rule(r).map(Op::Bin))
        .or(ShiftOp::from_rule(r).map(Op::Shift))
        .or(Derived::from_rule(r).map(Op::Signed))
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
                Some(Op::Shift(s)) => Term::Shift(s, Box::new(acc), self.shift_amount(rhs)?),
                // a signed form: its core operators, as in a statement
                Some(Op::Signed(d)) => {
                    let at = At {
                        op: self.span(o),
                        whole: self.span(n),
                    };
                    depth += d.depth() - 1;
                    match d {
                        Derived::Compare(c) => {
                            let (r, rd) = self.term(rhs, side, errors)?;
                            depth = depth.max(rd + d.depth() - 1);
                            signed::compare(c, acc, r, at)
                        }
                        Derived::ShiftRight => {
                            signed::shift_right(acc, self.shift_amount(rhs)?, at)
                        }
                    }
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
        let (known, global) = {
            let l = self.locals.borrow();
            let (s, x) = (&l.structs, base.text.as_str());
            let constant = s.consts.contains_key(x) || s.bad_consts.contains(x);
            let declared = l.arrays.contains_key(x)
                || s.scalar_vars.contains(x)
                || s.types.contains_key(x)
                || s.vars.contains_key(x)
                || s.bad_vars.contains(x);
            let parameterized = !l.scalar_params.is_empty()
                || !l.array_params.is_empty()
                || !l.struct_params.is_empty()
                || !l.bad_struct_params.is_empty();
            let param = l.is_param(x);
            (
                param || constant || declared,
                parameterized && declared && !param,
            )
        };
        if !known {
            let m = format!(
                "`{}` is neither a parameter of the procedure nor a declared variable, struct or `const`: a contract reads only the procedure's interface",
                base.text
            );
            errors.push(err(Code::ContractScope, base.span, m));
            return Ok(None);
        }
        if global {
            // L2 checks a call's arguments against the words the callee's
            // body reads, not its contract: a call may pass this word (or a
            // struct holding it), and the template proof would not see it
            let m = format!(
                "`{}` is a declared word in the contract of a procedure with parameters: a call may pass it, or a struct that holds it, as an argument, so such a contract reads only its parameters and `const` words",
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
