use crate::const_array_loops::constant;
use recant_ast::ast::{BinOp, Expr, ExprKind};

pub(crate) fn kind(op: BinOp, a: Expr, b: Expr) -> ExprKind {
    let e = Expr {
        span: a.span,
        kind: ExprKind::Bin(op, Box::new(a), Box::new(b)),
    };
    match op.is_partial().then(|| constant(&e)).flatten() {
        Some(word) => ExprKind::Lit(word),
        None => e.kind,
    }
}
