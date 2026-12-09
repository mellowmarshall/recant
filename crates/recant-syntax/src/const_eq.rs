use crate::const_enum_types::is_enum;
use crate::const_expr::ConstValue;
use crate::const_fn::invalid;
use crate::const_fn_check::ExprType;
use crate::const_fn_records::byte_items;
use crate::const_fn_scalar::{coerce, integer, parts};
use crate::grammar::Rule;
use crate::types::ScalarType;
use recant_ast::diag::Diagnostic;
use recant_ast::span::Span;

fn structural(value: &ConstValue) -> bool {
    match value {
        ConstValue::Record(key, _) => !is_enum(key),
        ConstValue::RecordArray(_)
        | ConstValue::Array(..)
        | ConstValue::SymbolicArray(..)
        | ConstValue::Bytes(_) => true,
        _ => false,
    }
}

fn kind(bytes: bool) -> &'static str {
    if bytes {
        "byte strings support only `==` and `!=`"
    } else {
        "aggregate values support only `==` and `!=`"
    }
}

fn equality(op: Rule) -> bool {
    matches!(op, Rule::Equal | Rule::NotEqual)
}

pub(crate) fn check(
    op: Rule,
    a: &ExprType,
    b: &ExprType,
    span: Span,
) -> Option<Result<ExprType, Diagnostic>> {
    let bytes = matches!(a, ExprType::Bytes) || matches!(b, ExprType::Bytes);
    let aggregate = |t: &ExprType| matches!(t, ExprType::Aggregate(v) if structural(v));
    if !bytes && !aggregate(a) && !aggregate(b) {
        return None;
    }
    if !equality(op) {
        return Some(Err(invalid(span, kind(bytes))));
    }
    let bool = Ok(ExprType::Scalar(ScalarType::Bool));
    Some(match (a, b) {
        (ExprType::Unknown, _) | (_, ExprType::Unknown) => bool,
        (ExprType::Bytes, ExprType::Bytes) => bool,
        (ExprType::Bytes, ExprType::Aggregate(v)) | (ExprType::Aggregate(v), ExprType::Bytes)
            if byte_items(v).is_some() =>
        {
            bool
        }
        (ExprType::Bytes, _) | (_, ExprType::Bytes) => Err(invalid(
            span,
            "a byte string compares only with a byte string",
        )),
        (ExprType::Aggregate(_), ExprType::Aggregate(_)) => {
            match crate::const_fn_records::expect(a, b, span) {
                Ok(()) => bool,
                Err(error) => crate::const_fn_records::expect(b, a, span)
                    .map_err(|_| error)
                    .and(bool),
            }
        }
        _ => Err(invalid(
            span,
            "cannot compare an aggregate value with a scalar",
        )),
    })
}

pub(crate) fn eval(
    op: Rule,
    a: &ConstValue,
    b: &ConstValue,
    span: Span,
) -> Option<Result<ConstValue, Diagnostic>> {
    if !structural(a) && !structural(b) {
        return None;
    }
    if !equality(op) {
        let bytes = matches!(a, ConstValue::Bytes(_)) || matches!(b, ConstValue::Bytes(_));
        return Some(Err(invalid(span, kind(bytes))));
    }
    Some(
        values_equal(a, b, span)
            .map(|eq| ConstValue::Scalar(ScalarType::Bool, u64::from(eq == (op == Rule::Equal)))),
    )
}

fn tuple_keys(a: &str, b: &str) -> bool {
    a == b || (a.is_empty() || a.starts_with('(')) && (b.is_empty() || b.starts_with('('))
}

fn mismatch(span: Span) -> Diagnostic {
    invalid(span, "constant structural type mismatch")
}

pub(crate) fn values_equal(a: &ConstValue, b: &ConstValue, span: Span) -> Result<bool, Diagnostic> {
    let enum_like = |v: &ConstValue| match v {
        ConstValue::Record(key, _) => is_enum(key),
        ConstValue::Tag(..) => true,
        _ => false,
    };
    match (a, b) {
        (ConstValue::Bytes(x), ConstValue::Bytes(y)) => Ok(x == y),
        (ConstValue::Bytes(bytes), other) | (other, ConstValue::Bytes(bytes)) => {
            let items = byte_items(other).ok_or_else(|| mismatch(span))?;
            if items.len() != bytes.len() {
                return Err(invalid(span, "constant array length mismatch"));
            }
            Ok(items.iter().zip(bytes.iter()).all(|(a, b)| *a as u8 == *b))
        }
        (ConstValue::Tag(x, s), ConstValue::Tag(y, t)) => {
            if x != y {
                return Err(crate::const_enum_check::different(x, y, span));
            }
            Ok(s == t)
        }
        _ if enum_like(a) || enum_like(b) => {
            match crate::const_enum_eval::equal(Rule::Equal, a, b, span) {
                Some(result) => Ok(result?.word() == Some(1)),
                None => scalar(a, b, span),
            }
        }
        (ConstValue::Record(x, xf), ConstValue::Record(y, yf)) => {
            if !tuple_keys(x, y) || xf.len() != yf.len() {
                return Err(mismatch(span));
            }
            let mut same = true;
            for (name, left) in xf.iter() {
                let (_, right) = yf
                    .iter()
                    .find(|(n, _)| n == name)
                    .ok_or_else(|| mismatch(span))?;
                same &= values_equal(left, right, span)?;
            }
            Ok(same)
        }
        (
            ConstValue::Array(..) | ConstValue::RecordArray(_),
            ConstValue::Array(..) | ConstValue::RecordArray(_),
        ) => {
            let left = crate::const_record_reads::elements(a, span)?;
            let right = crate::const_record_reads::elements(b, span)?;
            if left.len() != right.len() {
                return Err(invalid(span, "constant array length mismatch"));
            }
            let mut same = true;
            for (left, right) in left.iter().zip(&right) {
                same &= values_equal(left, right, span)?;
            }
            Ok(same)
        }
        _ if structural(a) || structural(b) => Err(mismatch(span)),
        _ => scalar(a, b, span),
    }
}

fn scalar(a: &ConstValue, b: &ConstValue, span: Span) -> Result<bool, Diagnostic> {
    let (ta, _) = parts(a, span)?;
    let (tb, _) = parts(b, span)?;
    let (a, b) = match (ta, tb) {
        (None, None) => return Ok(integer(a, span)? == integer(b, span)?),
        (Some(x), Some(y)) if x != y && x != ScalarType::Word && y != ScalarType::Word => {
            return Err(invalid(span, "scalar type mismatch"));
        }
        (Some(t), None) => (a.clone(), coerce(t, b.clone(), span)?),
        (None, Some(t)) => (coerce(t, a.clone(), span)?, b.clone()),
        _ => (a.clone(), b.clone()),
    };
    let ty = [ta, tb]
        .into_iter()
        .flatten()
        .find(|t| *t != ScalarType::Word)
        .unwrap_or(ScalarType::Word);
    let mask = u64::MAX >> (64 - ty.width().unwrap_or(1));
    Ok(parts(&a, span)?.1 & mask == parts(&b, span)?.1 & mask)
}
