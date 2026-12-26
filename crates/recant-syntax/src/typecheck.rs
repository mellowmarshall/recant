//! Compile-time expression type, signedness, and width checking
//! ([`crate::types`], `R-WF-027` `type-mismatch`, issue #1061).
//!
//! Comparison and logical connective checks live in [`crate::typecheck_cmp`];
//! statement, update, condition, array-index, and `local` checks live in
//! [`crate::typecheck_stmt`].

use recant_ast::ast::BinOp;

use crate::typecheck_cmp::{CmpKind, check_cmp};
use crate::types::{ExprType, ScalarType};
use recant_ast::ast::Spelled;
use recant_ast::diag::{Code, Diagnostic};
use recant_ast::span::Span;

pub(crate) fn check_input(
    x: &recant_ast::ast::Name,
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
    if t.is_fixed() {
        if let Err(d) = crate::ed2027_fixed::check_fixed_literal(t, u64::from(v), span) {
            errors.push(d);
            return false;
        }
        return true;
    }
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

pub(crate) fn check_untyped_int(
    target: ScalarType,
    signed: Option<bool>,
    span: Span,
    errors: &mut Vec<Diagnostic>,
) -> bool {
    let ok = match target {
        ScalarType::Bool | ScalarType::Q16 | ScalarType::Q32 => false,
        ScalarType::Word => true,
        _ => match signed {
            None => true,
            Some(true) => target.is_signed(),
            Some(false) => target.is_unsigned(),
        },
    };
    if !ok {
        let found = match signed {
            None => "integer expression",
            Some(true) => "signed integer expression",
            Some(false) => "unsigned integer expression",
        };
        err(
            span,
            format!("expected `{}`, found {found}", target.name()),
            errors,
        );
    }
    ok
}

/// Check logical `!a`.
pub(crate) fn check_not(inner: ExprType, span: Span, errors: &mut Vec<Diagnostic>) -> ExprType {
    match inner {
        ExprType::Error => ExprType::Error,
        ExprType::Predicate
        | ExprType::Literal(_)
        | ExprType::UntypedInt(_)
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
        ExprType::UntypedInt(Some(false)) => err(
            span,
            "unary `-` cannot be applied to unsigned integer expression".to_string(),
            errors,
        ),
        ExprType::UntypedInt(_) => ExprType::UntypedInt(Some(true)),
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
        ExprType::UntypedInt(s) => ExprType::UntypedInt(s),
        ExprType::Predicate => ExprType::Known(ScalarType::Word),
        ExprType::Known(ScalarType::Bool) => err(
            span,
            "bitwise `~` cannot be applied to `bool`; use `!` for boolean negation".to_string(),
            errors,
        ),
        ExprType::Known(t) if t.allows_complement() => ExprType::Known(t),
        ExprType::Known(t) if t.is_fixed() => err(
            span,
            format!(
                "bitwise `~` cannot be applied directly to fixed-point `{}`; convert via `{}::to_raw(...)` first",
                t.name(),
                t.name()
            ),
            errors,
        ),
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
    let op_str = op.spelling();
    match op {
        BinOp::Eq => return check_cmp(CmpKind::Eq, "==", None, lhs, rhs, span, errors),
        BinOp::Lt => return check_cmp(CmpKind::Unsigned, "<", Some("<$"), lhs, rhs, span, errors),
        _ if op.is_shift() => return check_shift(op, lhs, rhs, span, errors),
        _ => {}
    }
    let is_arith = matches!(op, BinOp::Add | BinOp::Sub | BinOp::Mul) || op.is_partial();
    if op.is_partial() {
        let signed = matches!(op, BinOp::SDiv | BinOp::SRem);
        for ty in [lhs, rhs] {
            if ty == ExprType::Predicate
                || matches!(ty, ExprType::UntypedInt(Some(s)) if s != signed)
                || matches!(ty, ExprType::Known(t)
                if t == ScalarType::Bool || if signed { t.is_unsigned() } else { t.is_signed() })
            {
                return err(
                    span,
                    format!(
                        "operator '{op_str}' requires {} integer or word operands",
                        if signed { "signed" } else { "unsigned" }
                    ),
                    errors,
                );
            }
        }
    }
    let partial_signed = op
        .is_partial()
        .then_some(matches!(op, BinOp::SDiv | BinOp::SRem));
    match (lhs, rhs) {
        (ExprType::Literal(a), ExprType::Literal(b)) => op
            .word(a, b)
            .map_or(ExprType::UntypedInt(partial_signed), ExprType::Literal),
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
            if let Err(d) = crate::ed2027_fixed::check_fixed_bin_op(op, a, false, span) {
                errors.push(d);
                return ExprType::Error;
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
            let rhs_zero = matches!(rhs, ExprType::Literal(0));
            if let Err(d) = crate::ed2027_fixed::check_fixed_bin_op(op, t, rhs_zero, span) {
                errors.push(d);
                return ExprType::Error;
            }
            if check_lit(t, v, span, errors) {
                ExprType::Known(t)
            } else {
                ExprType::Error
            }
        }
        (ExprType::Known(t), ExprType::UntypedInt(s))
        | (ExprType::UntypedInt(s), ExprType::Known(t)) => {
            if is_arith && t == ScalarType::Bool {
                return err(
                    span,
                    format!("arithmetic operator `{op_str}` cannot be used on `bool`"),
                    errors,
                );
            }
            if check_untyped_int(t, s, span, errors) {
                ExprType::Known(t)
            } else {
                ExprType::Error
            }
        }
        (ExprType::UntypedInt(s), ExprType::Literal(_))
        | (ExprType::Literal(_), ExprType::UntypedInt(s)) => {
            ExprType::UntypedInt(partial_signed.or(s))
        }
        (ExprType::UntypedInt(a), ExprType::UntypedInt(b)) => match (a, b) {
            (Some(x), Some(y)) if x != y => err(
                span,
                format!(
                    "operator `{op_str}` cannot combine signed and unsigned integer expressions"
                ),
                errors,
            ),
            _ => ExprType::UntypedInt(partial_signed.or(a).or(b)),
        },
        (ExprType::UntypedInt(_), ExprType::Predicate)
        | (ExprType::Predicate, ExprType::UntypedInt(_)) => ExprType::Known(ScalarType::Word),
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

pub(crate) fn check_shift(
    op: BinOp,
    lhs: ExprType,
    rhs: ExprType,
    span: Span,
    errors: &mut Vec<Diagnostic>,
) -> ExprType {
    if matches!(rhs, ExprType::Predicate | ExprType::Known(ScalarType::Bool)) {
        return err(
            span,
            "a shift amount must be an integer or word".to_string(),
            errors,
        );
    }
    let k = match rhs {
        ExprType::Literal(k) => Some(k),
        _ => None,
    };
    let shift_signed = match op {
        BinOp::Shr => Some(false),
        BinOp::Sar => Some(true),
        _ => None,
    };
    match lhs {
        ExprType::Error => ExprType::Error,
        ExprType::Literal(v) => k.map_or(ExprType::UntypedInt(shift_signed), |k| {
            ExprType::Literal(op.word(v, k).expect("a shift is total"))
        }),
        ExprType::UntypedInt(s) => {
            if op == BinOp::Sar && s == Some(false) {
                return err(
                    span,
                    "arithmetic right shift `>>$` cannot be used on unsigned integer expression; use logical `>>` instead"
                        .to_string(),
                    errors,
                );
            }
            if op == BinOp::Shr && s == Some(true) {
                return err(
                    span,
                    "logical right shift `>>` cannot be used on signed integer expression; use arithmetic `>>$` instead"
                        .to_string(),
                    errors,
                );
            }
            ExprType::UntypedInt(shift_signed.or(s))
        }
        ExprType::Predicate | ExprType::Known(ScalarType::Word) => {
            ExprType::Known(ScalarType::Word)
        }
        ExprType::Known(ScalarType::Bool) => err(
            span,
            "shift operator cannot be applied to `bool`".to_string(),
            errors,
        ),
        ExprType::Known(t) => {
            if let Err(d) = crate::ed2027_fixed::check_fixed_bin_op(op, t, false, span) {
                errors.push(d);
                return ExprType::Error;
            }
            if op == BinOp::Sar && t.is_unsigned() {
                return err(
                    span,
                    format!(
                        "arithmetic right shift `>>$` cannot be used on unsigned `{}`; use logical `>>` instead",
                        t.name()
                    ),
                    errors,
                );
            }
            if op == BinOp::Shr && t.is_signed() {
                return err(
                    span,
                    format!(
                        "logical right shift `>>` cannot be used on signed `{}`; use arithmetic `>>$` instead",
                        t.name()
                    ),
                    errors,
                );
            }
            if let (Some(w), Some(k)) = (t.width(), k)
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
