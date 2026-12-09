use crate::const_expr::ConstValue;
use crate::const_fn::invalid;
use crate::const_fn_check::{ExprType, value_type};
use crate::const_fn_records::{assign_value, expect};
use crate::const_fn_scalar::{coerce, integer};
use crate::const_record_reads::elements;
use crate::types::ScalarType;
use recant_ast::diag::Diagnostic;
use recant_ast::span::Span;

pub(crate) fn arity(method: &str) -> Option<usize> {
    Some(match method {
        "to_ascii_uppercase" | "to_ascii_lowercase" => 0,
        _ if class(method, 0).is_some() => 0,
        "fill" | "eq_ignore_ascii_case" => 1,
        "set" | "swap" => 2,
        _ => return None,
    })
}

fn class(method: &str, b: u8) -> Option<bool> {
    Some(match method {
        "is_ascii" => b.is_ascii(),
        "is_ascii_digit" => b.is_ascii_digit(),
        "is_ascii_alphabetic" => b.is_ascii_alphabetic(),
        "is_ascii_alphanumeric" => b.is_ascii_alphanumeric(),
        "is_ascii_hexdigit" => b.is_ascii_hexdigit(),
        "is_ascii_uppercase" => b.is_ascii_uppercase(),
        "is_ascii_lowercase" => b.is_ascii_lowercase(),
        "is_ascii_whitespace" => b.is_ascii_whitespace(),
        "is_ascii_control" => b.is_ascii_control(),
        "is_ascii_graphic" => b.is_ascii_graphic(),
        "is_ascii_punctuation" => b.is_ascii_punctuation(),
        _ => return None,
    })
}

fn updates(method: &str) -> bool {
    matches!(method, "set" | "swap" | "fill")
}

fn sequence_error(span: Span, method: &str) -> Diagnostic {
    invalid(
        span,
        format!("`.{method}()` requires a constant array or byte string receiver"),
    )
}

fn ascii_error(span: Span, method: &str) -> Diagnostic {
    invalid(
        span,
        format!("`.{method}()` requires a u8, [u8; N], or byte string receiver"),
    )
}

fn byte_error(span: Span, method: &str) -> Diagnostic {
    invalid(
        span,
        format!("`.{method}()` requires a u8 value in 0..=255"),
    )
}

fn other_error(span: Span, method: &str) -> Diagnostic {
    invalid(
        span,
        format!("`.{method}()` on a byte sequence requires a [u8; N] or byte string argument"),
    )
}

fn untyped(value: &ConstValue) -> bool {
    matches!(
        value,
        ConstValue::Integer(_) | ConstValue::Word(_) | ConstValue::Wide(_)
    )
}

fn byte_type(arg: &ExprType, span: Span, method: &str) -> Result<(), Diagnostic> {
    match arg {
        ExprType::Scalar(ScalarType::U8 | ScalarType::Word)
        | ExprType::UntypedInt
        | ExprType::Unknown => Ok(()),
        _ => Err(byte_error(span, method)),
    }
}

fn byte(value: &ConstValue, span: Span, method: &str) -> Result<u8, Diagnostic> {
    match value {
        ConstValue::Scalar(ScalarType::U8, bits) => Some(*bits as u8),
        ConstValue::Scalar(ScalarType::Word, _) => u8::try_from(integer(value, span)?).ok(),
        value if untyped(value) => u8::try_from(integer(value, span)?).ok(),
        _ => None,
    }
    .ok_or_else(|| byte_error(span, method))
}

fn index_type(arg: &ExprType, span: Span, method: &str) -> Result<(), Diagnostic> {
    match arg {
        ExprType::Scalar(t) if *t != ScalarType::Bool => Ok(()),
        ExprType::UntypedInt | ExprType::Unknown => Ok(()),
        _ => Err(invalid(
            span,
            format!("`.{method}()` requires an integer index"),
        )),
    }
}

fn index(value: &ConstValue, len: usize, span: Span, method: &str) -> Result<usize, Diagnostic> {
    let n = match value {
        ConstValue::Scalar(t, _) if *t != ScalarType::Bool => integer(value, span)?,
        value if untyped(value) => integer(value, span)?,
        _ => {
            return Err(invalid(
                span,
                format!("`.{method}()` requires an integer index"),
            ));
        }
    };
    usize::try_from(n).ok().filter(|i| *i < len).ok_or_else(|| {
        invalid(
            span,
            format!("`.{method}()` index {n} is out of bounds for length {len}"),
        )
    })
}

fn byte_items(value: &ConstValue) -> Option<Vec<u8>> {
    match value {
        ConstValue::Bytes(bytes) => Some(bytes.to_vec()),
        ConstValue::Array(ScalarType::U8, words, dims) if dims.len() == 1 => {
            Some(words.iter().map(|w| *w as u8).collect())
        }
        ConstValue::RecordArray(items) => {
            let typed = |item: &ConstValue| matches!(item, ConstValue::Scalar(ScalarType::U8, _));
            if !items.iter().any(typed) {
                return None;
            }
            items
                .iter()
                .map(|item| match item {
                    ConstValue::Scalar(ScalarType::U8, bits) => Some(*bits as u8),
                    item if untyped(item) => integer(item, Span::default())
                        .ok()
                        .and_then(|n| u8::try_from(n).ok()),
                    _ => None,
                })
                .collect()
        }
        _ => None,
    }
}

fn byte_sequence(ty: &ExprType) -> bool {
    match ty {
        ExprType::Bytes => true,
        ExprType::Aggregate(ConstValue::SymbolicArray(element, _)) => {
            matches!(**element, ConstValue::Scalar(ScalarType::U8, _))
        }
        ExprType::Aggregate(value) => byte_items(value).is_some(),
        _ => false,
    }
}

fn element_type(receiver: &ExprType, span: Span) -> Result<Option<ExprType>, Diagnostic> {
    match receiver {
        ExprType::Bytes => Ok(Some(ExprType::Scalar(ScalarType::U8))),
        ExprType::Aggregate(ConstValue::SymbolicArray(element, _)) => Ok(Some(value_type(element))),
        ExprType::Aggregate(value @ (ConstValue::Array(..) | ConstValue::RecordArray(_))) => {
            let items = elements(value, span)?;
            let typed = items.iter().find(|item| !untyped(item));
            Ok(typed.or(items.first()).map(value_type))
        }
        _ => Ok(None),
    }
}

fn check_update(
    span: Span,
    method: &str,
    receiver: &ExprType,
    args: &[ExprType],
) -> Result<ExprType, Diagnostic> {
    let indices = match method {
        "set" => 1,
        "swap" => 2,
        _ => 0,
    };
    for arg in &args[..indices] {
        index_type(arg, span, method)?;
    }
    if *receiver == ExprType::Unknown {
        return Ok(ExprType::Unknown);
    }
    let element = element_type(receiver, span)?.ok_or_else(|| sequence_error(span, method))?;
    if let Some(value) = args.get(indices) {
        if *receiver == ExprType::Bytes {
            byte_type(value, span, method)?;
        } else {
            expect(&element, value, span)?;
        }
    }
    Ok(receiver.clone())
}

pub(crate) fn check(
    span: Span,
    method: &str,
    receiver: &ExprType,
    args: &[ExprType],
) -> Result<ExprType, Diagnostic> {
    if updates(method) {
        return check_update(span, method, receiver, args);
    }
    let scalar = match receiver {
        ExprType::Unknown => None,
        ExprType::Scalar(ScalarType::U8) => Some(true),
        _ if byte_sequence(receiver) => Some(false),
        _ => return Err(ascii_error(span, method)),
    };
    if let Some(other) = args.first() {
        match scalar {
            Some(true) => byte_type(other, span, method)?,
            Some(false) if *other != ExprType::Unknown && !byte_sequence(other) => {
                return Err(other_error(span, method));
            }
            _ => {}
        }
    }
    Ok(match method {
        "to_ascii_uppercase" | "to_ascii_lowercase" => receiver.clone(),
        _ => ExprType::Scalar(ScalarType::Bool),
    })
}

fn target(items: &[ConstValue]) -> Option<ScalarType> {
    items.iter().find_map(|item| match item {
        ConstValue::Scalar(ty, _) if *ty != ScalarType::Word => Some(*ty),
        _ => None,
    })
}

fn slot(
    items: &mut [ConstValue],
    old: usize,
    value: &ConstValue,
    span: Span,
) -> Result<ConstValue, Diagnostic> {
    let scalar = |v: &ConstValue| untyped(v) || matches!(v, ConstValue::Scalar(..));
    if !items.iter().all(scalar) {
        if let ConstValue::Tag(key, _) = &items[old]
            && !matches!(value, ConstValue::Tag(k, _) | ConstValue::Record(k, _) if k == key)
        {
            return Err(invalid(span, "constant structural type mismatch"));
        }
        expect(&value_type(&items[old]), &value_type(value), span)?;
        return assign_value(&items[old], value.clone(), span);
    }
    if !scalar(value) {
        return Err(invalid(span, "constant structural type mismatch"));
    }
    match (target(items), value) {
        (Some(ty), _) => coerce(ty, value.clone(), span),
        (None, ConstValue::Scalar(ty, _)) if *ty != ScalarType::Word => {
            for item in items.iter_mut() {
                *item = coerce(*ty, item.clone(), span)?;
            }
            Ok(value.clone())
        }
        _ => {
            expect(&value_type(&items[old]), &value_type(value), span)?;
            Ok(value.clone())
        }
    }
}

fn rebuild(
    receiver: &ConstValue,
    items: Vec<ConstValue>,
    span: Span,
) -> Result<ConstValue, Diagnostic> {
    let items = ConstValue::RecordArray(items.into());
    match receiver {
        ConstValue::Array(..) => assign_value(receiver, items, span),
        _ => Ok(items),
    }
}

fn update_bytes(
    span: Span,
    method: &str,
    bytes: &[u8],
    args: &[ConstValue],
) -> Result<ConstValue, Diagnostic> {
    let mut bytes = bytes.to_vec();
    match method {
        "set" => {
            let i = index(&args[0], bytes.len(), span, method)?;
            bytes[i] = byte(&args[1], span, method)?;
        }
        "swap" => {
            let i = index(&args[0], bytes.len(), span, method)?;
            let j = index(&args[1], bytes.len(), span, method)?;
            bytes.swap(i, j);
        }
        _ => bytes.fill(byte(&args[0], span, method)?),
    }
    Ok(ConstValue::Bytes(bytes.into()))
}

fn update(
    span: Span,
    method: &str,
    receiver: &ConstValue,
    args: &[ConstValue],
) -> Result<ConstValue, Diagnostic> {
    if let ConstValue::Bytes(bytes) = receiver {
        return update_bytes(span, method, bytes, args);
    }
    if !matches!(receiver, ConstValue::Array(..) | ConstValue::RecordArray(_)) {
        return Err(sequence_error(span, method));
    }
    let mut items = elements(receiver, span)?;
    match method {
        "set" => {
            let i = index(&args[0], items.len(), span, method)?;
            items[i] = slot(&mut items, i, &args[1], span)?;
        }
        "swap" => {
            let i = index(&args[0], items.len(), span, method)?;
            let j = index(&args[1], items.len(), span, method)?;
            items.swap(i, j);
        }
        _ => {
            for i in 0..items.len() {
                items[i] = slot(&mut items, i, &args[0], span)?;
            }
        }
    }
    rebuild(receiver, items, span)
}

fn folded(method: &str, b: u8) -> u8 {
    if method == "to_ascii_uppercase" {
        b.to_ascii_uppercase()
    } else {
        b.to_ascii_lowercase()
    }
}

fn flag(b: bool) -> ConstValue {
    ConstValue::Scalar(ScalarType::Bool, u64::from(b))
}

fn scalar_ascii(
    span: Span,
    method: &str,
    b: u8,
    arg: Option<&ConstValue>,
) -> Result<ConstValue, Diagnostic> {
    if let Some(hit) = class(method, b) {
        return Ok(flag(hit));
    }
    Ok(match (method, arg) {
        ("eq_ignore_ascii_case", Some(other)) => {
            flag(b.eq_ignore_ascii_case(&byte(other, span, method)?))
        }
        _ => ConstValue::Scalar(ScalarType::U8, u64::from(folded(method, b))),
    })
}

pub(crate) fn eval(
    span: Span,
    method: &str,
    values: &[ConstValue],
) -> Result<ConstValue, Diagnostic> {
    let receiver = &values[0];
    if updates(method) {
        return update(span, method, receiver, &values[1..]);
    }
    if let ConstValue::Scalar(ScalarType::U8, bits) = receiver {
        return scalar_ascii(span, method, *bits as u8, values.get(1));
    }
    let bytes = byte_items(receiver).ok_or_else(|| ascii_error(span, method))?;
    if class(method, 0).is_some() {
        let all = bytes.iter().all(|b| class(method, *b) == Some(true));
        return Ok(flag(all));
    }
    match method {
        "eq_ignore_ascii_case" => {
            let other = values
                .get(1)
                .and_then(byte_items)
                .ok_or_else(|| other_error(span, method))?;
            Ok(flag(bytes.eq_ignore_ascii_case(&other)))
        }
        _ if matches!(receiver, ConstValue::Bytes(_)) => Ok(ConstValue::Bytes(
            bytes.iter().map(|b| folded(method, *b)).collect(),
        )),
        _ => {
            let items = bytes
                .iter()
                .map(|b| ConstValue::Scalar(ScalarType::U8, u64::from(folded(method, *b))))
                .collect();
            rebuild(receiver, items, span)
        }
    }
}
