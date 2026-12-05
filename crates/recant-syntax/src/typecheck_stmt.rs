//! Statement, condition, update, swap, array-index, and `local` type checks
//! (companion to [`crate::typecheck`], `R-WF-027` `type-mismatch`, issue #1061).

use crate::typecheck::{check_lit, check_untyped_int, err};
use crate::types::{ExprType, ScalarType};
use recant_ast::ast::UpdateOp;
use recant_ast::diag::Diagnostic;
use recant_ast::span::Span;

/// Check a condition expression (`if`, `fi`, `from`, `until`, contract clause).
pub(crate) fn check_cond(cond: ExprType, span: Span, errors: &mut Vec<Diagnostic>) {
    match cond {
        ExprType::Error
        | ExprType::Predicate
        | ExprType::Literal(_)
        | ExprType::UntypedInt(_)
        | ExprType::Known(ScalarType::Bool | ScalarType::Word) => {}
        ExprType::Known(t) => {
            err(
                span,
                format!(
                    "condition cannot have type `{}`; compare with `== 0` instead",
                    t.name()
                ),
                errors,
            );
        }
    }
}

/// Check that `val` can initialize/update/uncompute a target of type `target`.
pub(crate) fn check_assign(
    target: ScalarType,
    val: ExprType,
    span: Span,
    errors: &mut Vec<Diagnostic>,
) {
    match val {
        ExprType::Error => {}
        ExprType::Literal(v) => {
            check_lit(target, v, span, errors);
        }
        ExprType::UntypedInt(s) => {
            check_untyped_int(target, s, span, errors);
        }
        ExprType::Predicate => {
            if !matches!(target, ScalarType::Bool | ScalarType::Word) {
                err(
                    span,
                    format!("expected `{}`, found boolean expression", target.name()),
                    errors,
                );
            }
        }
        ExprType::Known(got) if got == target => {}
        ExprType::Known(got) => {
            err(
                span,
                format!("expected `{}`, found `{}`", target.name(), got.name()),
                errors,
            );
        }
    }
}

/// Check update `x op= e` or `a[i] op= e`.
pub(crate) fn check_update(
    op: UpdateOp,
    target: ScalarType,
    rhs: ExprType,
    span: Span,
    errors: &mut Vec<Diagnostic>,
) {
    match op {
        UpdateOp::Rotl | UpdateOp::Rotr => check_rotate(op, target, rhs, span, errors),
        UpdateOp::Add | UpdateOp::Sub => {
            if target == ScalarType::Bool {
                let op_str = if op == UpdateOp::Add { "+=" } else { "-=" };
                err(
                    span,
                    format!("arithmetic update `{op_str}` cannot be used on `bool`; use `^=`"),
                    errors,
                );
                return;
            }
            check_assign(target, rhs, span, errors);
        }
        UpdateOp::Xor => check_assign(target, rhs, span, errors),
    }
}

fn check_rotate(
    op: UpdateOp,
    target: ScalarType,
    rhs: ExprType,
    span: Span,
    errors: &mut Vec<Diagnostic>,
) {
    let op_str = if op == UpdateOp::Rotl {
        "rotl="
    } else {
        "rotr="
    };
    if !target.allows_rotate() {
        err(
            span,
            format!(
                "rotation `{op_str}` operates on 32-bit words and cannot be used on `{}`",
                target.name()
            ),
            errors,
        );
        return;
    }
    match rhs {
        ExprType::Error => {}
        ExprType::Literal(k) => {
            if target != ScalarType::Word && k >= 32 {
                err(
                    span,
                    format!(
                        "rotation amount {k} is out of range for `{}` (must be below 32)",
                        target.name()
                    ),
                    errors,
                );
            }
        }
        ExprType::Known(ScalarType::Word | ScalarType::U8 | ScalarType::U16 | ScalarType::U32)
        | ExprType::UntypedInt(None | Some(false)) => {}
        ExprType::UntypedInt(Some(true)) => {
            err(
                span,
                format!(
                    "rotation `{op_str}` amount must be unsigned, found signed integer expression"
                ),
                errors,
            );
        }
        ExprType::Predicate if target == ScalarType::Word => {}
        ExprType::Predicate | ExprType::Known(ScalarType::Bool) => {
            err(
                span,
                format!("rotation `{op_str}` cannot take a `bool` amount"),
                errors,
            );
        }
        ExprType::Known(got) => {
            err(
                span,
                format!(
                    "rotation `{op_str}` amount must be unsigned, found signed `{}`",
                    got.name()
                ),
                errors,
            );
        }
    }
}

/// Check `x <=> y` (or `x <=> a[e]`, `x ^= a[e]` element compatibility).
pub(crate) fn check_same_type(
    what: &str,
    a: ScalarType,
    b: ScalarType,
    span: Span,
    errors: &mut Vec<Diagnostic>,
) {
    if a != b {
        err(
            span,
            format!("cannot {what} `{}` and `{}`", a.name(), b.name()),
            errors,
        );
    }
}

/// Check array index expression `a[idx]` or raw memory address `m[idx]`.
pub(crate) fn check_array_index(idx: ExprType, span: Span, errors: &mut Vec<Diagnostic>) {
    match idx {
        ExprType::Error
        | ExprType::Literal(_)
        | ExprType::UntypedInt(None | Some(false))
        | ExprType::Predicate
        | ExprType::Known(ScalarType::Word | ScalarType::U8 | ScalarType::U16 | ScalarType::U32) => {
        }
        ExprType::UntypedInt(Some(true)) => {
            err(
                span,
                "array index must be unsigned, found signed integer expression".to_string(),
                errors,
            );
        }
        ExprType::Known(ScalarType::Bool) => {
            err(
                span,
                "array index must be an unsigned integer, found `bool`".to_string(),
                errors,
            );
        }
        ExprType::Known(t) => {
            err(
                span,
                format!("array index must be unsigned, found signed `{}`", t.name()),
                errors,
            );
        }
    }
}

/// Check raw `m[e]` target (`x <=> m[e]` or `x ^= m[e]`).
pub(crate) fn check_raw_mem_target(target: ScalarType, span: Span, errors: &mut Vec<Diagnostic>) {
    if target != ScalarType::Word {
        err(
            span,
            format!(
                "raw memory `m[e]` holds untyped words and cannot be accessed with `{}`; declare a typed `array {}` instead",
                target.name(),
                target.name()
            ),
            errors,
        );
    }
}

/// Infer or verify the type of `local [T] x = init`.
pub(crate) fn check_local_init(
    explicit: Option<ScalarType>,
    init: ExprType,
    span: Span,
    errors: &mut Vec<Diagnostic>,
) -> ScalarType {
    match explicit {
        Some(t) => {
            check_assign(t, init, span, errors);
            t
        }
        None => match init {
            ExprType::Known(t) => t,
            ExprType::Literal(_)
            | ExprType::UntypedInt(_)
            | ExprType::Predicate
            | ExprType::Error => ScalarType::Word,
        },
    }
}
