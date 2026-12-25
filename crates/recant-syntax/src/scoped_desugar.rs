use crate::params::RawStmt;
use recant_ast::ast::{BinOp, Expr, ExprKind, Name, Stmt, StmtKind, UpdateOp};
use recant_ast::span::Span;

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

/// `assert e`: `if 1 then skip else skip fi e`, which stops with
/// `SAssert` unless `e` is true, forward and backward (the inverse enters
/// on `e` and must leave on the then-branch, as `1` says).
pub(crate) fn assert(e: Expr, span: Span) -> RawStmt {
    let skip = || vec![RawStmt::Core(stmt(StmtKind::Skip, span))];
    RawStmt::If {
        for_bounds: false,
        c: expr(ExprKind::Lit(1), span),
        t: skip(),
        f: skip(),
        d: Some(e),
        fi_span: span,
        span,
    }
}

/// `assert x == 0`.
pub(crate) fn zero(x: &Name, span: Span) -> RawStmt {
    assert(equals(x, 0, span), span)
}

pub(crate) fn update(op: UpdateOp, x: &Name, e: Expr, span: Span) -> RawStmt {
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
        spec: None,
        counted: Some((i.clone(), lo, hi)),
        span,
    }];
    let lit = |v| expr(ExprKind::Lit(v), bounds);
    local(i, lit(lo), body, lit(hi), span)
}
