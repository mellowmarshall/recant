use crate::const_expr::ConstValue;
use crate::const_fn::invalid;
use crate::const_fn_check::ExprType;
use crate::const_fn_scalar::{coerce, integer, parts};
use crate::const_fn_types::expect_scalar;
use crate::types::ScalarType;
use recant_ast::ast::Name;
use recant_ast::diag::Diagnostic;
use recant_ast::span::Span;

pub(crate) fn applies(receiver: &ExprType) -> bool {
    !matches!(
        receiver,
        ExprType::Tag(_) | ExprType::Aggregate(ConstValue::Record(..))
    )
}

pub(crate) fn applies_value(receiver: &ConstValue) -> bool {
    !matches!(receiver, ConstValue::Tag(..) | ConstValue::Record(..))
}

fn arity(method: &str) -> Option<usize> {
    Some(match method {
        "count_ones" | "count_zeros" | "leading_zeros" | "trailing_zeros" | "reverse_bits"
        | "swap_bytes" | "abs" | "len" => 0,
        "rotate_left" | "rotate_right" | "min" | "max" => 1,
        "clamp" => 2,
        _ => return None,
    })
}

fn method(name: &Name, turbofish: bool, extra: usize) -> Result<&str, Diagnostic> {
    let method = name.text.trim_start_matches('.');
    if turbofish {
        return Err(invalid(
            name.span,
            format!("built-in method `.{method}` takes no const arguments"),
        ));
    }
    let expected = arity(method).ok_or_else(|| {
        invalid(
            name.span,
            format!("unknown built-in const method `.{method}`"),
        )
    })?;
    if extra != expected {
        return Err(invalid(
            name.span,
            format!("built-in method `.{method}` expects {expected} argument(s), found {extra}"),
        ));
    }
    Ok(method)
}

fn counting(method: &str) -> bool {
    matches!(
        method,
        "count_ones" | "count_zeros" | "leading_zeros" | "trailing_zeros"
    )
}

fn ordering(method: &str) -> bool {
    matches!(method, "min" | "max" | "clamp")
}

fn bool_receiver(span: Span, method: &str) -> Diagnostic {
    invalid(
        span,
        format!("built-in method `.{method}` requires an integer receiver, not bool"),
    )
}

fn not_signed(span: Span) -> Diagnostic {
    invalid(
        span,
        "`.abs()` requires a signed i8, i16, i32, or i64 receiver",
    )
}

pub(crate) fn check(
    name: &Name,
    turbofish: bool,
    receiver: &ExprType,
    args: &[ExprType],
) -> Result<ExprType, Diagnostic> {
    let span = name.span;
    let method = method(name, turbofish, args.len())?;
    if method == "len" {
        return match receiver {
            ExprType::Aggregate(
                ConstValue::Array(..) | ConstValue::RecordArray(_) | ConstValue::SymbolicArray(..),
            )
            | ExprType::Bytes
            | ExprType::Unknown => Ok(ExprType::Scalar(ScalarType::U32)),
            _ => Err(invalid(
                span,
                "`.len()` requires a constant array or byte string receiver",
            )),
        };
    }
    let mut ty = match receiver {
        ExprType::Scalar(ScalarType::Bool) => return Err(bool_receiver(span, method)),
        ExprType::Scalar(t) => Some(*t),
        ExprType::UntypedInt | ExprType::Unknown => None,
        _ => {
            return Err(invalid(
                span,
                format!("built-in method `.{method}` requires an integer scalar receiver"),
            ));
        }
    };
    if counting(method) {
        return Ok(ExprType::Scalar(ScalarType::U32));
    }
    if *receiver == ExprType::Unknown {
        return Ok(ExprType::Unknown);
    }
    match method {
        "rotate_left" | "rotate_right" => expect_scalar(ScalarType::U32, &args[0], span)?,
        "abs" if !ty.is_some_and(ScalarType::is_signed) => return Err(not_signed(span)),
        _ if ordering(method) => {
            for arg in args {
                match (arg, ty) {
                    (ExprType::Scalar(ScalarType::Bool), _) => {
                        return Err(bool_receiver(span, method));
                    }
                    (ExprType::Scalar(t), None) => ty = Some(*t),
                    (_, Some(t)) => expect_scalar(t, arg, span)?,
                    (ExprType::UntypedInt | ExprType::Unknown, None) => {}
                    _ => return Err(invalid(span, "expected a constant scalar")),
                }
            }
        }
        _ => {}
    }
    Ok(ty.map_or(ExprType::UntypedInt, ExprType::Scalar))
}

pub(crate) fn eval(
    name: &Name,
    turbofish: bool,
    values: &[ConstValue],
) -> Result<ConstValue, Diagnostic> {
    let span = name.span;
    let method = method(name, turbofish, values.len() - 1)?;
    let receiver = &values[0];
    if method == "len" {
        let n = match receiver {
            ConstValue::Array(_, _, dims) => dims.first().copied().unwrap_or(0),
            ConstValue::RecordArray(items) => items.len() as u32,
            ConstValue::Bytes(bytes) => bytes.len() as u32,
            _ => {
                return Err(invalid(
                    span,
                    "`.len()` requires a constant array or byte string receiver",
                ));
            }
        };
        return Ok(ConstValue::Scalar(ScalarType::U32, n.into()));
    }
    if ordering(method) {
        return order(method, values, span);
    }
    let (ty, u, w) = operand(receiver, method, span)?;
    let bits = match method {
        "count_ones" => return Ok(count(u.count_ones())),
        "count_zeros" => return Ok(count(w - u.count_ones())),
        "leading_zeros" => return Ok(count(u.leading_zeros() - (64 - w))),
        "trailing_zeros" => return Ok(count(if u == 0 { w } else { u.trailing_zeros() })),
        "reverse_bits" => u.reverse_bits() >> (64 - w),
        "swap_bytes" => u.swap_bytes() >> (64 - w),
        "rotate_left" | "rotate_right" => {
            let n = crate::const_fn_generics::number(values[1].clone(), span)? % w;
            let n = if method == "rotate_left" {
                n
            } else {
                (w - n) % w
            };
            if n == 0 {
                u
            } else {
                ((u << n) | (u >> (w - n))) & mask(w)
            }
        }
        _ => {
            if !ty.is_some_and(ScalarType::is_signed) {
                return Err(not_signed(span));
            }
            let s = extend(u, w) as i64;
            if s == i64::MIN >> (64 - w) {
                return Err(invalid(span, "`.abs()` of the signed minimum overflows"));
            }
            s.unsigned_abs()
        }
    };
    Ok(value(ty, w, bits))
}

fn count(n: u32) -> ConstValue {
    ConstValue::Scalar(ScalarType::U32, n.into())
}

fn mask(w: u32) -> u64 {
    u64::MAX >> (64 - w)
}

fn extend(u: u64, w: u32) -> u64 {
    (((u << (64 - w)) as i64) >> (64 - w)) as u64
}

fn operand(
    value: &ConstValue,
    method: &str,
    span: Span,
) -> Result<(Option<ScalarType>, u64, u32), Diagnostic> {
    if !matches!(
        value,
        ConstValue::Scalar(..) | ConstValue::Integer(_) | ConstValue::Word(_) | ConstValue::Wide(_)
    ) {
        return Err(invalid(
            span,
            format!("built-in method `.{method}` requires an integer scalar receiver"),
        ));
    }
    match parts(value, span)? {
        (Some(ScalarType::Bool), _) => Err(bool_receiver(span, method)),
        (Some(t), bits) => {
            let w = t.width().unwrap_or(32);
            Ok((Some(t), bits & mask(w), w))
        }
        (None, _) => {
            let n = integer(value, span)?;
            if let Ok(n) = u32::try_from(n) {
                Ok((None, n.into(), 32))
            } else if let Ok(n) = u64::try_from(n) {
                Ok((None, n, 64))
            } else {
                Err(invalid(
                    span,
                    format!("built-in method `.{method}` needs a typed receiver for this value"),
                ))
            }
        }
    }
}

fn value(ty: Option<ScalarType>, w: u32, bits: u64) -> ConstValue {
    match ty {
        None if w == 64 => ConstValue::Wide(bits),
        None => ConstValue::Word(bits as u32),
        Some(t) => {
            let bits = if t.is_signed() { extend(bits, w) } else { bits };
            ConstValue::Scalar(
                t,
                if t.is_wide() {
                    bits
                } else {
                    bits as u32 as u64
                },
            )
        }
    }
}

fn order(method: &str, values: &[ConstValue], span: Span) -> Result<ConstValue, Diagnostic> {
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
