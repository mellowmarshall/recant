//! Comparison (`==`, `!=`, `<`, `<=`, `>`, `>=`, `<$`, `<=$`, `>$`, `>=$`)
//! and logical connective (`&&`, `||`) type checking (companion to
//! [`crate::typecheck`], `R-WF-027` `type-mismatch`, issue #1061).

use crate::derived_ops::{Binary, Logic, Unsigned};
use crate::signed::Signed;
use crate::typecheck::{check_lit, check_untyped_int, err};
use crate::types::{ExprType, ScalarType};
use recant_ast::diag::Diagnostic;
use recant_ast::span::Span;

/// Comparison family for [`check_cmp`].
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum CmpKind {
    Eq,
    Unsigned,
    Signed,
}

/// Check derived binary operator (`<$`, `<=$`, `>$`, `>=$`, `!=`, `>`, `<=`, `>=`, `&&`, `||`).
pub(crate) fn check_derived_bin(
    op: Binary,
    lhs: ExprType,
    rhs: ExprType,
    span: Span,
    errors: &mut Vec<Diagnostic>,
) -> ExprType {
    match op {
        Binary::Signed(c) => {
            let alt = match c {
                Signed::Less => "<",
                Signed::LessEqual => "<=",
                Signed::Greater => ">",
                Signed::GreaterEqual => ">=",
            };
            check_cmp(
                CmpKind::Signed,
                c.symbol(),
                Some(alt),
                lhs,
                rhs,
                span,
                errors,
            )
        }
        Binary::Unsigned(Unsigned::NotEqual) => {
            check_cmp(CmpKind::Eq, "!=", None, lhs, rhs, span, errors)
        }
        Binary::Unsigned(Unsigned::Greater) => {
            check_cmp(CmpKind::Unsigned, ">", Some(">$"), lhs, rhs, span, errors)
        }
        Binary::Unsigned(Unsigned::LessEqual) => {
            check_cmp(CmpKind::Unsigned, "<=", Some("<=$"), lhs, rhs, span, errors)
        }
        Binary::Unsigned(Unsigned::GreaterEqual) => {
            check_cmp(CmpKind::Unsigned, ">=", Some(">=$"), lhs, rhs, span, errors)
        }
        Binary::Logic(l) => {
            let sym = if l == Logic::And { "&&" } else { "||" };
            check_logic(sym, lhs, rhs, span, errors)
        }
    }
}

/// Check equality, unsigned ordering, or signed ordering.
pub(crate) fn check_cmp(
    kind: CmpKind,
    op_str: &str,
    alt_op: Option<&str>,
    lhs: ExprType,
    rhs: ExprType,
    span: Span,
    errors: &mut Vec<Diagnostic>,
) -> ExprType {
    if lhs == ExprType::Error || rhs == ExprType::Error {
        return ExprType::Error;
    }
    let check_allowed = |t: ScalarType, errors: &mut Vec<Diagnostic>| -> bool {
        match kind {
            CmpKind::Eq => true,
            CmpKind::Unsigned => {
                if t == ScalarType::Bool {
                    err(
                        span,
                        format!("ordering `{op_str}` cannot be used on `bool`"),
                        errors,
                    );
                    return false;
                }
                if t.is_signed() {
                    let alt = alt_op.unwrap_or("<$");
                    err(
                        span,
                        format!(
                            "unsigned `{op_str}` cannot be used on signed `{}`; use signed `{alt}` instead",
                            t.name()
                        ),
                        errors,
                    );
                    return false;
                }
                true
            }
            CmpKind::Signed => {
                if t == ScalarType::Bool {
                    err(
                        span,
                        format!("signed `{op_str}` cannot be used on `bool`"),
                        errors,
                    );
                    return false;
                }
                if t.is_unsigned() {
                    let alt = alt_op.unwrap_or("<");
                    err(
                        span,
                        format!(
                            "signed `{op_str}` cannot be used on unsigned `{}`; use unsigned `{alt}` instead",
                            t.name()
                        ),
                        errors,
                    );
                    return false;
                }
                true
            }
        }
    };
    match (lhs, rhs) {
        (ExprType::Literal(_), ExprType::Literal(_))
        | (ExprType::Predicate, ExprType::Predicate)
        | (ExprType::Predicate, ExprType::Literal(_))
        | (ExprType::Literal(_), ExprType::Predicate)
        | (ExprType::Predicate, ExprType::Known(ScalarType::Word))
        | (ExprType::Known(ScalarType::Word), ExprType::Predicate) => ExprType::Predicate,
        (ExprType::Known(a), ExprType::Known(b)) => {
            if a != b {
                return err(
                    span,
                    format!(
                        "comparison `{op_str}` cannot compare `{}` and `{}`",
                        a.name(),
                        b.name()
                    ),
                    errors,
                );
            }
            if check_allowed(a, errors) {
                ExprType::Predicate
            } else {
                ExprType::Error
            }
        }
        (ExprType::Known(t), ExprType::UntypedInt(s))
        | (ExprType::UntypedInt(s), ExprType::Known(t)) => {
            if !check_allowed(t, errors) {
                return ExprType::Error;
            }
            if check_untyped_int(t, s, span, errors) {
                ExprType::Predicate
            } else {
                ExprType::Error
            }
        }
        (ExprType::UntypedInt(a), ExprType::UntypedInt(b)) => match (a, b) {
            (Some(x), Some(y)) if x != y => err(
                span,
                format!(
                    "comparison `{op_str}` cannot compare signed and unsigned integer expressions"
                ),
                errors,
            ),
            _ => {
                let s = a.or(b);
                if (kind == CmpKind::Unsigned && s == Some(true))
                    || (kind == CmpKind::Signed && s == Some(false))
                {
                    err(
                        span,
                        format!("comparison `{op_str}` signedness does not match operand"),
                        errors,
                    )
                } else {
                    ExprType::Predicate
                }
            }
        },
        (ExprType::UntypedInt(s), ExprType::Literal(_))
        | (ExprType::Literal(_), ExprType::UntypedInt(s)) => {
            if (kind == CmpKind::Unsigned && s == Some(true))
                || (kind == CmpKind::Signed && s == Some(false))
            {
                err(
                    span,
                    format!("comparison `{op_str}` signedness does not match operand"),
                    errors,
                )
            } else {
                ExprType::Predicate
            }
        }
        (ExprType::UntypedInt(_), ExprType::Predicate)
        | (ExprType::Predicate, ExprType::UntypedInt(_)) => ExprType::Predicate,
        (ExprType::Known(t), ExprType::Literal(v)) | (ExprType::Literal(v), ExprType::Known(t)) => {
            if !check_allowed(t, errors) {
                return ExprType::Error;
            }
            if check_lit(t, v, span, errors) {
                ExprType::Predicate
            } else {
                ExprType::Error
            }
        }
        (ExprType::Predicate, ExprType::Known(ScalarType::Bool))
        | (ExprType::Known(ScalarType::Bool), ExprType::Predicate) => {
            if kind == CmpKind::Eq {
                ExprType::Predicate
            } else {
                let prefix = if kind == CmpKind::Signed {
                    "signed"
                } else {
                    "ordering"
                };
                err(
                    span,
                    format!("{prefix} `{op_str}` cannot be used on `bool`"),
                    errors,
                )
            }
        }
        (ExprType::Known(t), ExprType::Predicate) | (ExprType::Predicate, ExprType::Known(t)) => {
            if kind == CmpKind::Signed {
                err(
                    span,
                    format!("signed `{op_str}` cannot be used on `bool`"),
                    errors,
                )
            } else {
                err(
                    span,
                    format!(
                        "comparison `{op_str}` cannot compare `{}` and `bool`",
                        t.name()
                    ),
                    errors,
                )
            }
        }
        _ => ExprType::Error,
    }
}

fn check_logic(
    op_str: &str,
    lhs: ExprType,
    rhs: ExprType,
    span: Span,
    errors: &mut Vec<Diagnostic>,
) -> ExprType {
    let mut ok = true;
    for side in [lhs, rhs] {
        match side {
            ExprType::Error => return ExprType::Error,
            ExprType::Predicate
            | ExprType::Literal(_)
            | ExprType::UntypedInt(_)
            | ExprType::Known(ScalarType::Bool | ScalarType::Word) => {}
            ExprType::Known(t) => {
                err(
                    span,
                    format!(
                        "logical `{op_str}` cannot take `{}`; compare with `!= 0` instead",
                        t.name()
                    ),
                    errors,
                );
                ok = false;
            }
        }
    }
    if ok {
        ExprType::Predicate
    } else {
        ExprType::Error
    }
}
