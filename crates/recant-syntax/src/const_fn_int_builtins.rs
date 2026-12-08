use crate::const_expr::ConstValue;
use crate::const_fn::invalid;
use crate::const_fn_builtins::{keys, mask, unsigned, value};
use crate::const_fn_scalar::{integer, parts};
use crate::types::ScalarType;
use recant_ast::diag::Diagnostic;
use recant_ast::span::Span;

fn untyped(bits: u64) -> ConstValue {
    match u32::try_from(bits) {
        Ok(n) => ConstValue::Word(n),
        Err(_) => ConstValue::Wide(bits),
    }
}

fn exponent(exp: &ConstValue, span: Span) -> Result<u32, Diagnostic> {
    let bad = || {
        invalid(
            span,
            "`.pow(exp)` requires a u32 exponent in 0..=4294967295",
        )
    };
    match parts(exp, span).map_err(|_| bad())? {
        (Some(ScalarType::U32 | ScalarType::Word) | None, _) => {
            u32::try_from(integer(exp, span)?).map_err(|_| bad())
        }
        _ => Err(bad()),
    }
}

pub(crate) fn pow(
    u: u64,
    w: u32,
    ty: Option<ScalarType>,
    exp: &ConstValue,
    span: Span,
) -> Result<ConstValue, Diagnostic> {
    let e = exponent(exp, span)?;
    if ty.is_none() {
        return u.checked_pow(e).map(untyped).ok_or_else(|| {
            invalid(
                span,
                "`.pow()` of an untyped integer overflows 64 bits; use a typed receiver",
            )
        });
    }
    Ok(value(ty, w, u.wrapping_pow(e) & mask(w)))
}

pub(crate) fn next_power(
    u: u64,
    w: u32,
    ty: Option<ScalarType>,
    span: Span,
) -> Result<ConstValue, Diagnostic> {
    let limit = if ty.is_some() { mask(w) } else { u64::MAX };
    match u.checked_next_power_of_two() {
        Some(p) if p <= limit => Ok(match ty {
            None => untyped(p),
            Some(_) => value(ty, w, p),
        }),
        _ => Err(invalid(
            span,
            "`.next_power_of_two()` overflows the receiver type",
        )),
    }
}

pub(crate) fn abs_diff(values: &[ConstValue], span: Span) -> Result<ConstValue, Diagnostic> {
    let (target, _, keys) = keys("abs_diff", values, span)?;
    let diff = (keys[0] - keys[1]).unsigned_abs();
    match target {
        Some(t) => {
            let w = t.width().unwrap_or(32);
            Ok(value(Some(unsigned(t)), w, diff as u64 & mask(w)))
        }
        None => u64::try_from(diff).map(untyped).map_err(|_| {
            invalid(
                span,
                "`.abs_diff()` of untyped integers exceeds 64 bits; use a typed receiver",
            )
        }),
    }
}
