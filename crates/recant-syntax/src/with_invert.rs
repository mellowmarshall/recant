//! The lowering of `with s do b end` (Law L6, spec/lang/README.md, Derived
//! forms): the setup `s`, the body `b`, then `inv(s)`, the setup's exact
//! structural inverse, all inside a `local x = 0 do ... delocal x = 0` for
//! each `let x` of the setup, the first outermost.
//!
//! [`invert`] is core.bend's `inv` (R-INV) on the statements as read: a
//! sequence runs reversed, `+=` and `-=` swap, as do `rotl=` and `rotr=`,
//! `^=`, `<=>` and the memory statements stay, `if c then t else f fi d`
//! becomes `if d then inv(t) else inv(f) fi c`, `from a do b loop r until c`
//! becomes `from c do inv(b) loop inv(r) until a`, `call` and `uncall`
//! swap, and `park` and `wake` swap. The derived forms are already their
//! core statements here (`local`, `for`, `assert` and nested `with`s), so
//! each inverts through its parts; an array statement is lowered later, so
//! its inverse is marked to be lowered as `inv` of its lowering.

use recant_ast::ast::{Expr, ExprKind, Name, Stmt, StmtKind};

use crate::params::RawStmt;
use crate::scoped::desugar;
use recant_ast::ast::UpdateOp;
use recant_ast::span::Span;

/// The operator that undoes `op` (core.bend `op_inv`).
fn op_inv(op: UpdateOp) -> UpdateOp {
    match op {
        UpdateOp::Add => UpdateOp::Sub,
        UpdateOp::Sub => UpdateOp::Add,
        UpdateOp::Xor => UpdateOp::Xor,
        UpdateOp::Rotl => UpdateOp::Rotr,
        UpdateOp::Rotr => UpdateOp::Rotl,
    }
}

/// The inverse of a statement sequence: each statement inverted, in
/// reverse order.
pub(crate) fn invert(body: &[RawStmt]) -> Vec<RawStmt> {
    body.iter().rev().map(invert_stmt).collect()
}

fn invert_stmt(s: &RawStmt) -> RawStmt {
    match s {
        RawStmt::PendingWith(_) => unreachable!("with already resolved"),
        RawStmt::Core(st) => RawStmt::Core(invert_core(st)),
        RawStmt::If {
            for_bounds,
            c,
            t,
            f,
            d,
            fi_span,
            span,
        } => RawStmt::If {
            for_bounds: *for_bounds,
            // an omitted exit assertion is the entry condition
            c: d.clone().unwrap_or_else(|| c.clone()),
            t: invert(t),
            f: invert(f),
            d: Some(c.clone()),
            fi_span: *fi_span,
            span: *span,
        },
        // the inverse loop has no spec: its head states are not the
        // forward loop's
        RawStmt::Loop {
            a, b, r, c, span, ..
        } => RawStmt::Loop {
            a: c.clone(),
            b: invert(b),
            r: invert(r),
            c: a.clone(),
            spec: None,
            counted: None,
            span: *span,
        },
        RawStmt::Call {
            uncall,
            proc,
            args,
            frame,
            span,
        } => RawStmt::Call {
            uncall: !uncall,
            proc: proc.clone(),
            args: args.clone(),
            frame: frame.clone(),
            span: *span,
        },
        // lowered as core.bend's `inv` of its lowering
        RawStmt::ArrayAccess {
            kind,
            array,
            index,
            inverted,
            span,
        } => RawStmt::ArrayAccess {
            kind: kind.clone(),
            array: array.clone(),
            index: index.clone(),
            inverted: !inverted,
            span: *span,
        },
    }
}

fn invert_core(st: &Stmt) -> Stmt {
    let kind = match &st.kind {
        StmtKind::Update { op, x, e } => StmtKind::Update {
            op: op_inv(*op),
            x: x.clone(),
            e: e.clone(),
        },
        StmtKind::If { c, t, f, d } => StmtKind::If {
            c: d.clone(),
            t: invert_core_seq(t),
            f: invert_core_seq(f),
            d: c.clone(),
        },
        StmtKind::Loop { a, b, r, c } => StmtKind::Loop {
            a: c.clone(),
            b: invert_core_seq(b),
            r: invert_core_seq(r),
            c: a.clone(),
        },
        StmtKind::Call(p) => StmtKind::Uncall(p.clone()),
        StmtKind::Uncall(p) => StmtKind::Call(p.clone()),
        StmtKind::Park { z, x } => StmtKind::Wake {
            z: *z,
            x: x.clone(),
        },
        StmtKind::Wake { z, x } => StmtKind::Park {
            z: *z,
            x: x.clone(),
        },
        // self-inverse; a `burn` has no surface inverse, and R-WF-028
        // refuses a setup that holds one before the program is built
        StmtKind::Skip
        | StmtKind::Swap(..)
        | StmtKind::Mem { .. }
        | StmtKind::Burn(_)
        | StmtKind::InExch(_)
        | StmtKind::InEnd(_)
        | StmtKind::OutCommit(_) => st.kind.clone(),
    };
    Stmt {
        kind,
        span: st.span,
    }
}

/// core.bend's `inv` of a core statement sequence.
pub(crate) fn invert_core_seq(body: &[Stmt]) -> Vec<Stmt> {
    body.iter().rev().map(invert_core).collect()
}

/// `with s do b end` with the `let` slots `lets` (in order): `local x = 0
/// do ... delocal x = 0` around `s; b; inv(s)` for each slot, the first
/// outermost.
pub(crate) fn lower(
    lets: &[Name],
    setup: Vec<RawStmt>,
    body: Vec<RawStmt>,
    span: Span,
) -> Vec<RawStmt> {
    let inverse = invert(&setup);
    let mut out = setup;
    out.extend(body);
    out.extend(inverse);
    let zero = || Expr {
        kind: ExprKind::Lit(0),
        span,
    };
    for x in lets.iter().rev() {
        out = desugar::local(x, zero(), out, zero(), span);
    }
    out
}
