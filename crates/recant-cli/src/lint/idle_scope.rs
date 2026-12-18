//! Which store words a procedure can name at an idle span (#2213).
//!
//! The words `0..declared` are the declared variables: every procedure can
//! name them. A later word is a slot (spec/lang/README.md, Derived forms):
//! a `local`, a `for` index, a `let` of a `with` and the other scoped
//! temporaries. The reader brackets each slot's scope with `assert x == 0`
//! statements that carry the span of the whole scope, so the statements of
//! a procedure that name a slot cover exactly its scope there. A slot is
//! open at an idle span when that cover holds the whole span. A slot that
//! the procedure names but does not declare (its declaring name is outside
//! the cover: a caller's word passed as an argument) is open in the whole
//! procedure; a slot that the procedure never names (a closed slot of
//! another procedure) is open nowhere in it.

use recant_ast::ast::{Expr, ExprKind, Name, Stmt, StmtKind};
use recant_ast::span::Span;
use std::collections::HashMap;

/// The source cover of each word that one procedure names.
pub(super) struct Scopes<'a> {
    declared: usize,
    vars: &'a [Name],
    covers: HashMap<&'a str, Span>,
}

impl<'a> Scopes<'a> {
    /// The covers of `body`, for a store whose first `declared` words of
    /// `vars` are the declared variables.
    pub(super) fn new(declared: usize, vars: &'a [Name], body: &'a [Stmt]) -> Self {
        let mut covers: HashMap<&'a str, Span> = HashMap::new();
        let mut named = Vec::new();
        let mut stack = vec![body];
        while let Some(body) = stack.pop() {
            for stmt in body {
                named.clear();
                match &stmt.kind {
                    StmtKind::Skip | StmtKind::Call(_) | StmtKind::Uncall(_) => {}
                    StmtKind::Update { x, e, .. } | StmtKind::Mem { x, e, .. } => {
                        named.push(x);
                        names(e, &mut named);
                    }
                    StmtKind::Swap(x, y) => named.extend([x, y]),
                    StmtKind::Park { x, .. }
                    | StmtKind::Wake { x, .. }
                    | StmtKind::Burn(x)
                    | StmtKind::InExch(x)
                    | StmtKind::InEnd(x)
                    | StmtKind::OutCommit(x) => named.push(x),
                    StmtKind::If { c, t, f, d } => {
                        names(c, &mut named);
                        names(d, &mut named);
                        stack.extend([t.as_slice(), f.as_slice()]);
                    }
                    StmtKind::Loop { a, b, r, c } => {
                        names(a, &mut named);
                        names(c, &mut named);
                        stack.extend([b.as_slice(), r.as_slice()]);
                    }
                }
                for x in &named {
                    let span = stmt.span;
                    covers
                        .entry(x.text.as_str())
                        .and_modify(|c| {
                            *c = Span::new(c.start.min(span.start), c.end.max(span.end))
                        })
                        .or_insert(span);
                }
            }
        }
        Self {
            declared,
            vars,
            covers,
        }
    }

    /// Can the procedure name store word `slot` over the whole of `span`?
    pub(super) fn open(&self, slot: usize, span: Span) -> bool {
        let Some(var) = self.vars.get(slot).filter(|_| slot >= self.declared) else {
            return true;
        };
        self.covers
            .get(var.text.as_str())
            .is_some_and(|cover| !holds(*cover, var.span) || holds(*cover, span))
    }
}

fn holds(outer: Span, inner: Span) -> bool {
    outer.start <= inner.start && inner.end <= outer.end
}

fn names<'a>(e: &'a Expr, out: &mut Vec<&'a Name>) {
    match &e.kind {
        ExprKind::Lit(_) => {}
        ExprKind::Var(x) => out.push(x),
        ExprKind::Bin(_, a, b) => {
            names(a, out);
            names(b, out);
        }
        ExprKind::Not(a) | ExprKind::Shift(_, a, _) => names(a, out),
        ExprKind::Wide(_, args) => args.iter().for_each(|a| names(a, out)),
    }
}
