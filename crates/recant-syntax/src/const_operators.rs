use crate::const_arrays::numeric;
use crate::const_expr::{ConstExpr, ConstValue, binary as word_binary, bit, invalid, wide_binary};
use crate::grammar::Rule;
use crate::structs::StructLayout;
use crate::types::ScalarType;
use recant_ast::diag::Diagnostic;
use recant_ast::span::Span;

type Parts<'a> = (Rule, Span, &'a ConstExpr, &'a ConstExpr);

fn narrow(value: &ConstValue) -> bool {
    matches!(
        value,
        ConstValue::Scalar(
            ScalarType::I8
                | ScalarType::U8
                | ScalarType::I16
                | ScalarType::U16
                | ScalarType::Q16
                | ScalarType::Q32,
            _
        )
    )
}

fn typed(
    value: Result<ConstValue, Diagnostic>,
    keep: bool,
    errors: &mut Vec<Diagnostic>,
) -> Option<ConstValue> {
    match value {
        Ok(ConstValue::Scalar(ScalarType::Bool, bit)) => Some(ConstValue::Word(bit as u32)),
        Ok(value)
            if !keep
                && narrow(&value)
                && !matches!(
                    value,
                    ConstValue::Scalar(ScalarType::Q16 | ScalarType::Q32, _)
                ) =>
        {
            Some(numeric(value))
        }
        Ok(value) => Some(value),
        Err(error) => {
            errors.push(error);
            None
        }
    }
}

pub(crate) fn operand(
    expr: &ConstExpr,
    layout: &StructLayout,
    errors: &mut Vec<Diagnostic>,
) -> Option<ConstValue> {
    match expr {
        ConstExpr::Unary(op, span, a) if !expr.needs_evaluator() => {
            unary(*op, *span, a, layout, errors, true)
        }
        ConstExpr::Bin(op, span, a, b) if !expr.needs_evaluator() => {
            binary(expr, (*op, *span, a, b), layout, errors, true)
        }
        _ => expr.eval(layout, errors),
    }
}

pub(crate) fn wrapped(ty: ScalarType, bits: u64) -> u64 {
    crate::casts::convert_bits(bits, ty, ty)
}

pub(crate) fn unary(
    op: Rule,
    span: Span,
    a: &ConstExpr,
    layout: &StructLayout,
    errors: &mut Vec<Diagnostic>,
    keep: bool,
) -> Option<ConstValue> {
    let a = operand(a, layout, errors)?;
    if narrow(&a) {
        return typed(crate::const_fn_scalar::unary(op, a, span), keep, errors);
    }
    (match numeric(a) {
        ConstValue::Word(a) => crate::const_expr::unary(op, a).map(ConstValue::Word),
        ConstValue::Wide(a) => match op {
            Rule::Not => Some(ConstValue::Word(bit(a == 0))),
            Rule::Complement => Some(ConstValue::Wide(!a)),
            Rule::Minus => Some(ConstValue::Wide(a.wrapping_neg())),
            _ => None,
        },
        ConstValue::SymbolicArray(..)
        | ConstValue::Record(..)
        | ConstValue::RecordArray(..)
        | ConstValue::Integer(_)
        | ConstValue::Bytes(_)
        | ConstValue::Array(..)
        | ConstValue::Tag(..)
        | ConstValue::Scalar(..) => None,
    })
    .or_else(|| invalid(errors, span, "invalid constant operand".into()))
}

pub(crate) fn binary(
    whole: &ConstExpr,
    (op, span, a, b): Parts<'_>,
    layout: &StructLayout,
    errors: &mut Vec<Diagnostic>,
    keep: bool,
) -> Option<ConstValue> {
    let (a, b) = (operand(a, layout, errors), operand(b, layout, errors));
    let composite = |v: &Option<ConstValue>| {
        matches!(
            v,
            Some(
                ConstValue::Record(..)
                    | ConstValue::RecordArray(_)
                    | ConstValue::Array(..)
                    | ConstValue::Bytes(_)
            )
        )
    };
    if composite(&a) || composite(&b) {
        return crate::const_fn::evaluate(whole, layout, errors);
    }
    let (a, b) = (a?, b?);
    if narrow(&a) || narrow(&b) {
        return typed(crate::const_fn_scalar::binary(op, a, b, span), keep, errors);
    }
    let value = match (numeric(a), numeric(b)) {
        (ConstValue::Word(a), ConstValue::Word(b)) => word_binary(op, a, b).map(ConstValue::Word),
        (ConstValue::Wide(a), ConstValue::Word(b)) => wide_binary(op, a, u64::from(b)),
        (ConstValue::Word(a), ConstValue::Wide(b)) => wide_binary(op, u64::from(a), b),
        (ConstValue::Wide(a), ConstValue::Wide(b)) => wide_binary(op, a, b),
        _ => None,
    };
    value.or_else(|| {
        invalid(
            errors,
            span,
            format!(
                "invalid constant operands to '{}'",
                op.terminal().unwrap_or_default()
            ),
        )
    })
}
