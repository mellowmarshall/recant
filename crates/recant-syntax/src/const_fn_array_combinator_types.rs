use crate::const_expr::ConstValue;
use crate::const_fn::invalid;
use crate::const_fn_array_combinators::{
    compatible, eval, grid_error, mixed_error, operand_error, pack, tuple,
};
use crate::const_fn_check::{ExprType, value_type};
use crate::const_fn_generic_types::Length;
use crate::const_record_reads::elements;
use crate::types::ScalarType;
use recant_ast::diag::Diagnostic;
use recant_ast::span::Span;
use std::sync::Arc;

fn operand(
    ty: &ExprType,
    method: &str,
    role: &str,
    span: Span,
) -> Result<Option<ConstValue>, Diagnostic> {
    match ty {
        ExprType::Aggregate(
            value @ (ConstValue::Array(..)
            | ConstValue::RecordArray(_)
            | ConstValue::SymbolicArray(..)),
        ) => Ok(Some(value.clone())),
        ExprType::Bytes => Ok(None),
        _ if matches!(method, "flatten" | "transpose") => Err(grid_error(method, span)),
        _ => Err(operand_error(method, role, span)),
    }
}

fn element(value: &ConstValue, method: &str, span: Span) -> Result<ConstValue, Diagnostic> {
    match value {
        ConstValue::SymbolicArray(element, _) => Ok((**element).clone()),
        _ => elements(value, span)?
            .into_iter()
            .next()
            .ok_or_else(|| operand_error(method, "receiver", span)),
    }
}

fn sized(
    element: ConstValue,
    length: &Length,
    method: &str,
    span: Span,
) -> Result<ExprType, Diagnostic> {
    Ok(ExprType::Aggregate(match length {
        Length::Symbolic(name) => ConstValue::SymbolicArray(Arc::new(element), name.clone()),
        Length::Known(n) if *n > 1024 => {
            return Err(invalid(
                span,
                format!("`.{method}()` result exceeds 1024 scalar leaves"),
            ));
        }
        Length::Known(n) => pack(vec![element; *n as usize], &None, method, span)?,
    }))
}

fn symbolic(
    span: Span,
    method: &str,
    receiver: &ConstValue,
    consts: &[Length],
    arg: Option<&ConstValue>,
) -> Result<ExprType, Diagnostic> {
    let first = element(receiver, method, span)?;
    match (method, receiver, arg) {
        ("transpose", ..) => crate::const_fn_array_transpose::symbolic(receiver, span),
        ("take", ..) => sized(first, &consts[0], method, span),
        ("slice", ..) => sized(first, &consts[1], method, span),
        ("repeat", ..) if consts[0] == Length::Known(0) => Err(invalid(
            span,
            "`.repeat::<0>()` would produce a zero-length array",
        )),
        ("split_at", ..) if consts[0] == Length::Known(0) => Err(invalid(
            span,
            "`.split_at::<0>()` would produce a zero-length array",
        )),
        ("skip", ConstValue::SymbolicArray(..), _) if consts[0] == Length::Known(0) => {
            Ok(ExprType::Aggregate(receiver.clone()))
        }
        ("enumerate", ConstValue::SymbolicArray(_, length), _) => {
            Ok(ExprType::Aggregate(ConstValue::SymbolicArray(
                Arc::new(tuple(ConstValue::Scalar(ScalarType::U32, 0), first)),
                length.clone(),
            )))
        }
        (
            "zip",
            ConstValue::SymbolicArray(_, length),
            Some(ConstValue::SymbolicArray(other, same)),
        ) if length == same => Ok(ExprType::Aggregate(ConstValue::SymbolicArray(
            Arc::new(tuple(first, (**other).clone())),
            length.clone(),
        ))),
        ("concat", _, Some(other)) => {
            compatible(method, &first, &element(other, method, span)?, span)?;
            Ok(ExprType::Unknown)
        }
        _ => Ok(ExprType::Unknown),
    }
}

pub(crate) fn check(
    span: Span,
    method: &str,
    receiver: &ExprType,
    consts: &[Length],
    args: &[ExprType],
) -> Result<ExprType, Diagnostic> {
    if *receiver == ExprType::Unknown || args.contains(&ExprType::Unknown) {
        return Ok(ExprType::Unknown);
    }
    let left = operand(receiver, method, "receiver", span)?;
    let right = args
        .first()
        .map(|arg| operand(arg, method, "argument", span))
        .transpose()?;
    let (left, right) = match (left, right) {
        (Some(left), None) => (left, None),
        (Some(left), Some(Some(right))) => (left, Some(right)),
        _ => {
            return match method {
                "concat" if *receiver == ExprType::Bytes && args[0] == ExprType::Bytes => {
                    Ok(ExprType::Bytes)
                }
                "concat" => Err(mixed_error(span)),
                "slice" | "take" | "repeat" | "skip" => Ok(ExprType::Bytes),
                "split_at" => Ok(ExprType::Aggregate(tuple(
                    ConstValue::Bytes(Vec::new().into()),
                    ConstValue::Bytes(Vec::new().into()),
                ))),
                "split_first" | "split_last" => {
                    let item = ConstValue::Scalar(ScalarType::U8, 0);
                    let rest = ConstValue::Bytes(Vec::new().into());
                    Ok(ExprType::Aggregate(match method {
                        "split_first" => tuple(item, rest),
                        _ => tuple(rest, item),
                    }))
                }
                "flatten" | "transpose" => Err(grid_error(method, span)),
                _ => Ok(ExprType::Unknown),
            };
        }
    };
    let known = consts
        .iter()
        .map(|length| match length {
            Length::Known(n) => Some(*n),
            Length::Symbolic(_) => None,
        })
        .collect::<Option<Vec<_>>>();
    let open = |value: &ConstValue| match value {
        ConstValue::SymbolicArray(..) => true,
        ConstValue::RecordArray(rows) if matches!(method, "flatten" | "transpose") => {
            matches!(rows.first(), Some(ConstValue::SymbolicArray(..)))
                || rows
                    .iter()
                    .any(crate::const_fn_array_transpose::byte_string)
        }
        _ => false,
    };
    match known {
        Some(known) if !open(&left) && !right.as_ref().is_some_and(open) => {
            eval(span, method, &left, &known, right.as_ref()).map(|value| value_type(&value))
        }
        _ => symbolic(span, method, &left, consts, right.as_ref()),
    }
}
