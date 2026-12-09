use crate::const_expr::ConstValue;
use crate::const_fn::invalid;
use crate::const_fn_array_combinators::tuple;
use crate::const_fn_builtins::{
    bool_receiver, extend, mask, not_unsigned, scalar_receiver, unify, value,
};
use crate::const_fn_check::ExprType;
use crate::const_fn_int_builtins::keys;
use crate::const_fn_scalar::{integer, parts};
use crate::types::ScalarType;
use recant_ast::diag::Diagnostic;
use recant_ast::span::Span;

pub(crate) fn arity(method: &str) -> Option<usize> {
    Some(match method {
        "overflowing_neg" => 0,
        "overflowing_add" | "overflowing_sub" | "overflowing_mul" => 1,
        "carrying_add" | "borrowing_sub" => 2,
        _ => return None,
    })
}

fn unsigned_only(method: &str) -> bool {
    matches!(method, "carrying_add" | "borrowing_sub")
}

fn flag_error(span: Span, method: &str) -> Diagnostic {
    let flag = if method == "carrying_add" {
        "carry"
    } else {
        "borrow"
    };
    invalid(
        span,
        format!("`.{method}(rhs, {flag})` requires a bool {flag}"),
    )
}

fn needs_type(span: Span, method: &str) -> Diagnostic {
    invalid(
        span,
        format!(
            "`.{method}()` needs a typed integer receiver for this value, such as `as i32` or `as u64`"
        ),
    )
}

fn boolean(flag: bool) -> ConstValue {
    ConstValue::Scalar(ScalarType::Bool, u64::from(flag))
}

pub(crate) fn check(
    span: Span,
    method: &str,
    receiver: &ExprType,
    args: &[ExprType],
) -> Result<ExprType, Diagnostic> {
    let ty = scalar_receiver(span, method, receiver)?;
    if unsigned_only(method) && ty.is_some_and(ScalarType::is_signed) {
        return Err(not_unsigned(span, method));
    }
    let (operands, flags) = args.split_at(args.len().min(1));
    if (flags.iter()).any(|f| !matches!(f, ExprType::Scalar(ScalarType::Bool) | ExprType::Unknown))
    {
        return Err(flag_error(span, method));
    }
    let ty = unify(span, method, ty, operands)?;
    if unsigned_only(method) && ty.is_some_and(ScalarType::is_signed) {
        return Err(not_unsigned(span, method));
    }
    if *receiver == ExprType::Unknown {
        return Ok(ExprType::Unknown);
    }
    let low = ty.map_or(ConstValue::Word(0), |t| ConstValue::Scalar(t, 0));
    Ok(ExprType::Aggregate(tuple(low, boolean(false))))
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

pub(crate) fn eval(
    span: Span,
    method: &str,
    values: &[ConstValue],
) -> Result<ConstValue, Diagnostic> {
    let (operands, flags) = values.split_at(values.len().min(2));
    for v in operands {
        integer_value(v, method, span)?;
    }
    let flag = match flags.first() {
        Some(ConstValue::Scalar(ScalarType::Bool, bit)) => i128::from(*bit != 0),
        Some(_) => return Err(flag_error(span, method)),
        None => 0,
    };
    if method == "overflowing_neg" {
        return negate(span, method, &values[0]);
    }
    let (target, _, keys) = keys(method, operands, span)?;
    let (a, b) = (keys[0], keys[1]);
    let signed = target.is_some_and(ScalarType::is_signed);
    if unsigned_only(method) && signed {
        return Err(not_unsigned(span, method));
    }
    let word = 0..=i128::from(u32::MAX);
    let w = match target {
        Some(t) => t.width().unwrap_or(32),
        None if word.contains(&a) && word.contains(&b) => 32,
        None => return Err(needs_type(span, method)),
    };
    let (exact, low) = match method {
        "overflowing_add" | "carrying_add" => (
            a.checked_add(b + flag),
            (a as u128).wrapping_add((b + flag) as u128),
        ),
        "overflowing_sub" | "borrowing_sub" => (
            a.checked_sub(b + flag),
            (a as u128).wrapping_sub((b + flag) as u128),
        ),
        _ => (a.checked_mul(b), (a as u128).wrapping_mul(b as u128)),
    };
    let (lo, hi) = if signed {
        (-(1i128 << (w - 1)), (1i128 << (w - 1)) - 1)
    } else {
        (0, i128::from(mask(w)))
    };
    let overflow = exact.is_none_or(|e| e < lo || e > hi);
    Ok(pair(target, w, low as u64 & mask(w), overflow))
}

fn pair(target: Option<ScalarType>, w: u32, bits: u64, overflow: bool) -> ConstValue {
    let low = match target {
        Some(_) => value(target, w, bits),
        None => ConstValue::Word(bits as u32),
    };
    tuple(low, boolean(overflow))
}

fn negate(span: Span, method: &str, receiver: &ConstValue) -> Result<ConstValue, Diagnostic> {
    let (target, bits) = match parts(receiver, span)? {
        (Some(t), bits) => (Some(t), bits),
        (None, _) => {
            let n =
                u32::try_from(integer(receiver, span)?).map_err(|_| needs_type(span, method))?;
            (None, u64::from(n))
        }
    };
    let w = target.map_or(32, |t| t.width().unwrap_or(32));
    let bits = bits & mask(w);
    let overflow = if target.is_some_and(ScalarType::is_signed) {
        extend(bits, w) as i64 == i64::MIN >> (64 - w)
    } else {
        bits != 0
    };
    Ok(pair(target, w, bits.wrapping_neg() & mask(w), overflow))
}
