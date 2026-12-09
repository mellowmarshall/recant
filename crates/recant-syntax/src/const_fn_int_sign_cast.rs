use crate::const_expr::ConstValue;
use crate::const_fn_builtins::{mask, not_signed, not_unsigned, scalar_receiver, unsigned, value};
use crate::const_fn_check::ExprType;
use crate::const_fn_int_math::integer_value;
use crate::const_fn_scalar::parts;
use crate::types::ScalarType;
use recant_ast::diag::Diagnostic;
use recant_ast::span::Span;

pub(crate) fn arity(method: &str) -> Option<usize> {
    matches!(method, "cast_signed" | "cast_unsigned").then_some(0)
}

fn signed(t: ScalarType) -> ScalarType {
    match t {
        ScalarType::U8 => ScalarType::I8,
        ScalarType::U16 => ScalarType::I16,
        ScalarType::U32 => ScalarType::I32,
        ScalarType::U64 => ScalarType::I64,
        other => other,
    }
}

fn target(span: Span, method: &str, ty: Option<ScalarType>) -> Result<ScalarType, Diagnostic> {
    if method == "cast_signed" {
        ty.filter(|t| t.is_unsigned())
            .map(signed)
            .ok_or_else(|| not_unsigned(span, method))
    } else {
        ty.filter(|t| t.is_signed())
            .map(unsigned)
            .ok_or_else(|| not_signed(span, method))
    }
}

pub(crate) fn check(span: Span, method: &str, receiver: &ExprType) -> Result<ExprType, Diagnostic> {
    let ty = scalar_receiver(span, method, receiver)?;
    if *receiver == ExprType::Unknown {
        return Ok(ExprType::Unknown);
    }
    target(span, method, ty).map(ExprType::Scalar)
}

pub(crate) fn eval(
    span: Span,
    method: &str,
    receiver: &ConstValue,
) -> Result<ConstValue, Diagnostic> {
    integer_value(receiver, method, span)?;
    let (ty, bits) = parts(receiver, span)?;
    let target = target(span, method, ty)?;
    let w = target.width().unwrap_or(32);
    Ok(value(Some(target), w, bits & mask(w)))
}
