use crate::const_expr::ConstValue;
use crate::const_fn::invalid;
use crate::const_fn_builtins::{
    bool_receiver, mask, not_unsigned, operand, scalar_receiver, unify, value,
};
use crate::const_fn_check::ExprType;
use crate::const_fn_int_builtins::{keys, untyped};
use crate::const_fn_scalar::integer;
use crate::types::ScalarType;
use recant_ast::diag::Diagnostic;
use recant_ast::span::Span;

pub(crate) fn arity(method: &str) -> Option<usize> {
    Some(match method {
        "leading_ones" | "trailing_ones" | "isqrt" | "ilog10" => 0,
        "is_multiple_of" | "midpoint" | "ilog" => 1,
        _ => return None,
    })
}

fn width(t: ScalarType) -> u32 {
    t.width().unwrap_or(32)
}

fn count(n: u32) -> ConstValue {
    ConstValue::Scalar(ScalarType::U32, n.into())
}

pub(crate) fn check(
    span: Span,
    method: &str,
    receiver: &ExprType,
    args: &[ExprType],
) -> Result<ExprType, Diagnostic> {
    let ty = scalar_receiver(span, method, receiver)?;
    let unsigned_only = method == "is_multiple_of";
    if unsigned_only && ty.is_some_and(ScalarType::is_signed) {
        return Err(not_unsigned(span, method));
    }
    let ty = unify(span, method, ty, args)?;
    if unsigned_only && ty.is_some_and(ScalarType::is_signed) {
        return Err(not_unsigned(span, method));
    }
    Ok(match method {
        "is_multiple_of" => ExprType::Scalar(ScalarType::Bool),
        "midpoint" | "isqrt" if *receiver == ExprType::Unknown => ExprType::Unknown,
        "midpoint" | "isqrt" => ty.map_or(ExprType::UntypedInt, ExprType::Scalar),
        _ => ExprType::Scalar(ScalarType::U32),
    })
}

fn integer_value(value: &ConstValue, method: &str, span: Span) -> Result<(), Diagnostic> {
    match value {
        ConstValue::Scalar(ScalarType::Bool, _) => Err(bool_receiver(span, method)),
        ConstValue::Scalar(..)
        | ConstValue::Integer(_)
        | ConstValue::Word(_)
        | ConstValue::Wide(_) => Ok(()),
        _ => Err(invalid(
            span,
            format!("built-in method `.{method}` requires an integer scalar receiver"),
        )),
    }
}

fn wide(span: Span, method: &str) -> Diagnostic {
    invalid(
        span,
        format!("`.{method}()` of an untyped integer wider than 64 bits needs a typed receiver"),
    )
}

fn undefined(span: Span, method: &str, what: &str) -> Diagnostic {
    invalid(
        span,
        format!("`.{method}()` of a {what} integer is undefined"),
    )
}

pub(crate) fn eval(
    span: Span,
    method: &str,
    values: &[ConstValue],
) -> Result<ConstValue, Diagnostic> {
    for v in values {
        integer_value(v, method, span)?;
    }
    match method {
        "leading_ones" | "trailing_ones" => {
            let (_, u, w) = operand(&values[0], method, span)?;
            Ok(count(if method == "leading_ones" {
                (u << (64 - w)).leading_ones()
            } else {
                u.trailing_ones().min(w)
            }))
        }
        "is_multiple_of" => multiple(span, method, values),
        "midpoint" => midpoint(span, method, values),
        _ => logarithm(span, method, values),
    }
}

fn multiple(span: Span, method: &str, values: &[ConstValue]) -> Result<ConstValue, Diagnostic> {
    let (target, _, keys) = keys(method, values, span)?;
    if target.is_some_and(ScalarType::is_signed) {
        return Err(not_unsigned(span, method));
    }
    if keys.iter().any(|k| *k < 0) {
        return Err(invalid(
            span,
            format!("`.{method}()` requires non-negative operands"),
        ));
    }
    let a = u64::try_from(keys[0]).map_err(|_| wide(span, method))?;
    let b = u64::try_from(keys[1]).map_err(|_| wide(span, method))?;
    Ok(ConstValue::Scalar(
        ScalarType::Bool,
        u64::from(a.is_multiple_of(b)),
    ))
}

fn midpoint(span: Span, method: &str, values: &[ConstValue]) -> Result<ConstValue, Diagnostic> {
    let (target, _, keys) = keys(method, values, span)?;
    let (a, b) = (keys[0], keys[1]);
    match target {
        Some(t) => {
            let w = width(t);
            Ok(value(Some(t), w, ((a + b) / 2) as i64 as u64 & mask(w)))
        }
        None if (0..=i128::from(u32::MAX)).contains(&a)
            && (0..=i128::from(u32::MAX)).contains(&b) =>
        {
            Ok(ConstValue::Word(((a + b) / 2) as u32))
        }
        None => Err(invalid(
            span,
            format!(
                "`.{method}()` needs a typed integer receiver for this value, such as `as i32` or `as u64`"
            ),
        )),
    }
}

fn logarithm(span: Span, method: &str, values: &[ConstValue]) -> Result<ConstValue, Diagnostic> {
    let (target, keys) = if method == "ilog" {
        let (target, _, keys) = keys(method, values, span)?;
        (target, keys)
    } else {
        let target = match &values[0] {
            ConstValue::Scalar(t, _) => Some(*t),
            _ => None,
        };
        (target, vec![integer(&values[0], span)?])
    };
    let n = keys[0];
    if method == "isqrt" {
        if n < 0 {
            return Err(undefined(span, method, "negative"));
        }
        let root = u64::try_from(n).map_err(|_| wide(span, method))?.isqrt();
        return Ok(match target {
            Some(t) => value(Some(t), width(t), root),
            None => untyped(root),
        });
    }
    if n <= 0 {
        return Err(undefined(span, method, "non-positive"));
    }
    let n = u64::try_from(n).map_err(|_| wide(span, method))?;
    if method == "ilog10" {
        return Ok(count(n.ilog10()));
    }
    let base = keys[1];
    if base < 2 {
        return Err(invalid(
            span,
            format!("`.{method}(base)` requires a base of at least 2"),
        ));
    }
    let base = u64::try_from(base).map_err(|_| wide(span, method))?;
    Ok(count(n.ilog(base)))
}
