use crate::grammar::Rule;
use crate::read_expr::Value;
use crate::types::{ExprType, ScalarType};
use crate::wide64::{self, Pair};
use recant_ast::ast::{BinOp, WideOp};
use recant_ast::diag::{Code, Diagnostic};
use recant_ast::span::Span;

pub(crate) fn mismatch(span: Span, message: impl Into<String>) -> Diagnostic {
    Diagnostic::new(Code::TypeMismatch, span, message)
}

fn concrete(value: &Value) -> Option<ScalarType> {
    value.wide_type().filter(|_| !value.adaptable)
}

pub(crate) fn assign(value: Value, target: ScalarType, span: Span) -> Result<Pair, Diagnostic> {
    if target.is_fixed() {
        return match (value.hi.is_some(), value.ty, value.narrow_literal) {
            (true, ExprType::Known(found), _) if found == target => Ok(value.pair()),
            (false, _, Some(0)) => Ok(wide64::literal(0, span)),
            (false, _, Some(literal)) => {
                crate::ed2027_fixed::check_fixed_literal(target, literal, span)?;
                Ok(wide64::literal(literal, span))
            }
            (false, ExprType::Error, _) => Ok(value.pair()),
            _ => Err(mismatch(
                span,
                format!(
                    "expected `{}`, found an incompatible operand",
                    target.name()
                ),
            )),
        };
    }
    match (value.hi.is_some(), value.ty, value.narrow_literal) {
        (true, ExprType::Known(found), _) if value.adaptable || found == target => Ok(value.pair()),
        (false, _, Some(literal)) => Ok(wide64::literal(literal, span)),
        (false, ExprType::Error, _) => Ok(value.pair()),
        _ => Err(mismatch(
            span,
            format!("expected {}, found an incompatible operand", target.name()),
        )),
    }
}

pub(crate) fn count(value: Value, span: Span) -> Result<Pair, Diagnostic> {
    match value.ty {
        ExprType::Error
        | ExprType::Literal(_)
        | ExprType::UntypedInt(None | Some(false))
        | ExprType::Known(
            ScalarType::Word | ScalarType::U8 | ScalarType::U16 | ScalarType::U32 | ScalarType::U64,
        ) => Ok(value.pair()),
        _ => Err(mismatch(
            span,
            "expected an unsigned shift or rotation amount",
        )),
    }
}

pub(crate) fn prefix(
    op: Rule,
    a: Value,
    hint: Option<ScalarType>,
    span: Span,
) -> Result<Value, Diagnostic> {
    ensure_budget(&a, None, span)?;
    let concrete_ty = concrete(&a);
    let ty = concrete_ty.or(hint).unwrap_or(ScalarType::U64);
    let adaptable = concrete_ty.is_none() && hint.is_none();
    let taint = a.taint.clone();
    let a = assign(a, ty, span)?;
    let words = match op {
        Rule::Minus => {
            if let Some(unsigned) = concrete_ty.filter(|t| t.is_unsigned()) {
                return Err(mismatch(
                    span,
                    format!(
                        "unary `-` cannot be applied to unsigned `{}`",
                        unsigned.name()
                    ),
                ));
            }
            wide64::add(wide64::literal(0, span), a, true, span)
        }
        Rule::Complement => {
            if ty.is_fixed() {
                return Err(mismatch(
                    span,
                    format!(
                        "bitwise `~` cannot be applied directly to fixed-point `{}`; convert via `{}::to_raw(...)` first",
                        ty.name(),
                        ty.name()
                    ),
                ));
            }
            wide64::componentwise(BinOp::Xor, a, wide64::literal(u64::MAX, span), span)
        }
        _ => {
            return Err(mismatch(
                span,
                "compare a 64-bit integer with zero instead of using !",
            ));
        }
    };
    Ok(Value::wide(words, ty, taint, adaptable))
}

pub(crate) fn binary(
    (rule, op): (Rule, Option<BinOp>),
    a: Value,
    b: Value,
    (hint, modern): (Option<ScalarType>, bool),
    span: Span,
) -> Result<Value, Diagnostic> {
    ensure_budget(&a, Some(&b), span)?;
    let shift = op.is_some_and(BinOp::is_shift);
    let explicit = concrete(&a).or_else(|| (!shift).then(|| concrete(&b)).flatten());
    let lane_op = crate::wide_lane::operation(rule, op);
    let inferred = if wide64::signed_compare(rule)
        || op == Some(BinOp::Sar)
        || lane_op.is_some_and(WideOp::is_signed)
    {
        ScalarType::I64
    } else {
        ScalarType::U64
    };
    let ty = explicit.or(hint).unwrap_or(inferred);
    let adaptable = explicit.is_none() && hint.is_none();
    let taint = a.taint.clone().or(b.taint.clone());
    if ty.is_fixed() {
        let rhs_zero = matches!(b.narrow_literal, Some(0));
        if let Some(op) = op {
            crate::ed2027_fixed::check_fixed_bin_op(op, ty, rhs_zero, span)?;
        } else if lane_op.is_some() {
            return Err(mismatch(
                span,
                format!("operator is unavailable on fixed-point `{}`", ty.name()),
            ));
        }
    }
    let a = assign(a, ty, span)?;
    let b = if shift {
        count(b, span)?
    } else {
        assign(b, ty, span)?
    };
    let words = match op {
        _ if let Some(lane_op) = lane_op => {
            if !modern {
                return Err(mismatch(
                    span,
                    "64-bit division, remainder and high product need edition 2027",
                ));
            }
            crate::wide_lane::lanes(lane_op, ty, a, b, span)?
        }
        Some(BinOp::Add | BinOp::Sub) => wide64::add(a, b, op == Some(BinOp::Sub), span),
        Some(BinOp::Mul) => wide64::mul(a, b, span),
        Some(op @ (BinOp::And | BinOp::Or | BinOp::Xor)) => wide64::componentwise(op, a, b, span),
        Some(op @ (BinOp::Shl | BinOp::Shr | BinOp::Sar)) => {
            if (op == BinOp::Sar && !ty.is_signed()) || (op == BinOp::Shr && ty.is_signed()) {
                return Err(mismatch(
                    span,
                    "use >>$ for signed integers and >> for unsigned integers",
                ));
            }
            wide64::shift_wide(op, a, b, span)
        }
        Some(BinOp::Lt) if !ty.is_signed() => {
            return Ok(Value::word(
                wide64::less(a, b, span),
                ExprType::Predicate,
                taint,
            ));
        }
        Some(BinOp::Lt) => return Err(mismatch(span, "use <$ for signed integers")),
        Some(BinOp::Eq) | None => {
            if !wide64::accepts_order(rule, ty) {
                return Err(mismatch(
                    span,
                    "comparison signedness does not match the 64-bit operands",
                ));
            }
            let result = wide64::compare(rule, a, b, span)
                .ok_or_else(|| mismatch(span, "operator is unavailable on 64-bit operands"))?;
            return Ok(Value::word(result, ExprType::Predicate, taint));
        }
        _ => return Err(mismatch(span, "operator is unavailable on 64-bit operands")),
    };
    Ok(Value::wide(words, ty, taint, adaptable))
}

pub(crate) fn ensure_budget(a: &Value, b: Option<&Value>, span: Span) -> Result<(), Diagnostic> {
    let complexity =
        |value: &Value| wide64::size(&value.lo) + value.hi.as_ref().map_or(0, wide64::size);
    if complexity(a) + b.map_or(0, complexity) > 1024 {
        return Err(Diagnostic::new(
            Code::TooDeep,
            span,
            "64-bit expression expansion exceeds the limit",
        ));
    }
    Ok(())
}
