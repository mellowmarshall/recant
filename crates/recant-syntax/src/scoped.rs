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

use crate::arrays::{ArrayInfo, Param, ParamKind};
use crate::ast::{BinOp, Expr, ExprKind, Name, Stmt, StmtKind, UpdateOp};
use crate::diag::{Code, Diagnostic};
use crate::params::{Arg, RawStmt, VarKind};
use crate::span::Span;
use std::collections::{HashMap, HashSet};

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
    /// Declared top-level arrays and their fixed lengths.
    arrays: HashMap<String, u32>,
    /// Scalar parameters of the procedure currently being read.
    scalar_params: HashSet<String>,
    /// Array parameters of the procedure currently being read, with lengths.
    array_params: HashMap<String, u32>,
    /// The declared names (scalars and arrays) and the slots.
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
    /// The scopes of a program with the declared variables `vars` and arrays.
    pub(crate) fn new(vars: &[Name], declared_arrays: &HashMap<String, ArrayInfo>) -> Self {
        let declared: HashSet<String> = vars.iter().map(|v| v.text.clone()).collect();
        let arrays: HashMap<String, u32> = declared_arrays
            .iter()
            .map(|(k, v)| (k.clone(), v.len))
            .collect();
        let mut taken = declared.clone();
        taken.extend(arrays.keys().cloned());
        Locals {
            declared,
            arrays,
            taken,
            ..Locals::default()
        }
    }

    fn is_param(&self, name: &str) -> bool {
        self.scalar_params.contains(name) || self.array_params.contains_key(name)
    }

    /// Open a procedure's parameter scope: parameters must be distinct, must
    /// have length >= 1 for arrays, and must not shadow declared globals or
    /// arrays.
    pub(crate) fn open_params(&mut self, params: &[Param]) {
        self.scalar_params.clear();
        self.array_params.clear();
        for p in params {
            if let ParamKind::Array { len: 0, size_span } = p.kind {
                self.refuse(
                    Code::ArraySize,
                    size_span,
                    format!(
                        "array parameter `{}` must have length at least 1",
                        p.name.text
                    ),
                );
            }
            if self.declared.contains(&p.name.text) {
                self.refuse(
                    Code::Shadow,
                    p.name.span,
                    format!(
                        "parameter `{}` has the name of a declared variable",
                        p.name.text
                    ),
                );
            } else if self.arrays.contains_key(&p.name.text) {
                self.refuse(
                    Code::Shadow,
                    p.name.span,
                    format!(
                        "parameter `{}` has the name of a declared array",
                        p.name.text
                    ),
                );
            } else if self.is_param(&p.name.text) {
                self.refuse(
                    Code::Duplicate,
                    p.name.span,
                    format!("parameter `{}` is declared twice", p.name.text),
                );
            } else {
                match p.kind {
                    ParamKind::Scalar => {
                        self.scalar_params.insert(p.name.text.clone());
                    }
                    ParamKind::Array { len, .. } => {
                        self.array_params.insert(p.name.text.clone(), len);
                    }
                }
            }
        }
    }

    /// Close the current procedure's parameter scope.
    pub(crate) fn close_params(&mut self) {
        self.scalar_params.clear();
        self.array_params.clear();
    }

    /// Allocate a fresh store slot starting at `stem` (without opening a user
    /// name in scope), avoiding declared globals, arrays, parameters, and
    /// earlier slots.
    pub(crate) fn fresh_temp(&mut self, stem: &str, span: Span) -> Name {
        let mut slot = stem.to_string();
        let mut k = 0usize;
        while self.taken.contains(&slot) || self.is_param(&slot) {
            k += 1;
            slot = format!("{stem}_{k}");
        }
        self.taken.insert(slot.clone());
        let name = Name { text: slot, span };
        self.slots.push(name.clone());
        name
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
        } else if self.arrays.contains_key(&x.text) {
            self.refuse(
                Code::Shadow,
                x.span,
                format!("{what} `{}` has the name of a declared array", x.text),
            );
        } else if self.is_param(&x.text) {
            self.refuse(
                Code::Shadow,
                x.span,
                format!("{what} `{}` has the name of a procedure parameter", x.text),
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
        let name = self.fresh_temp(&x.text, x.span);
        self.open.push(Open {
            source: x.text.clone(),
            slot: name.text.clone(),
            index,
        });
        name
    }

    /// Close the innermost scope.
    pub(crate) fn close(&mut self) {
        self.open.pop();
    }

    fn resolve(&mut self, x: Name) -> (Name, bool) {
        if let Some(o) = self.open.iter().rev().find(|o| o.source == x.text) {
            let name = Name {
                text: o.slot.clone(),
                span: x.span,
            };
            return (name, o.index);
        }
        if self.scalar_params.contains(&x.text) || self.declared.contains(&x.text) {
            return (x, false);
        }
        if self.array_params.contains_key(&x.text) || self.arrays.contains_key(&x.text) {
            self.refuse(
                Code::ArrayKind,
                x.span,
                format!(
                    "`{}` is an array and cannot be used as a scalar variable; index it with `{}[e]`",
                    x.text, x.text
                ),
            );
            return (x, false);
        }
        self.free.push(x.clone());
        (x, false)
    }

    /// An array name in an indexed array statement (`a[e]`).
    pub(crate) fn array(&mut self, a: Name) -> Name {
        if self.array_params.contains_key(&a.text) || self.arrays.contains_key(&a.text) {
            return a;
        }
        if self.open.iter().any(|o| o.source == a.text)
            || self.scalar_params.contains(&a.text)
            || self.declared.contains(&a.text)
        {
            self.refuse(
                Code::ArrayKind,
                a.span,
                format!("`{}` is a scalar variable, not an array", a.text),
            );
        } else {
            self.refuse(
                Code::Undeclared,
                a.span,
                format!("array `{}` is not declared (R-BND)", a.text),
            );
        }
        a
    }

    /// A variable or array passed as a `call` or `uncall` argument.
    pub(crate) fn arg(&mut self, x: Name) -> Arg {
        let source = x.text.clone();
        if let Some(o) = self.open.iter().rev().find(|o| o.source == x.text) {
            return Arg {
                name: Name {
                    text: o.slot.clone(),
                    span: x.span,
                },
                source,
                kind: VarKind::Local { index: o.index },
            };
        }
        let kind = if self.scalar_params.contains(&x.text) {
            VarKind::Param
        } else if let Some(&len) = self.array_params.get(&x.text) {
            VarKind::ArrayParam(len)
        } else if self.declared.contains(&x.text) {
            VarKind::Global
        } else if let Some(&len) = self.arrays.get(&x.text) {
            VarKind::GlobalArray(len)
        } else {
            self.free.push(x.clone());
            VarKind::Free
        };
        Arg {
            name: x,
            source,
            kind,
        }
    }

    /// Record raw `m[e]` mixed with declared `array`s.
    pub(crate) fn raw_memory_mix(&mut self, span: Span) {
        self.refuse(
            Code::RawMemoryMix,
            span,
            "raw memory access `m[...]` cannot be mixed with declared `array`s".to_string(),
        );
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
fn zero(x: &Name, span: Span) -> RawStmt {
    let skip = || vec![RawStmt::Core(stmt(StmtKind::Skip, span))];
    RawStmt::If {
        c: expr(ExprKind::Lit(1), span),
        t: skip(),
        f: skip(),
        d: equals(x, 0, span),
        span,
    }
}

fn update(op: UpdateOp, x: &Name, e: Expr, span: Span) -> RawStmt {
    let kind = StmtKind::Update {
        op,
        x: x.clone(),
        e,
    };
    RawStmt::Core(stmt(kind, span))
}

/// `local x = e do b delocal x = d` on slot `x`: `x` is zero, `x ^= e`,
/// `b`, `x ^= d`, `x` is zero.
pub(crate) fn local(x: &Name, e: Expr, b: Vec<RawStmt>, d: Expr, span: Span) -> Vec<RawStmt> {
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
    b: Vec<RawStmt>,
    bounds: Span,
    span: Span,
) -> Vec<RawStmt> {
    let one = expr(ExprKind::Lit(1), bounds);
    let body = vec![RawStmt::Loop {
        a: equals(i, lo, bounds),
        b,
        r: vec![update(UpdateOp::Add, i, one, span)],
        c: equals(i, hi, bounds),
        span,
    }];
    let lit = |v| expr(ExprKind::Lit(v), bounds);
    local(i, lit(lo), body, lit(hi), span)
}
