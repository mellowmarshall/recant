//! Loop specifications (#1102; spec/lang/README.md, Loop specifications):
//! `from a invariant i decreases v do b loop r until c`.
//!
//! - **Reading.** Each clause is a `contract condition`
//!   ([`Reader::condition`]): a statement form is `R-WF-022`, a name out of
//!   scope `R-WF-021`. The scope is the loop's: the procedure's parameters
//!   (or, without parameters, the declared words), `const` words, and the
//!   enclosing `local` and `for` words, by their slots. `old(x)` and
//!   `old(a[e])` read the procedure's entry state, as in an `ensures`
//!   clause. An `invariant` is a condition (`R-WF-027` as for `if`); a
//!   `decreases` word is any scalar but `bool` (`R-WF-027`), and a loop has
//!   at most one (`R-WF-022`). Like a contract, a loop clause is proved and
//!   never run, so it reads `secret` words freely (Law L8).
//! - **Erasure.** The spec rides on the reading's loop
//!   ([`RawStmt::Loop`]'s `spec`) and never reaches the [`crate::ast`]: the
//!   program, its core terms, R-MIR, PISA-T and energy are those of the
//!   same program without the clauses. A `for` loop and a loop made by
//!   inverting a `with` setup ([`crate::with_invert`]) have none; an
//!   imported procedure's are dropped, as its contract is.
//! - **Table.** For each core procedure (a specialized one under its own
//!   name), the specs of its loops in pre-order ([`raw_loops`], renamed as
//!   [`crate::specialize`] renames the body); [`aligned`] lays them onto a
//!   subject's procedures, the order in which core terms number the forms.

use crate::ast::{Program, Stmt, StmtKind};
use crate::contracts::{LoopSpec, Side};
use crate::diag::{Code, Diagnostic};
use crate::engine::Cst;
use crate::grammar::Rule;
use crate::params::RawStmt;
use crate::read::{Reader, kids};
use crate::span::Span;
use crate::typecheck_stmt;
use crate::types::{ExprType, ScalarType};
use std::collections::{BTreeMap, HashMap};

/// The loop specs of each core procedure, by name: one entry per loop of
/// its body, in pre-order.
pub(crate) type Loops = BTreeMap<String, Vec<Option<LoopSpec>>>;

impl Reader<'_> {
    /// The spec of the loop statement `s`, or `None` when it has no
    /// clause; each violation into the reading's errors.
    pub(crate) fn loop_spec(&self, s: &Cst) -> Result<Option<Box<LoopSpec>>, Diagnostic> {
        let clauses = kids(s, Rule::LoopClause);
        if clauses.is_empty() {
            return Ok(None);
        }
        let mut errors = Vec::new();
        let mut spec = LoopSpec {
            span: self.span(s),
            ..LoopSpec::default()
        };
        let mut measure: Option<Span> = None;
        for c in clauses {
            let [k] = c.kids.as_slice() else {
                return Err(self.odd(c));
            };
            let read = self.condition(c, Side::Ensures, &mut errors)?;
            match (k.rule, read) {
                (Rule::InvariantClause, Some((term, ty, span))) => {
                    typecheck_stmt::check_cond(ty, span, &mut errors);
                    spec.invariants.push(term);
                    spec.invariant_spans.push(span);
                }
                (Rule::DecreasesClause, read) => {
                    let at = self.span(c);
                    if let Some(first) = measure {
                        let m = format!(
                            "a loop has at most one `decreases` clause; the first is at byte {}: write one word that every return to the loop's head makes smaller",
                            first.start
                        );
                        errors.push(Diagnostic::new(Code::ContractEffect, at, m));
                    }
                    measure.get_or_insert(at);
                    if let Some((term, ty, span)) = read {
                        check_measure(ty, span, &mut errors);
                        spec.decreases.get_or_insert(term);
                        spec.decreases_span.get_or_insert(span);
                    }
                }
                (Rule::InvariantClause, None) => {}
                _ => return Err(self.odd(c)),
            }
        }
        self.locals.borrow_mut().errors.extend(errors);
        Ok(Some(Box::new(spec)))
    }
}

/// A `decreases` word is a scalar word, not a `bool` (`R-WF-027`).
fn check_measure(ty: ExprType, span: Span, errors: &mut Vec<Diagnostic>) {
    if ty == ExprType::Known(ScalarType::Bool) {
        let m = "a `decreases` word cannot have type `bool`: write the word every return to the loop's head makes smaller (unsigned)".to_string();
        errors.push(Diagnostic::new(Code::TypeMismatch, span, m));
    }
}

/// Whether `body` has a loop with a spec.
pub(crate) fn has_spec(body: &[RawStmt]) -> bool {
    raw_loops(body, &HashMap::new()).iter().any(Option::is_some)
}

/// The specs of the loops of `body`, in pre-order, renamed by `env`.
pub(crate) fn raw_loops(body: &[RawStmt], env: &HashMap<String, String>) -> Vec<Option<LoopSpec>> {
    let mut out = Vec::new();
    collect(body, env, &mut out);
    out
}

fn collect(body: &[RawStmt], env: &HashMap<String, String>, out: &mut Vec<Option<LoopSpec>>) {
    for s in body {
        match s {
            RawStmt::PendingWith(w) => {
                collect(&w.block.setup, env, out);
                collect(&w.block.body, env, out);
            }
            RawStmt::Core(_) | RawStmt::Call { .. } | RawStmt::ArrayAccess { .. } => {}
            RawStmt::If { t, f, .. } => {
                collect(t, env, out);
                collect(f, env, out);
            }
            RawStmt::Loop { b, r, spec, .. } => {
                out.push(spec.as_ref().map(|s| s.renamed(env)));
                collect(b, env, out);
                collect(r, env, out);
            }
        }
    }
}

/// The number of loops of `body`.
fn count(body: &[Stmt]) -> usize {
    (body.iter())
        .map(|s| match &s.kind {
            StmtKind::If { t, f, .. } => count(t) + count(f),
            StmtKind::Loop { b, r, .. } => 1 + count(b) + count(r),
            _ => 0,
        })
        .sum()
}

/// The specs of each procedure of `program`, from `table`: a procedure
/// whose entry does not match its loops has none.
pub(crate) fn aligned(program: &Program, table: &Loops) -> Vec<Vec<Option<LoopSpec>>> {
    (program.procs.iter())
        .map(|q| {
            let n = count(&q.body);
            (table.get(&q.name.text))
                .filter(|l| l.len() == n)
                .cloned()
                .unwrap_or_else(|| vec![None; n])
        })
        .collect()
}
