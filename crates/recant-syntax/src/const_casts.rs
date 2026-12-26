use crate::const_expr::{ConstExpr, ConstValue};
use crate::engine::{Cst, MAX_DEPTH};
use crate::grammar::Rule;
use crate::read::{Reader, kids, too_deep};
use crate::structs::StructLayout;
use crate::types::ScalarType;
use recant_ast::diag::{Code, Diagnostic};
use recant_ast::span::Span;

impl Reader<'_> {
    pub(crate) fn const_cast(&self, node: &Cst) -> Result<(ConstExpr, usize), Diagnostic> {
        let first = node.kids.first().ok_or_else(|| self.odd(node))?;
        let (mut value, mut depth) = self.const_depth(first)?;
        for target in kids(node, Rule::CastType) {
            let ty = self.cast_type(target)?;
            depth += 1;
            if depth > MAX_DEPTH {
                return Err(too_deep(self.span(target), false));
            }
            value = ConstExpr::Cast(ty, Box::new(value), self.span(target));
        }
        Ok((value, depth))
    }
}

fn operand(
    expr: &ConstExpr,
    layout: &StructLayout,
    errors: &mut Vec<Diagnostic>,
) -> Option<ConstValue> {
    if let ConstExpr::Unary(op @ (Rule::Minus | Rule::Complement), span, inner) = expr {
        let value = operand(inner, layout, errors)?;
        let bits = match value {
            ConstValue::Word(v) => u64::from(v),
            ConstValue::Wide(v) => v,
            ConstValue::Scalar(ty, v) => {
                let inferred = if *op == Rule::Minus {
                    crate::typecheck::check_negate(crate::types::ExprType::Known(ty), *span, errors)
                } else {
                    crate::typecheck::check_complement(
                        crate::types::ExprType::Known(ty),
                        *span,
                        errors,
                    )
                };
                if inferred == crate::types::ExprType::Error {
                    return None;
                }
                let bits = if *op == Rule::Minus {
                    v.wrapping_neg()
                } else {
                    !v
                };
                return Some(ConstValue::Scalar(
                    ty,
                    crate::const_operators::wrapped(ty, bits),
                ));
            }
            _ => return crate::const_operators::operand(expr, layout, errors),
        };
        return Some(ConstValue::Wide(if *op == Rule::Minus {
            bits.wrapping_neg()
        } else {
            !bits
        }));
    }
    if let ConstExpr::Bin(op, _, a, b) = expr {
        let a = operand(a, layout, errors)?;
        let b = operand(b, layout, errors)?;
        let untyped = |value| match value {
            ConstValue::Word(v) => Some(u64::from(v)),
            ConstValue::Wide(v) => Some(v),
            _ => None,
        };
        if let (Some(a), Some(b)) = (untyped(a), untyped(b))
            && let Some(value) = crate::const_expr::wide_binary(*op, a, b)
        {
            return Some(value);
        }
    }
    crate::const_operators::operand(expr, layout, errors)
}

pub(crate) fn negative(
    expr: &ConstExpr,
    layout: &StructLayout,
    errors: &mut Vec<Diagnostic>,
) -> bool {
    matches!(expr, ConstExpr::Unary(Rule::Minus, _, _))
        && matches!(operand(expr, layout, errors), Some(ConstValue::Wide(v)) if v > i64::MAX as u64)
}

pub(crate) fn evaluate(
    ty: ScalarType,
    expr: &ConstExpr,
    span: Span,
    layout: &StructLayout,
    errors: &mut Vec<Diagnostic>,
) -> Option<ConstValue> {
    let (source, bits) = match operand(expr, layout, errors)? {
        ConstValue::Word(v) => (ScalarType::Word, u64::from(v)),
        ConstValue::Wide(v) => (ScalarType::U64, v),
        ConstValue::Scalar(ty, v) => (ty, v),
        _ => {
            errors.push(Diagnostic::new(
                Code::TypeMismatch,
                span,
                "cast operand must be a scalar value",
            ));
            return None;
        }
    };
    if source.is_fixed() || ty.is_fixed() {
        let Some(converted) = crate::ed2027_fixed::convert_fixed_bits(bits, source, ty) else {
            errors.push(Diagnostic::new(
                Code::TypeMismatch,
                span,
                format!(
                    "unsupported cast from `{}` to `{}`; fixed-point casts support `q16 <-> i32`, `q32 <-> i64`, and `q16 <-> q32`",
                    source.name(),
                    ty.name()
                ),
            ));
            return None;
        };
        return Some(ConstValue::Scalar(ty, converted));
    }
    Some(ConstValue::Scalar(
        ty,
        crate::casts::convert_bits(bits, source, ty),
    ))
}
