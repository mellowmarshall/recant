use crate::const_expr::ConstValue;
use crate::const_fn_array_combinators::tuple;
use crate::const_fn_builtins::{mask, not_unsigned, scalar_receiver, unify, value};
use crate::const_fn_check::ExprType;
use crate::const_fn_int_builtins::keys;
use crate::const_fn_int_math::{integer_value, needs_type};
use crate::types::ScalarType;
use recant_ast::diag::Diagnostic;
use recant_ast::span::Span;

pub(crate) fn arity(method: &str) -> Option<usize> {
    Some(match method {
        "widening_mul" => 1,
        "carrying_mul" => 2,
        _ => return None,
    })
}

pub(crate) fn check(
    span: Span,
    method: &str,
    receiver: &ExprType,
    args: &[ExprType],
) -> Result<ExprType, Diagnostic> {
    let ty = scalar_receiver(span, method, receiver)?;
    if ty.is_some_and(ScalarType::is_signed) {
        return Err(not_unsigned(span, method));
    }
    let ty = unify(span, method, ty, args)?;
    if ty.is_some_and(ScalarType::is_signed) {
        return Err(not_unsigned(span, method));
    }
    if *receiver == ExprType::Unknown {
        return Ok(ExprType::Unknown);
    }
    let half = ty.map_or(ConstValue::Word(0), |t| ConstValue::Scalar(t, 0));
    Ok(ExprType::Aggregate(tuple(half.clone(), half)))
}

pub(crate) fn eval(
    span: Span,
    method: &str,
    values: &[ConstValue],
) -> Result<ConstValue, Diagnostic> {
    for v in values {
        integer_value(v, method, span)?;
    }
    let (target, _, keys) = keys(method, values, span)?;
    if target.is_some_and(ScalarType::is_signed) {
        return Err(not_unsigned(span, method));
    }
    let word = 0..=i128::from(u32::MAX);
    let w = match target {
        Some(t) => t.width().unwrap_or(32),
        None if keys.iter().all(|k| word.contains(k)) => 32,
        None => return Err(needs_type(span, method)),
    };
    let carry = keys.get(2).map_or(0, |c| *c as u128);
    let product = keys[0] as u128 * keys[1] as u128 + carry;
    let half = |bits: u128| {
        let bits = bits as u64 & mask(w);
        match target {
            Some(_) => value(target, w, bits),
            None => ConstValue::Word(bits as u32),
        }
    };
    Ok(tuple(half(product), half(product >> w)))
}
