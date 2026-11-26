//! The scoped derived forms: `local x = e do b delocal x = d` and
//! `for i = lo to hi do b rof` (spec/lang/README.md, Derived forms). The
//! reader ([`crate::read`]) writes each as core statements, so the tree
//! holds core forms only, and every later pass (the check, the printer,
//! the lowering to core.bend and to R-MIR, the inverse) sees nothing new.
//!
//! A local is a word of the store of its own (a *slot*): the slots come
//! after the declared variables, one for each `local` and each `for` of
//! the program, in source order. A slot is named by its local's name, or,
//! when that name is taken by a declared variable or an earlier slot, by
//! the name and the first free suffix `_1`, `_2`, ... Inside its scope a
//! local's name means its slot; outside, the slot cannot be named.
//!
//! The rules (each one diagnostic code):
//!
//! - a local's name is new in its scope: no declared variable and no
//!   enclosing local has it (`shadow`);
//! - a `delocal` names its own `local` (`unmatched-delocal`);
//! - a `for` body does not write its index (`index-write`);
//! - a `for` has `lo <= hi` (`for-bounds`);
//! - a slot's name outside its scope is `undeclared`.
//!
//! A local is zero on entry and on exit. Each check is
//! `if 1 then skip else skip fi x == 0`, which stops with `SAssert` when
//! `x` is not zero, forward and backward (its inverse is
//! `if x == 0 then skip else skip fi 1`).

use crate::ast::{BinOp, Expr, ExprKind, Name, Stmt, StmtKind, UpdateOp};
use crate::diag::{Code, Diagnostic};
use crate::span::Span;
use std::collections::HashSet;

/// A local in scope.
struct Open {
    /// Its name in the source.
    source: String,
    /// Its slot.
    slot: String,
    /// Whether it is a `for` index.
    index: bool,
}

/// The scopes of one reading.
#[derive(Default)]
pub(crate) struct Locals {
    declared: HashSet<String>,
    /// The declared names and the slots.
    taken: HashSet<String>,
    /// The slots, in source order.
    slots: Vec<Name>,
    /// The locals in scope, innermost last.
    open: Vec<Open>,
    /// The names read outside every scope that are not declared.
    free: Vec<Name>,
    /// What the rules refused, in the order found.
    pub(crate) errors: Vec<Diagnostic>,
}

impl Locals {
    /// The scopes of a program with the declared variables `vars`.
    pub(crate) fn new(vars: &[Name]) -> Self {
        let declared: HashSet<String> = vars.iter().map(|v| v.text.clone()).collect();
        Locals {
            taken: declared.clone(),
            declared,
            ..Locals::default()
        }
    }

    /// Open the scope of local `x` (a `for` index when `index`): its slot.
    pub(crate) fn open(&mut self, x: &Name, index: bool) -> Name {
        let what = if index { "`for` index" } else { "local" };
        if self.declared.contains(&x.text) {
            self.refuse(
                Code::Shadow,
                x.span,
                format!("{what} `{}` has the name of a declared variable", x.text),
            );
        } else if self.open.iter().any(|o| o.source == x.text) {
            self.refuse(
                Code::Shadow,
                x.span,
                format!(
                    "{what} `{}` has the name of a local of an enclosing scope",
                    x.text
                ),
            );
        }
        let mut slot = x.text.clone();
        let mut k = 0;
        while self.taken.contains(&slot) {
            k += 1;
            slot = format!("{}_{k}", x.text);
        }
        self.taken.insert(slot.clone());
        let name = Name {
            text: slot.clone(),
            span: x.span,
        };
        self.slots.push(name.clone());
        self.open.push(Open {
            source: x.text.clone(),
            slot,
            index,
        });
        name
    }

    /// Close the innermost scope.
    pub(crate) fn close(&mut self) {
        self.open.pop();
    }

    fn resolve(&mut self, x: Name) -> (Name, bool) {
        match self.open.iter().rev().find(|o| o.source == x.text) {
            Some(o) => {
                let name = Name {
                    text: o.slot.clone(),
                    span: x.span,
                };
                (name, o.index)
            }
            None => {
                if !self.declared.contains(&x.text) {
                    self.free.push(x.clone());
                }
                (x, false)
            }
        }
    }

    /// A variable that a statement reads, as the tree names it.
    pub(crate) fn read(&mut self, x: Name) -> Name {
        self.resolve(x).0
    }

    /// A variable that a statement writes, as the tree names it.
    pub(crate) fn write(&mut self, x: Name) -> Name {
        let text = x.text.clone();
        let (name, index) = self.resolve(x);
        if index {
            self.refuse(
                Code::IndexWrite,
                name.span,
                format!("this statement writes `{text}`, the index of its `for` loop"),
            );
        }
        name
    }

    /// A `delocal` name `y` for the innermost local `x`.
    pub(crate) fn delocal(&mut self, x: &Name, y: &Name) {
        if x.text != y.text {
            self.refuse(
                Code::UnmatchedDelocal,
                y.span,
                format!("`delocal {}` closes `local {}`", y.text, x.text),
            );
        }
    }

    /// The bounds of a `for`.
    pub(crate) fn bounds(&mut self, lo: u32, hi: u32, span: Span) {
        if lo > hi {
            self.refuse(
                Code::ForBounds,
                span,
                format!("the lower bound {lo} is above the upper bound {hi}"),
            );
        }
    }

    fn refuse(&mut self, code: Code, span: Span, message: String) {
        self.errors.push(Diagnostic::new(code, span, message));
    }

    /// The slots, and every refusal in source order: the names read
    /// outside their scope are refused here, when every slot is known.
    pub(crate) fn finish(mut self) -> (Vec<Name>, Vec<Diagnostic>) {
        let slots: HashSet<&str> = self.slots.iter().map(|s| s.text.as_str()).collect();
        for x in &self.free {
            if slots.contains(x.text.as_str()) {
                self.errors.push(Diagnostic::new(
                    Code::Undeclared,
                    x.span,
                    format!(
                        "variable `{}` is not declared: it names a local, which only its own scope can use (R-BND)",
                        x.text
                    ),
                ));
            }
        }
        self.errors.sort_by_key(|d| d.span.start);
        (self.slots, self.errors)
    }
}

fn expr(kind: ExprKind, span: Span) -> Expr {
    Expr { kind, span }
}

fn stmt(kind: StmtKind, span: Span) -> Stmt {
    Stmt { kind, span }
}

fn var(x: &Name) -> Expr {
    expr(ExprKind::Var(x.clone()), x.span)
}

/// `x == v`.
fn equals(x: &Name, v: u32, span: Span) -> Expr {
    let lit = expr(ExprKind::Lit(v), span);
    expr(
        ExprKind::Bin(BinOp::Eq, Box::new(var(x)), Box::new(lit)),
        span,
    )
}

/// `if 1 then skip else skip fi x == 0`: stops with `SAssert` unless `x`
/// is zero, forward and backward.
fn zero(x: &Name, span: Span) -> Stmt {
    let skip = || vec![stmt(StmtKind::Skip, span)];
    let kind = StmtKind::If {
        c: expr(ExprKind::Lit(1), span),
        t: skip(),
        f: skip(),
        d: equals(x, 0, span),
    };
    stmt(kind, span)
}

fn update(op: UpdateOp, x: &Name, e: Expr, span: Span) -> Stmt {
    let kind = StmtKind::Update {
        op,
        x: x.clone(),
        e,
    };
    stmt(kind, span)
}

/// `local x = e do b delocal x = d` on slot `x`: `x` is zero, `x ^= e`,
/// `b`, `x ^= d`, `x` is zero.
pub(crate) fn local(x: &Name, e: Expr, b: Vec<Stmt>, d: Expr, span: Span) -> Vec<Stmt> {
    let mut out = vec![zero(x, span), update(UpdateOp::Xor, x, e, span)];
    out.extend(b);
    out.push(update(UpdateOp::Xor, x, d, span));
    out.push(zero(x, span));
    out
}

/// `for i = lo to hi do b rof` on slot `i`: `local i = lo do from i == lo
/// do b loop i += 1 until i == hi delocal i = hi`. `bounds` is the span of
/// `lo` to `hi`.
pub(crate) fn for_loop(
    i: &Name,
    lo: u32,
    hi: u32,
    b: Vec<Stmt>,
    bounds: Span,
    span: Span,
) -> Vec<Stmt> {
    let one = expr(ExprKind::Lit(1), bounds);
    let kind = StmtKind::Loop {
        a: equals(i, lo, bounds),
        b,
        r: vec![update(UpdateOp::Add, i, one, span)],
        c: equals(i, hi, bounds),
    };
    let body = vec![stmt(kind, span)];
    let lit = |v| expr(ExprKind::Lit(v), bounds);
    local(i, lit(lo), body, lit(hi), span)
}
