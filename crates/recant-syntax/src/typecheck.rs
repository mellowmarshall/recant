//! Compile-time expression type, signedness, and width checking
//! ([`crate::types`], `R-WF-027` `type-mismatch`, issue #1061).
//!
//! Comparison and logical connective checks live in [`crate::typecheck_cmp`];
//! statement, update, condition, array-index, and `local` checks live in
//! [`crate::typecheck_stmt`].

use crate::ast::{BinOp, ShiftOp};
use crate::diag::{Code, Diagnostic};
use crate::span::Span;
use crate::typecheck_cmp::{CmpKind, check_cmp};
use crate::types::{ExprType, ScalarType};

pub(crate) fn check_input(
    x: &crate::ast::Name,
    ty: Option<ScalarType>,
    errors: &mut Vec<Diagnostic>,
) {
    if ty.is_some_and(|t| t.width() != Some(32)) {
        err(x.span, "in_exch requires a 32-bit scalar".into(), errors);
    }
}

pub(crate) fn err(span: Span, msg: String, errors: &mut Vec<Diagnostic>) -> ExprType {
    errors.push(Diagnostic::new(Code::TypeMismatch, span, msg));
    ExprType::Error
}

pub(crate) fn check_lit(t: ScalarType, v: u32, span: Span, errors: &mut Vec<Diagnostic>) -> bool {
    if t.fits_literal(v) {
        true
    } else {
        let shown = if t.is_signed() {
            (v as i32).to_string()
        } else {
            v.to_string()
        };
        err(
            span,
            format!(
                "literal {shown} does not fit in `{}` ({})",
                t.name(),
                t.range_desc()
            ),
            errors,
        );
        false
    }
}

/// Check logical `!a`.
pub(crate) fn check_not(inner: ExprType, span: Span, errors: &mut Vec<Diagnostic>) -> ExprType {
    match inner {
        ExprType::Error => ExprType::Error,
        ExprType::Predicate
        | ExprType::Literal(_)
        | ExprType::Known(ScalarType::Bool | ScalarType::Word) => ExprType::Predicate,
        ExprType::Known(t) => err(
            span,
            format!(
                "logical `!` cannot be applied to `{}`; compare with `== 0` instead",
                t.name()
            ),
            errors,
        ),
    }
}

/// Check unary two's-complement negation `-a`.
pub(crate) fn check_negate(inner: ExprType, span: Span, errors: &mut Vec<Diagnostic>) -> ExprType {
    match inner {
        ExprType::Error => ExprType::Error,
        ExprType::Literal(v) => ExprType::Literal(v.wrapping_neg()),
        ExprType::Predicate => ExprType::Known(ScalarType::Word),
        ExprType::Known(ScalarType::Bool) => err(
            span,
            "unary `-` cannot be applied to `bool`".to_string(),
            errors,
        ),
        ExprType::Known(t) if t.is_unsigned() => err(
            span,
            format!("unary `-` cannot be applied to unsigned `{}`", t.name()),
            errors,
        ),
        ExprType::Known(t) => ExprType::Known(t),
    }
}

/// Check bitwise complement `~a`.
pub(crate) fn check_complement(
    inner: ExprType,
    span: Span,
    errors: &mut Vec<Diagnostic>,
) -> ExprType {
    match inner {
        ExprType::Error => ExprType::Error,
        ExprType::Literal(v) => ExprType::Literal(!v),
        ExprType::Predicate => ExprType::Known(ScalarType::Word),
        ExprType::Known(ScalarType::Bool) => err(
            span,
            "bitwise `~` cannot be applied to `bool`; use `!` for boolean negation".to_string(),
            errors,
        ),
        ExprType::Known(t) if t.allows_complement() => ExprType::Known(t),
        ExprType::Known(t) => {
            let mask = if t == ScalarType::U8 {
                "0xFF"
            } else {
                "0xFFFF"
            };
            err(
                span,
                format!(
                    "bitwise `~` flips all 32 bits and cannot be applied to `{}`; use `^ {mask}` instead",
                    t.name()
                ),
                errors,
            )
        }
    }
}

/// Check core binary operator (`+`, `-`, `*`, `&`, `|`, `^`, `==`, `<`).
pub(crate) fn check_bin(
    op: BinOp,
    lhs: ExprType,
    rhs: ExprType,
    span: Span,
    errors: &mut Vec<Diagnostic>,
) -> ExprType {
    if lhs == ExprType::Error || rhs == ExprType::Error {
        return ExprType::Error;
    }
    let op_str = match op {
        BinOp::Add => "+",
        BinOp::Sub => "-",
        BinOp::Mul => "*",
        BinOp::And => "&",
        BinOp::Or => "|",
        BinOp::Xor => "^",
        BinOp::Eq => return check_cmp(CmpKind::Eq, "==", None, lhs, rhs, span, errors),
        BinOp::Lt => return check_cmp(CmpKind::Unsigned, "<", Some("<$"), lhs, rhs, span, errors),
    };
    let is_arith = matches!(op, BinOp::Add | BinOp::Sub | BinOp::Mul);
    match (lhs, rhs) {
        (ExprType::Literal(a), ExprType::Literal(b)) => ExprType::Literal(match op {
            BinOp::Add => a.wrapping_add(b),
            BinOp::Sub => a.wrapping_sub(b),
            BinOp::Mul => a.wrapping_mul(b),
            BinOp::And => a & b,
            BinOp::Or => a | b,
            BinOp::Xor => a ^ b,
            _ => unreachable!(),
        }),
        (ExprType::Known(a), ExprType::Known(b)) => {
            if a != b {
                return err(
                    span,
                    format!(
                        "operator `{op_str}` cannot combine `{}` and `{}`",
                        a.name(),
                        b.name()
                    ),
                    errors,
                );
            }
            if is_arith && a == ScalarType::Bool {
                return err(
                    span,
                    format!("arithmetic operator `{op_str}` cannot be used on `bool`"),
                    errors,
                );
            }
            ExprType::Known(a)
        }
        (ExprType::Known(t), ExprType::Literal(v)) | (ExprType::Literal(v), ExprType::Known(t)) => {
            if is_arith && t == ScalarType::Bool {
                return err(
                    span,
                    format!("arithmetic operator `{op_str}` cannot be used on `bool`"),
                    errors,
                );
            }
            if check_lit(t, v, span, errors) {
                ExprType::Known(t)
            } else {
                ExprType::Error
            }
        }
        (ExprType::Known(ScalarType::Word), ExprType::Predicate)
        | (ExprType::Predicate, ExprType::Known(ScalarType::Word)) => {
            ExprType::Known(ScalarType::Word)
        }
        (ExprType::Known(ScalarType::Bool), ExprType::Predicate)
        | (ExprType::Predicate, ExprType::Known(ScalarType::Bool)) => {
            if is_arith {
                err(
                    span,
                    format!("arithmetic operator `{op_str}` cannot be used on `bool`"),
                    errors,
                )
            } else {
                ExprType::Known(ScalarType::Bool)
            }
        }
        (ExprType::Known(t), ExprType::Predicate) | (ExprType::Predicate, ExprType::Known(t)) => {
            err(
                span,
                format!(
                    "operator `{op_str}` cannot combine `{}` and `bool`",
                    t.name()
                ),
                errors,
            )
        }
        (ExprType::Predicate, ExprType::Predicate) => {
            if is_arith {
                ExprType::Known(ScalarType::Word)
            } else {
                ExprType::Predicate
            }
        }
        (ExprType::Predicate, ExprType::Literal(v))
        | (ExprType::Literal(v), ExprType::Predicate) => {
            if !is_arith && v <= 1 {
                ExprType::Predicate
            } else {
                ExprType::Known(ScalarType::Word)
            }
        }
        _ => ExprType::Error,
    }
}

/// Check constant shift (`<<`, `>>`, or arithmetic `>>$`).
pub(crate) fn check_shift(
    op: ShiftOp,
    signed_asr: bool,
    lhs: ExprType,
    k: u32,
    span: Span,
    errors: &mut Vec<Diagnostic>,
) -> ExprType {
    match lhs {
        ExprType::Error => ExprType::Error,
        ExprType::Literal(v) => ExprType::Literal(if signed_asr {
            let j = k.min(31);
            ((v ^ 0x8000_0000) >> j).wrapping_sub(0x8000_0000 >> j)
        } else {
            match op {
                ShiftOp::Left => v.checked_shl(k).unwrap_or(0),
                ShiftOp::Right => v.checked_shr(k).unwrap_or(0),
            }
        }),
        ExprType::Predicate | ExprType::Known(ScalarType::Word) => {
            ExprType::Known(ScalarType::Word)
        }
        ExprType::Known(ScalarType::Bool) => err(
            span,
            "shift operator cannot be applied to `bool`".to_string(),
            errors,
        ),
        ExprType::Known(t) => {
            if signed_asr && t.is_unsigned() {
                return err(
                    span,
                    format!(
                        "arithmetic right shift `>>$` cannot be used on unsigned `{}`; use logical `>>` instead",
                        t.name()
                    ),
                    errors,
                );
            }
            if !signed_asr && op == ShiftOp::Right && t.is_signed() {
                return err(
                    span,
                    format!(
                        "logical right shift `>>` cannot be used on signed `{}`; use arithmetic `>>$` instead",
                        t.name()
                    ),
                    errors,
                );
            }
            if let Some(w) = t.width()
                && k >= w
            {
                return err(
                    span,
                    format!(
                        "shift amount {k} is out of range for `{}` (must be below {w})",
                        t.name()
                    ),
                    errors,
                );
            }
            ExprType::Known(t)
        }
    }
}
