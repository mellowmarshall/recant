use crate::const_expr::ConstValue;
use crate::const_fn::invalid;
use crate::const_fn_array_combinators::tuple;
use crate::const_fn_builtins::{
    bool_receiver, extend, mask, not_signed, scalar_receiver, unify, unsigned, value,
};
use crate::const_fn_check::ExprType;
use crate::const_fn_int_builtins::keys;
use crate::const_fn_int_math::integer_value;
use crate::const_fn_scalar::parts;
use crate::types::ScalarType;
use recant_ast::diag::Diagnostic;
use recant_ast::span::Span;

pub(crate) fn arity(method: &str) -> Option<usize> {
    Some(match method {
        "is_positive" | "is_negative" | "saturating_abs" | "saturating_neg" | "unsigned_abs"
        | "wrapping_abs" | "overflowing_abs" => 0,
        "div_euclid" | "rem_euclid" => 1,
        _ => return None,
    })
}

fn euclidean(method: &str) -> bool {
    matches!(method, "div_euclid" | "rem_euclid")
}

fn predicate(method: &str) -> bool {
    matches!(method, "is_positive" | "is_negative")
}

pub(crate) fn check(
    span: Span,
    method: &str,
    receiver: &ExprType,
    args: &[ExprType],
) -> Result<ExprType, Diagnostic> {
    let ty = scalar_receiver(span, method, receiver)?;
    if euclidean(method) {
        let ty = unify(span, method, ty, args)?;
        if *receiver == ExprType::Unknown {
            return Ok(ExprType::Unknown);
        }
        return Ok(ty.map_or(ExprType::UntypedInt, ExprType::Scalar));
    }
    if *receiver == ExprType::Unknown {
        return Ok(if predicate(method) {
            ExprType::Scalar(ScalarType::Bool)
        } else {
            ExprType::Unknown
        });
    }
    let ty = ty
        .filter(|t| t.is_signed())
        .ok_or_else(|| not_signed(span, method))?;
    if method == "overflowing_abs" {
        return Ok(ExprType::Aggregate(tuple(
            ConstValue::Scalar(ty, 0),
            ConstValue::Scalar(ScalarType::Bool, 0),
        )));
    }
    Ok(ExprType::Scalar(match method {
        "unsigned_abs" => unsigned(ty),
        _ if predicate(method) => ScalarType::Bool,
        _ => ty,
    }))
}

pub(crate) fn eval(
    span: Span,
    method: &str,
    values: &[ConstValue],
) -> Result<ConstValue, Diagnostic> {
    for v in values {
        integer_value(v, method, span)?;
    }
    if euclidean(method) {
        return divide(span, method, values);
    }
    let (ty, bits) = match parts(&values[0], span)? {
        (Some(ScalarType::Bool), _) => return Err(bool_receiver(span, method)),
        (Some(t), bits) if t.is_signed() => (t, bits),
        _ => return Err(not_signed(span, method)),
    };
    let w = ty.width().unwrap_or(32);
    let s = extend(bits & mask(w), w) as i64;
    let lowest = i64::MIN >> (64 - w);
    let magnitude = value(Some(ty), w, s.unsigned_abs() & mask(w));
    Ok(match method {
        "wrapping_abs" => magnitude,
        "overflowing_abs" => tuple(
            magnitude,
            ConstValue::Scalar(ScalarType::Bool, u64::from(s == lowest)),
        ),
        "is_positive" => ConstValue::Scalar(ScalarType::Bool, u64::from(s > 0)),
        "is_negative" => ConstValue::Scalar(ScalarType::Bool, u64::from(s < 0)),
        "unsigned_abs" => value(Some(unsigned(ty)), w, s.unsigned_abs() & mask(w)),
        _ if s == lowest => value(Some(ty), w, !lowest as u64 & mask(w)),
        "saturating_abs" => magnitude,
        _ => value(Some(ty), w, s.wrapping_neg() as u64 & mask(w)),
    })
}

fn divide(span: Span, method: &str, values: &[ConstValue]) -> Result<ConstValue, Diagnostic> {
    let (target, _, keys) = keys(method, values, span)?;
    let (a, b) = (keys[0], keys[1]);
    let word = 0..=i128::from(u32::MAX);
    let w = match target {
        Some(t) => t.width().unwrap_or(32),
        None if word.contains(&a) && word.contains(&b) => 32,
        None => {
            return Err(invalid(
                span,
                format!(
                    "`.{method}()` needs a typed integer receiver for this value, such as `as i32` or `as u64`"
                ),
            ));
        }
    };
    if b == 0 {
        return Err(invalid(
            span,
            format!("`.{method}()` with a zero divisor is undefined"),
        ));
    }
    if target.is_some_and(ScalarType::is_signed) && a == -(1i128 << (w - 1)) && b == -1 {
        return Err(invalid(
            span,
            format!("`.{method}()` overflows the receiver type"),
        ));
    }
    let result = if method == "div_euclid" {
        a.div_euclid(b)
    } else {
        a.rem_euclid(b)
    };
    Ok(match target {
        Some(_) => value(target, w, result as i64 as u64 & mask(w)),
        None => ConstValue::Word(result as u32),
    })
}
