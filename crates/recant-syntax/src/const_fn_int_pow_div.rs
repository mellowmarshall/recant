use crate::const_expr::ConstValue;
use crate::const_fn::invalid;
use crate::const_fn_array_combinators::tuple;
use crate::const_fn_builtins::{mask, scalar_receiver, unify, value};
use crate::const_fn_check::ExprType;
use crate::const_fn_int_builtins::exponent;
use crate::const_fn_int_math::{integer_value, needs_type};
use crate::const_fn_scalar::{coerce, parts};
use crate::const_fn_types::expect_scalar;
use crate::types::ScalarType;
use recant_ast::diag::Diagnostic;
use recant_ast::span::Span;

fn power(method: &str) -> bool {
    matches!(
        method,
        "wrapping_pow" | "saturating_pow" | "overflowing_pow"
    )
}

fn division(method: &str) -> bool {
    matches!(
        method,
        "wrapping_div" | "wrapping_rem" | "wrapping_div_euclid" | "wrapping_rem_euclid"
    )
}

pub(crate) fn arity(method: &str) -> Option<usize> {
    (power(method) || division(method)).then_some(1)
}

fn typed(span: Span, method: &str, ty: Option<ScalarType>) -> Result<ScalarType, Diagnostic> {
    ty.filter(|t| t.is_signed() || t.is_unsigned())
        .ok_or_else(|| needs_type(span, method))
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
    let ty = typed(span, method, ty)?;
    if division(method) {
        unify(span, method, Some(ty), args)?;
    } else {
        expect_scalar(ScalarType::U32, &args[0], span)?;
    }
    if method == "overflowing_pow" {
        return Ok(ExprType::Aggregate(tuple(
            ConstValue::Scalar(ty, 0),
            boolean(false),
        )));
    }
    Ok(ExprType::Scalar(ty))
}

macro_rules! at_width {
    ($ty:expr, $apply:ident, $($arg:expr),*) => {
        match $ty {
            ScalarType::I8 => $apply!(i8, $($arg),*),
            ScalarType::U8 => $apply!(u8, $($arg),*),
            ScalarType::I16 => $apply!(i16, $($arg),*),
            ScalarType::U16 => $apply!(u16, $($arg),*),
            ScalarType::I32 | ScalarType::Q16 => $apply!(i32, $($arg),*),
            ScalarType::I64 | ScalarType::Q32 => $apply!(i64, $($arg),*),
            ScalarType::U64 => $apply!(u64, $($arg),*),
            ScalarType::U32 | ScalarType::Word | ScalarType::Bool => $apply!(u32, $($arg),*),
        }
    };
}

macro_rules! raise {
    ($int:ty, $method:expr, $base:expr, $exp:expr) => {{
        let base = $base as $int;
        match $method {
            "wrapping_pow" => (base.wrapping_pow($exp) as u64, false),
            "saturating_pow" => (base.saturating_pow($exp) as u64, false),
            _ => {
                let (low, overflow) = base.overflowing_pow($exp);
                (low as u64, overflow)
            }
        }
    }};
}

macro_rules! divide {
    ($int:ty, $method:expr, $a:expr, $b:expr) => {{
        let (a, b) = ($a as $int, $b as $int);
        (match $method {
            "wrapping_div" => a.wrapping_div(b),
            "wrapping_rem" => a.wrapping_rem(b),
            "wrapping_div_euclid" => a.wrapping_div_euclid(b),
            _ => a.wrapping_rem_euclid(b),
        }) as u64
    }};
}

pub(crate) fn eval(
    span: Span,
    method: &str,
    values: &[ConstValue],
) -> Result<ConstValue, Diagnostic> {
    for v in values {
        integer_value(v, method, span)?;
    }
    let (ty, bits) = parts(&values[0], span)?;
    let ty = typed(span, method, ty)?;
    let w = ty.width().unwrap_or(32);
    if power(method) {
        let exp = exponent(method, &values[1], span)?;
        let (bits, overflow) = at_width!(ty, raise, method, bits, exp);
        let low = value(Some(ty), w, bits & mask(w));
        return Ok(if method == "overflowing_pow" {
            tuple(low, boolean(overflow))
        } else {
            low
        });
    }
    let (_, divisor) = parts(&coerce(ty, values[1].clone(), span)?, span)?;
    if divisor & mask(w) == 0 {
        return Err(invalid(
            span,
            format!("`.{method}()` with a zero divisor is undefined"),
        ));
    }
    let bits = at_width!(ty, divide, method, bits, divisor);
    Ok(value(Some(ty), w, bits & mask(w)))
}
