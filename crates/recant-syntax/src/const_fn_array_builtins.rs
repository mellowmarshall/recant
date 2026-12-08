use crate::const_eq::values_equal;
use crate::const_expr::ConstValue;
use crate::const_fn::invalid;
use crate::const_fn_check::{ExprType, value_type};
use crate::const_fn_scalar::{integer, parts};
use crate::const_record_reads::elements;
use crate::types::ScalarType;
use recant_ast::diag::Diagnostic;
use recant_ast::span::Span;

pub(crate) fn is_array_method(method: &str) -> bool {
    matches!(
        method,
        "first" | "last" | "reverse" | "contains" | "count" | "sum" | "starts_with" | "ends_with"
    )
}

fn receiver_error(span: Span, method: &str) -> Diagnostic {
    invalid(
        span,
        format!("`.{method}()` requires a constant array or byte string receiver"),
    )
}

fn element_type(receiver: &ExprType, span: Span) -> Result<Option<ExprType>, Diagnostic> {
    match receiver {
        ExprType::Aggregate(ConstValue::SymbolicArray(element, _)) => Ok(Some(value_type(element))),
        ExprType::Aggregate(value @ (ConstValue::Array(..) | ConstValue::RecordArray(_))) => {
            Ok(elements(value, span)?.first().map(value_type))
        }
        _ => Ok(None),
    }
}

fn byte_argument(arg: &ExprType, span: Span, method: &str) -> Result<(), Diagnostic> {
    match arg {
        ExprType::Scalar(ScalarType::U8 | ScalarType::Word)
        | ExprType::UntypedInt
        | ExprType::Unknown => Ok(()),
        _ => Err(invalid(
            span,
            format!("byte string `.{method}()` requires a u8 argument"),
        )),
    }
}

fn sum_type(element: &ExprType, span: Span) -> Result<ExprType, Diagnostic> {
    match element {
        ExprType::Scalar(t) if *t != ScalarType::Bool => Ok(element.clone()),
        ExprType::UntypedInt | ExprType::Unknown => Ok(element.clone()),
        _ => Err(invalid(span, "`.sum()` requires an integer array receiver")),
    }
}

pub(crate) fn check(
    span: Span,
    method: &str,
    receiver: &ExprType,
    args: &[ExprType],
) -> Result<ExprType, Diagnostic> {
    if *receiver == ExprType::Unknown {
        return Ok(match method {
            "contains" | "starts_with" | "ends_with" => ExprType::Scalar(ScalarType::Bool),
            "count" => ExprType::Scalar(ScalarType::U32),
            _ => ExprType::Unknown,
        });
    }
    let bool = ExprType::Scalar(ScalarType::Bool);
    if *receiver == ExprType::Bytes {
        return match method {
            "first" | "last" => Ok(ExprType::Scalar(ScalarType::U8)),
            "reverse" => Ok(ExprType::Bytes),
            "contains" | "count" => {
                byte_argument(&args[0], span, method)?;
                Ok(if method == "count" {
                    ExprType::Scalar(ScalarType::U32)
                } else {
                    bool
                })
            }
            "starts_with" | "ends_with" => match args[0] {
                ExprType::Bytes | ExprType::Unknown => Ok(bool),
                _ => Err(invalid(
                    span,
                    format!("byte string `.{method}()` requires a byte string argument"),
                )),
            },
            _ => Err(invalid(span, "`.sum()` requires an integer array receiver")),
        };
    }
    let element = element_type(receiver, span)?.ok_or_else(|| receiver_error(span, method))?;
    match method {
        "first" | "last" => Ok(element),
        "reverse" => Ok(receiver.clone()),
        "sum" => sum_type(&element, span),
        "contains" | "count" => {
            crate::const_fn_records::expect(&element, &args[0], span)?;
            Ok(if method == "count" {
                ExprType::Scalar(ScalarType::U32)
            } else {
                bool
            })
        }
        _ => {
            if args[0] == ExprType::Unknown {
                return Ok(bool);
            }
            let other = element_type(&args[0], span)?.ok_or_else(|| {
                invalid(
                    span,
                    format!("array `.{method}()` requires an array argument"),
                )
            })?;
            crate::const_fn_records::expect(&element, &other, span)
                .or_else(|_| crate::const_fn_records::expect(&other, &element, span))?;
            Ok(bool)
        }
    }
}

fn byte(value: &ConstValue, span: Span, method: &str) -> Result<u8, Diagnostic> {
    let bad = || {
        invalid(
            span,
            format!("byte string `.{method}()` requires a u8 argument"),
        )
    };
    match parts(value, span).map_err(|_| bad())? {
        (Some(ScalarType::U8), bits) => Ok(bits as u8),
        (Some(ScalarType::Word) | None, _) => {
            u8::try_from(integer(value, span)?).map_err(|_| bad())
        }
        _ => Err(bad()),
    }
}

fn bytes_of(value: &ConstValue, span: Span, method: &str) -> Result<Vec<u8>, Diagnostic> {
    match value {
        ConstValue::Bytes(bytes) => Ok(bytes.to_vec()),
        _ => Err(invalid(
            span,
            format!("byte string `.{method}()` requires a byte string argument"),
        )),
    }
}

fn eval_bytes(
    span: Span,
    method: &str,
    bytes: &[u8],
    arg: Option<&ConstValue>,
) -> Result<ConstValue, Diagnostic> {
    let flag = |b: bool| ConstValue::Scalar(ScalarType::Bool, u64::from(b));
    match method {
        "first" | "last" => {
            let pick = if method == "first" {
                bytes.first()
            } else {
                bytes.last()
            };
            pick.map(|b| ConstValue::Scalar(ScalarType::U8, u64::from(*b)))
                .ok_or_else(|| {
                    invalid(
                        span,
                        format!("cannot take .{method}() of an empty byte string"),
                    )
                })
        }
        "reverse" => Ok(ConstValue::Bytes(
            bytes.iter().rev().copied().collect::<Vec<_>>().into(),
        )),
        "contains" | "count" => {
            let needle = byte(
                arg.ok_or_else(|| receiver_error(span, method))?,
                span,
                method,
            )?;
            let n = bytes.iter().filter(|b| **b == needle).count();
            Ok(if method == "count" {
                ConstValue::Scalar(ScalarType::U32, n as u64)
            } else {
                flag(n > 0)
            })
        }
        "starts_with" | "ends_with" => {
            let other = bytes_of(
                arg.ok_or_else(|| receiver_error(span, method))?,
                span,
                method,
            )?;
            Ok(flag(if method == "starts_with" {
                bytes.starts_with(&other)
            } else {
                bytes.ends_with(&other)
            }))
        }
        _ => Err(invalid(span, "`.sum()` requires an integer array receiver")),
    }
}

fn reversed(value: &ConstValue) -> ConstValue {
    match value {
        ConstValue::Array(ty, words, dims) => {
            let stride = words.len() / dims[0].max(1) as usize;
            let words = words
                .chunks(stride.max(1))
                .rev()
                .flatten()
                .copied()
                .collect::<Vec<_>>();
            ConstValue::Array(*ty, words.into(), dims.clone())
        }
        ConstValue::RecordArray(items) => {
            ConstValue::RecordArray(items.iter().rev().cloned().collect::<Vec<_>>().into())
        }
        other => other.clone(),
    }
}

fn sum(items: &[ConstValue], span: Span) -> Result<ConstValue, Diagnostic> {
    let mut ty = None;
    let mut total: u64 = 0;
    for item in items {
        match parts(item, span) {
            Ok((Some(ScalarType::Bool), _)) | Err(_) => {
                return Err(invalid(span, "`.sum()` requires an integer array receiver"));
            }
            Ok((t, _)) => {
                ty = ty.or(t);
                total = total.wrapping_add(integer(item, span)? as u64);
            }
        }
    }
    let Some(t) = ty else {
        return Ok(if total <= u64::from(u32::MAX) {
            ConstValue::Word(total as u32)
        } else {
            ConstValue::Wide(total)
        });
    };
    let w = t.width().unwrap_or(32);
    let bits = total & (u64::MAX >> (64 - w));
    let bits = if t.is_signed() {
        (((bits << (64 - w)) as i64) >> (64 - w)) as u64
    } else {
        bits
    };
    Ok(ConstValue::Scalar(
        t,
        if t.is_wide() {
            bits
        } else {
            bits as u32 as u64
        },
    ))
}

fn matches_all(
    items: &[ConstValue],
    needle: &ConstValue,
    span: Span,
) -> Result<Vec<bool>, Diagnostic> {
    items
        .iter()
        .map(|item| values_equal(item, needle, span))
        .collect()
}

fn affix(
    items: &[ConstValue],
    other: &ConstValue,
    method: &str,
    span: Span,
) -> Result<bool, Diagnostic> {
    let other = match other {
        ConstValue::Array(..) | ConstValue::RecordArray(_) => elements(other, span)?,
        _ => {
            return Err(invalid(
                span,
                format!("array `.{method}()` requires an array argument"),
            ));
        }
    };
    for item in &other {
        values_equal(&items[0], item, span)?;
    }
    if other.len() > items.len() {
        return Ok(false);
    }
    let start = if method == "starts_with" {
        0
    } else {
        items.len() - other.len()
    };
    let mut same = true;
    for (left, right) in items[start..].iter().zip(&other) {
        same &= values_equal(left, right, span)?;
    }
    Ok(same)
}

pub(crate) fn eval(
    span: Span,
    method: &str,
    receiver: &ConstValue,
    arg: Option<&ConstValue>,
) -> Result<ConstValue, Diagnostic> {
    if let ConstValue::Bytes(bytes) = receiver {
        return eval_bytes(span, method, bytes, arg);
    }
    if !matches!(receiver, ConstValue::Array(..) | ConstValue::RecordArray(_)) {
        return Err(receiver_error(span, method));
    }
    let items = elements(receiver, span)?;
    let flag = |b: bool| ConstValue::Scalar(ScalarType::Bool, u64::from(b));
    let arg = || arg.ok_or_else(|| receiver_error(span, method));
    match method {
        "first" => items
            .first()
            .cloned()
            .ok_or_else(|| receiver_error(span, method)),
        "last" => items
            .last()
            .cloned()
            .ok_or_else(|| receiver_error(span, method)),
        "reverse" => Ok(reversed(receiver)),
        "sum" => sum(&items, span),
        "contains" => Ok(flag(matches_all(&items, arg()?, span)?.contains(&true))),
        "count" => {
            let n = matches_all(&items, arg()?, span)?
                .into_iter()
                .filter(|b| *b)
                .count();
            Ok(ConstValue::Scalar(ScalarType::U32, n as u64))
        }
        _ => Ok(flag(affix(&items, arg()?, method, span)?)),
    }
}
