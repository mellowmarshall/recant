use crate::const_expr::ConstValue;
use crate::const_fn::invalid;
use crate::const_fn_builtins::{bool_receiver, mask, not_unsigned, scalar_receiver, unify, value};
use crate::const_fn_check::ExprType;
use crate::const_fn_int_builtins::{keys, untyped};
use crate::const_fn_scalar::{integer, parts};
use crate::types::ScalarType;
use recant_ast::diag::Diagnostic;
use recant_ast::span::Span;

pub(crate) fn arity(method: &str) -> Option<usize> {
    Some(match method {
        "wrapping_neg" => 0,
        "wrapping_add" | "wrapping_sub" | "wrapping_mul" | "saturating_add" | "saturating_sub"
        | "saturating_mul" | "div_ceil" | "next_multiple_of" => 1,
        _ => return None,
    })
}

fn unsigned_only(method: &str) -> bool {
    matches!(method, "div_ceil" | "next_multiple_of")
}

fn width(t: ScalarType) -> u32 {
    t.width().unwrap_or(32)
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
    if *receiver == ExprType::Unknown {
        return Ok(ExprType::Unknown);
    }
    let ty = unify(span, method, ty, args)?;
    if unsigned_only(method) && ty.is_some_and(ScalarType::is_signed) {
        return Err(not_unsigned(span, method));
    }
    Ok(ty.map_or(ExprType::UntypedInt, ExprType::Scalar))
}

pub(crate) fn integer_value(
    value: &ConstValue,
    method: &str,
    span: Span,
) -> Result<(), Diagnostic> {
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

pub(crate) fn needs_type(span: Span, method: &str) -> Diagnostic {
    invalid(
        span,
        format!(
            "`.{method}()` needs a typed integer receiver for this value, such as `as i32` or `as u64`"
        ),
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
    if method == "wrapping_neg" {
        return negate(span, method, &values[0]);
    }
    let (target, _, keys) = keys(method, values, span)?;
    let (a, b) = (keys[0], keys[1]);
    if unsigned_only(method) {
        return divide(span, method, target, a, b);
    }
    let w = match target {
        Some(t) => width(t),
        None if (0..=i128::from(u32::MAX)).contains(&a)
            && (0..=i128::from(u32::MAX)).contains(&b) =>
        {
            32
        }
        None => return Err(needs_type(span, method)),
    };
    let bits = match method {
        "wrapping_add" | "wrapping_sub" | "wrapping_mul" => wrap(method, a, b) as u64 & mask(w),
        _ => saturate(method, target.is_some_and(ScalarType::is_signed), w, a, b),
    };
    Ok(match target {
        Some(_) => value(target, w, bits),
        None => ConstValue::Word(bits as u32),
    })
}

fn negate(span: Span, method: &str, receiver: &ConstValue) -> Result<ConstValue, Diagnostic> {
    match parts(receiver, span)? {
        (Some(t), bits) => {
            let w = width(t);
            Ok(value(Some(t), w, bits.wrapping_neg() & mask(w)))
        }
        (None, _) => {
            let n =
                u32::try_from(integer(receiver, span)?).map_err(|_| needs_type(span, method))?;
            Ok(ConstValue::Word(n.wrapping_neg()))
        }
    }
}

fn wrap(method: &str, a: i128, b: i128) -> u128 {
    let (a, b) = (a as u128, b as u128);
    match method {
        "wrapping_add" => a.wrapping_add(b),
        "wrapping_sub" => a.wrapping_sub(b),
        _ => a.wrapping_mul(b),
    }
}

fn saturate(method: &str, signed: bool, w: u32, a: i128, b: i128) -> u64 {
    if signed {
        let (lo, hi) = (-(1i128 << (w - 1)), (1i128 << (w - 1)) - 1);
        let exact = match method {
            "saturating_add" => a + b,
            "saturating_sub" => a - b,
            _ => a * b,
        };
        return (exact.clamp(lo, hi) as i64 as u64) & mask(w);
    }
    let (a, b) = (a as u128, b as u128);
    let exact = match method {
        "saturating_add" => a.saturating_add(b),
        "saturating_sub" => a.saturating_sub(b),
        _ => a.saturating_mul(b),
    };
    exact.min(u128::from(mask(w))) as u64
}

fn divide(
    span: Span,
    method: &str,
    target: Option<ScalarType>,
    a: i128,
    b: i128,
) -> Result<ConstValue, Diagnostic> {
    if target.is_some_and(ScalarType::is_signed) {
        return Err(not_unsigned(span, method));
    }
    if a < 0 || b < 0 {
        return Err(invalid(
            span,
            format!("`.{method}()` requires non-negative operands"),
        ));
    }
    let range = || {
        invalid(
            span,
            format!(
                "`.{method}()` of an untyped integer wider than 64 bits needs a typed receiver"
            ),
        )
    };
    let a = u64::try_from(a).map_err(|_| range())?;
    let b = u64::try_from(b).map_err(|_| range())?;
    if b == 0 {
        return Err(invalid(
            span,
            format!("`.{method}()` with a zero divisor is undefined"),
        ));
    }
    let w = target.map_or(64, width);
    let result = if method == "div_ceil" {
        Some(a.div_ceil(b))
    } else {
        a.checked_next_multiple_of(b).filter(|r| *r <= mask(w))
    };
    let result = result
        .ok_or_else(|| invalid(span, format!("`.{method}()` overflows the receiver type")))?;
    Ok(match target {
        Some(_) => value(target, w, result),
        None => untyped(result),
    })
}
