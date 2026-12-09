use crate::const_expr::ConstValue;
use crate::const_fn_array_combinators::tuple;
use crate::const_fn_builtins::{extend, mask, scalar_receiver, value};
use crate::const_fn_check::ExprType;
use crate::const_fn_int_math::{integer_value, needs_type};
use crate::const_fn_scalar::{integer, parts};
use crate::const_fn_types::expect_scalar;
use crate::types::ScalarType;
use recant_ast::diag::Diagnostic;
use recant_ast::span::Span;

pub(crate) fn arity(method: &str) -> Option<usize> {
    matches!(
        method,
        "wrapping_shl"
            | "wrapping_shr"
            | "overflowing_shl"
            | "overflowing_shr"
            | "unbounded_shl"
            | "unbounded_shr"
    )
    .then_some(1)
}

fn flagged(method: &str) -> bool {
    method.starts_with("overflowing")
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
    if *receiver == ExprType::Unknown {
        return Ok(ExprType::Unknown);
    }
    expect_scalar(ScalarType::U32, &args[0], span)?;
    if flagged(method) {
        let low = ty.map_or(ConstValue::Word(0), |t| ConstValue::Scalar(t, 0));
        return Ok(ExprType::Aggregate(tuple(low, boolean(false))));
    }
    Ok(ty.map_or(ExprType::UntypedInt, ExprType::Scalar))
}

pub(crate) fn eval(
    span: Span,
    method: &str,
    values: &[ConstValue],
) -> Result<ConstValue, Diagnostic> {
    integer_value(&values[0], method, span)?;
    let (ty, bits) = match parts(&values[0], span)? {
        (Some(t), bits) => (Some(t), bits),
        (None, _) => {
            let n =
                u32::try_from(integer(&values[0], span)?).map_err(|_| needs_type(span, method))?;
            (None, u64::from(n))
        }
    };
    let n = crate::const_fn_generics::number(values[1].clone(), span)?;
    let w = ty.map_or(32, |t| t.width().unwrap_or(32));
    let u = bits & mask(w);
    let negative = ty.is_some_and(ScalarType::is_signed) && (extend(u, w) as i64) < 0;
    let left = method.ends_with("shl");
    let bits = if method.starts_with("unbounded") && n >= w {
        if negative && !left { mask(w) } else { 0 }
    } else if left {
        (u << (n % w)) & mask(w)
    } else if negative {
        ((extend(u, w) as i64) >> (n % w)) as u64 & mask(w)
    } else {
        u >> (n % w)
    };
    let low = match ty {
        Some(_) => value(ty, w, bits),
        None => ConstValue::Word(bits as u32),
    };
    Ok(if flagged(method) {
        tuple(low, boolean(n >= w))
    } else {
        low
    })
}
