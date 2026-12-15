use crate::casts::normalized;
use crate::derived_ops::Derived;
use crate::engine::MAX_DEPTH;
use crate::grammar::Rule;
use crate::read::too_deep;
use crate::read_expr::Value;
use crate::types::{ExprType, ScalarType};
use recant_ast::ast::BinOp;
use recant_ast::diag::Diagnostic;

pub(crate) fn narrow(ty: ExprType) -> Option<ScalarType> {
    match ty {
        ExprType::Known(
            t @ (ScalarType::I8 | ScalarType::U8 | ScalarType::I16 | ScalarType::U16),
        ) => Some(t),
        _ => None,
    }
}

pub(crate) fn wide(value: &Value) -> bool {
    value.unwrapped || matches!(value.ty, ExprType::UntypedInt(_))
}

pub(crate) fn levels(ty: ScalarType) -> usize {
    if ty.is_signed() { 4 } else { 1 }
}

pub(crate) fn wrap(value: Value) -> Result<Value, Diagnostic> {
    let width = narrow(value.ty).filter(|_| value.unwrapped);
    wrap_as(value, width)
}

pub(crate) fn wrap_as(mut value: Value, width: Option<ScalarType>) -> Result<Value, Diagnostic> {
    let Some(ty) = width.filter(|_| value.hi.is_none() && value.unwrapped) else {
        return Ok(value);
    };
    let span = value.lo.span;
    value.lo = normalized(value.lo, ty, span);
    value.lo.span = span;
    value.depth += levels(ty);
    value.unwrapped = false;
    if value.depth > MAX_DEPTH {
        return Err(too_deep(span, false));
    }
    Ok(value)
}

pub(crate) fn reads_high(rule: Rule, op: Option<BinOp>) -> bool {
    match op {
        Some(op) => {
            op.is_partial() || matches!(op, BinOp::Shr | BinOp::Sar | BinOp::Eq | BinOp::Lt)
        }
        None => Derived::from_rule(rule).is_some(),
    }
}

pub(crate) fn overflows(op: Option<BinOp>, ty: ExprType, [a, b]: [bool; 2]) -> bool {
    let Some(ty) = narrow(ty) else {
        return false;
    };
    match op {
        Some(BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Shl | BinOp::SDiv) => true,
        Some(BinOp::Div) => a,
        Some(BinOp::Rem | BinOp::SRem) => a && b,
        Some(BinOp::And) if ty.is_unsigned() => a && b,
        Some(BinOp::And | BinOp::Or | BinOp::Xor) => a || b,
        _ => false,
    }
}
