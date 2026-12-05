use crate::grammar::Rule;
use crate::read_expr::Value;
use crate::signed::{At, Core, Signed};
use crate::types::ScalarType;
use crate::wide64::{bin, lit};
use recant_ast::ast::{BinOp, Expr, ExprKind};
use recant_ast::span::Span;

pub(crate) fn interval(value: &Value, ty: ScalarType, (lo, hi): (i128, i128), span: Span) -> Expr {
    if lo == hi {
        return compare(value, ty, Rule::Equal, lo, span);
    }
    let (ge, le) = if ty.is_signed() {
        (Rule::SignedGreaterEqual, Rule::SignedLessEqual)
    } else {
        (Rule::GreaterEqual, Rule::LessEqual)
    };
    bin(
        BinOp::And,
        compare(value, ty, ge, lo, span),
        compare(value, ty, le, hi, span),
        span,
    )
}

fn compare(value: &Value, ty: ScalarType, op: Rule, endpoint: i128, span: Span) -> Expr {
    if ty.is_wide() {
        return crate::wide64::compare(
            op,
            value.clone().pair(),
            crate::wide64::literal(endpoint as u64, span),
            span,
        )
        .expect("scalar comparison");
    }
    let a = value.lo.clone();
    let b = lit(endpoint as u32, span);
    let at = At {
        op: span,
        whole: span,
    };
    match op {
        Rule::Equal => bin(BinOp::Eq, a, b, span),
        Rule::SignedGreaterEqual => fold(crate::signed::compare(Signed::GreaterEqual, a, b, at)),
        Rule::SignedLessEqual => fold(crate::signed::compare(Signed::LessEqual, a, b, at)),
        Rule::GreaterEqual => fold(Expr::not(bin(BinOp::Lt, a, b, span), at)),
        Rule::LessEqual => fold(Expr::not(bin(BinOp::Lt, b, a, span), at)),
        _ => unreachable!("scalar comparison"),
    }
}

fn fold(expr: Expr) -> Expr {
    let span = expr.span;
    match expr.kind {
        ExprKind::Bin(op, a, b) => bin(op, fold(*a), fold(*b), span),
        ExprKind::Not(a) => {
            let a = fold(*a);
            match a.kind {
                ExprKind::Lit(v) => lit(u32::from(v == 0), span),
                _ => Expr {
                    kind: ExprKind::Not(Box::new(a)),
                    span,
                },
            }
        }
        _ => expr,
    }
}
