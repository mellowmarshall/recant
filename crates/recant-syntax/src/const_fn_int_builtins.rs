use crate::const_expr::ConstValue;
use crate::const_fn::invalid;
use crate::const_fn_builtins::{bool_receiver, extend, mask, unsigned, value};
use crate::const_fn_check::ExprType;
use crate::const_fn_scalar::{coerce, integer, parts};
use crate::types::ScalarType;
use recant_ast::diag::Diagnostic;
use recant_ast::span::Span;

pub(crate) fn untyped(bits: u64) -> ConstValue {
    match u32::try_from(bits) {
        Ok(n) => ConstValue::Word(n),
        Err(_) => ConstValue::Wide(bits),
    }
}

pub(crate) fn exponent(method: &str, exp: &ConstValue, span: Span) -> Result<u32, Diagnostic> {
    let bad = || {
        invalid(
            span,
            format!("`.{method}(exp)` requires a u32 exponent in 0..=4294967295"),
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
    let e = exponent("pow", exp, span)?;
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

pub(crate) type Keys = (Option<ScalarType>, Vec<ConstValue>, Vec<i128>);

pub(crate) fn keys(method: &str, values: &[ConstValue], span: Span) -> Result<Keys, Diagnostic> {
    let mut target = None;
    for v in values {
        match parts(v, span)? {
            (Some(ScalarType::Bool), _) => return Err(bool_receiver(span, method)),
            (Some(t), _) if target.is_none() => target = Some(t),
            _ => {}
        }
    }
    let values = values
        .iter()
        .map(|v| match target {
            Some(t) => coerce(t, v.clone(), span),
            None => Ok(v.clone()),
        })
        .collect::<Result<Vec<_>, _>>()?;
    let keys = values
        .iter()
        .map(|v| match target {
            Some(t) => {
                let w = t.width().unwrap_or(32);
                let (_, bits) = parts(v, span)?;
                let u = bits & mask(w);
                Ok(if t.is_signed() {
                    i128::from(extend(u, w) as i64)
                } else {
                    i128::from(u)
                })
            }
            None => integer(v, span),
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok((target, values, keys))
}

pub(crate) fn order(
    method: &str,
    values: &[ConstValue],
    span: Span,
) -> Result<ConstValue, Diagnostic> {
    let (target, values, keys) = keys(method, values, span)?;
    let pick = match method {
        "min" => usize::from(keys[1] < keys[0]),
        "max" => usize::from(keys[1] > keys[0]),
        _ => {
            if keys[1] > keys[2] {
                return Err(invalid(span, "`.clamp(lo, hi)` requires lo <= hi"));
            }
            if keys[0] < keys[1] {
                1
            } else if keys[0] > keys[2] {
                2
            } else {
                0
            }
        }
    };
    if let Some(t) = target {
        let w = t.width().unwrap_or(32);
        let (_, bits) = parts(&values[pick], span)?;
        Ok(value(Some(t), w, bits & mask(w)))
    } else {
        Ok(values[pick].clone())
    }
}

fn byte_error(span: Span, method: &str) -> Diagnostic {
    invalid(
        span,
        format!("`.{method}()` requires an integer scalar receiver"),
    )
}

fn byte_count(ty: ScalarType) -> u32 {
    ty.width().unwrap_or(32) / 8
}

fn byte_array(n: u32, words: Vec<u64>) -> ConstValue {
    ConstValue::Array(ScalarType::U8, words.into(), vec![n])
}

pub(crate) fn bytes_type(
    span: Span,
    method: &str,
    receiver: &ExprType,
) -> Result<ExprType, Diagnostic> {
    let n = match receiver {
        ExprType::Unknown => return Ok(ExprType::Unknown),
        ExprType::Scalar(ScalarType::Bool) => return Err(bool_receiver(span, method)),
        ExprType::Scalar(t) => byte_count(*t),
        ExprType::UntypedInt => 4,
        _ => return Err(byte_error(span, method)),
    };
    Ok(ExprType::Aggregate(byte_array(n, vec![0; n as usize])))
}

pub(crate) fn to_bytes(
    span: Span,
    method: &str,
    receiver: &ConstValue,
) -> Result<ConstValue, Diagnostic> {
    if !matches!(
        receiver,
        ConstValue::Scalar(..) | ConstValue::Integer(_) | ConstValue::Word(_) | ConstValue::Wide(_)
    ) {
        return Err(byte_error(span, method));
    }
    let (n, bits) = match parts(receiver, span)? {
        (Some(ScalarType::Bool), _) => return Err(bool_receiver(span, method)),
        (Some(t), bits) => (byte_count(t), bits),
        (None, _) => {
            let v = integer(receiver, span)?;
            if v < i128::from(i32::MIN) || v > i128::from(u32::MAX) {
                return Err(invalid(
                    span,
                    format!(
                        "`.{method}()` of an untyped integer wider than 32 bits needs a cast such as `as u64`"
                    ),
                ));
            }
            (4, u64::from(v as u32))
        }
    };
    let mut words = bits.to_le_bytes()[..n as usize]
        .iter()
        .map(|b| u64::from(*b))
        .collect::<Vec<_>>();
    if method == "to_be_bytes" {
        words.reverse();
    }
    Ok(byte_array(n, words))
}
