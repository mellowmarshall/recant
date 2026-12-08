use crate::const_expr::ConstValue;
use crate::const_fn::invalid;
use crate::const_fn_check::{ExprType, value_type};
use crate::const_fn_int_builtins::keys;
use crate::const_fn_types::expect_scalar;
use crate::const_record_reads::elements;
use crate::types::ScalarType;
use recant_ast::diag::Diagnostic;
use recant_ast::span::Span;

pub(crate) fn is_sequence(receiver: &ExprType) -> bool {
    matches!(
        receiver,
        ExprType::Bytes
            | ExprType::Aggregate(
                ConstValue::Array(..) | ConstValue::RecordArray(_) | ConstValue::SymbolicArray(..)
            )
    )
}

pub(crate) fn is_sequence_value(receiver: &ConstValue) -> bool {
    matches!(
        receiver,
        ConstValue::Bytes(_)
            | ConstValue::Array(..)
            | ConstValue::RecordArray(_)
            | ConstValue::SymbolicArray(..)
    )
}

pub(crate) fn claims(method: &str, sequence: bool) -> bool {
    matches!(method, "sort" | "is_sorted" | "product")
        || sequence && matches!(method, "rotate_left" | "rotate_right" | "min" | "max")
}

fn integer_error(span: Span, method: &str) -> Diagnostic {
    let what = if method == "product" {
        "an integer array"
    } else {
        "an integer array or byte string"
    };
    invalid(span, format!("`.{method}()` requires {what} receiver"))
}

fn element(receiver: &ConstValue, span: Span) -> Result<Option<ExprType>, Diagnostic> {
    match receiver {
        ConstValue::SymbolicArray(element, _) => Ok(Some(value_type(element))),
        _ => Ok(elements(receiver, span)?.first().map(value_type)),
    }
}

fn integer_element(
    element: Option<ExprType>,
    span: Span,
    method: &str,
) -> Result<ExprType, Diagnostic> {
    match element {
        Some(ty @ (ExprType::UntypedInt | ExprType::Unknown)) => Ok(ty),
        Some(ExprType::Scalar(t)) if t != ScalarType::Bool => Ok(ExprType::Scalar(t)),
        _ => Err(integer_error(span, method)),
    }
}

pub(crate) fn check(
    span: Span,
    method: &str,
    receiver: &ExprType,
    args: &[ExprType],
) -> Result<ExprType, Diagnostic> {
    if *receiver == ExprType::Unknown {
        return Ok(if method == "is_sorted" {
            ExprType::Scalar(ScalarType::Bool)
        } else {
            ExprType::Unknown
        });
    }
    if matches!(method, "rotate_left" | "rotate_right") {
        expect_scalar(ScalarType::U32, &args[0], span)?;
        return Ok(receiver.clone());
    }
    let element = match receiver {
        ExprType::Bytes if method == "product" => return Err(integer_error(span, method)),
        ExprType::Bytes => ExprType::Scalar(ScalarType::U8),
        ExprType::Aggregate(value) if is_sequence(receiver) => {
            integer_element(element(value, span)?, span, method)?
        }
        _ => return Err(integer_error(span, method)),
    };
    Ok(match method {
        "sort" => receiver.clone(),
        "is_sorted" => ExprType::Scalar(ScalarType::Bool),
        _ => element,
    })
}

fn rotate(receiver: &ConstValue, method: &str, k: u32) -> ConstValue {
    fn turn<T: Clone>(items: &[T], step: usize, left: bool) -> Vec<T> {
        let mut items = items.to_vec();
        if !items.is_empty() {
            let n = step % items.len();
            if left {
                items.rotate_left(n);
            } else {
                items.rotate_right(n);
            }
        }
        items
    }
    let (k, left) = (k as usize, method == "rotate_left");
    match receiver {
        ConstValue::Bytes(bytes) => ConstValue::Bytes(turn(bytes, k, left).into()),
        ConstValue::RecordArray(items) => ConstValue::RecordArray(turn(items, k, left).into()),
        ConstValue::Array(ty, words, dims) => {
            let rows = dims.first().copied().unwrap_or(0) as usize;
            let stride = words.len().checked_div(rows).unwrap_or(0);
            let words = if rows == 0 {
                words.to_vec()
            } else {
                turn(words, (k % rows) * stride, left)
            };
            ConstValue::Array(*ty, words.into(), dims.clone())
        }
        other => other.clone(),
    }
}

fn scalars(receiver: &ConstValue, method: &str, span: Span) -> Result<Vec<ConstValue>, Diagnostic> {
    let items = match receiver {
        ConstValue::Bytes(_) if method == "product" => return Err(integer_error(span, method)),
        ConstValue::Bytes(bytes) => bytes
            .iter()
            .map(|b| ConstValue::Scalar(ScalarType::U8, u64::from(*b)))
            .collect(),
        ConstValue::Array(..) | ConstValue::RecordArray(_) => elements(receiver, span)?,
        _ => return Err(integer_error(span, method)),
    };
    let integer = |item: &ConstValue| match item {
        ConstValue::Scalar(t, _) => *t != ScalarType::Bool,
        ConstValue::Integer(_) | ConstValue::Word(_) | ConstValue::Wide(_) => true,
        _ => false,
    };
    if !items.iter().all(integer) {
        return Err(integer_error(span, method));
    }
    Ok(items)
}

fn product(items: &[ConstValue], span: Span) -> Result<ConstValue, Diagnostic> {
    let mut ty = None;
    let mut total: u64 = 1;
    for item in items {
        let (t, _) = crate::const_fn_scalar::parts(item, span)?;
        ty = ty.or(t);
        total = total.wrapping_mul(crate::const_fn_scalar::integer(item, span)? as u64);
    }
    match ty {
        Some(t) => {
            let w = t.width().unwrap_or(32);
            Ok(crate::const_fn_builtins::value(
                Some(t),
                w,
                total & crate::const_fn_builtins::mask(w),
            ))
        }
        None => Ok(u32::try_from(total).map_or(ConstValue::Wide(total), ConstValue::Word)),
    }
}

pub(crate) fn eval(
    span: Span,
    method: &str,
    receiver: &ConstValue,
    arg: Option<&ConstValue>,
) -> Result<ConstValue, Diagnostic> {
    if matches!(method, "rotate_left" | "rotate_right") {
        let count = arg.ok_or_else(|| integer_error(span, method))?.clone();
        let k = crate::const_fn_generics::number(count, span)?;
        return Ok(rotate(receiver, method, k));
    }
    let items = scalars(receiver, method, span)?;
    if method == "product" {
        return product(&items, span);
    }
    let (_, values, keys) = keys(method, &items, span)?;
    match method {
        "is_sorted" => Ok(ConstValue::Scalar(
            ScalarType::Bool,
            u64::from(keys.windows(2).all(|pair| pair[0] <= pair[1])),
        )),
        "min" | "max" => {
            let pick = (0..keys.len()).reduce(|best, i| {
                let better = if method == "min" {
                    keys[i] < keys[best]
                } else {
                    keys[i] > keys[best]
                };
                if better { i } else { best }
            });
            pick.map(|i| values[i].clone()).ok_or_else(|| {
                invalid(
                    span,
                    format!("cannot take .{method}() of an empty byte string"),
                )
            })
        }
        _ => {
            let mut order = (0..keys.len()).collect::<Vec<_>>();
            order.sort_by_key(|i| keys[*i]);
            Ok(match receiver {
                ConstValue::Bytes(bytes) => {
                    ConstValue::Bytes(order.iter().map(|i| bytes[*i]).collect::<Vec<_>>().into())
                }
                ConstValue::Array(ty, words, dims) => ConstValue::Array(
                    *ty,
                    order.iter().map(|i| words[*i]).collect::<Vec<_>>().into(),
                    dims.clone(),
                ),
                _ => ConstValue::RecordArray(
                    order
                        .iter()
                        .map(|i| values[*i].clone())
                        .collect::<Vec<_>>()
                        .into(),
                ),
            })
        }
    }
}
