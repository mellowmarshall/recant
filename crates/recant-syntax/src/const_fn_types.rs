use crate::const_fn::invalid;
use crate::const_fn_check::ExprType;
use crate::grammar::Rule;
use crate::types::ScalarType;
use recant_ast::diag::Diagnostic;
use recant_ast::span::Span;

pub(crate) fn require_scalar(ty: &ExprType, span: Span) -> Result<(), Diagnostic> {
    match ty {
        ExprType::Unknown | ExprType::UntypedInt | ExprType::Tag(_) | ExprType::Scalar(_) => Ok(()),
        ExprType::Aggregate(_) | ExprType::Bytes => {
            Err(invalid(span, "expected a constant scalar"))
        }
    }
}

fn untag(ty: &ExprType) -> ExprType {
    match ty {
        ExprType::Tag(_) => ExprType::UntypedInt,
        other => other.clone(),
    }
}

pub(crate) fn expect_scalar(
    target: ScalarType,
    actual: &ExprType,
    span: Span,
) -> Result<(), Diagnostic> {
    match actual {
        ExprType::Unknown | ExprType::UntypedInt | ExprType::Tag(_) => Ok(()),
        ExprType::Scalar(source) if *source == target || *source == ScalarType::Word => Ok(()),
        ExprType::Scalar(_) => Err(invalid(span, "const fn scalar type mismatch")),
        ExprType::Aggregate(_) | ExprType::Bytes => {
            Err(invalid(span, "expected a constant scalar"))
        }
    }
}

pub(crate) fn check_condition(ty: &ExprType, span: Span) -> Result<(), Diagnostic> {
    match ty {
        ExprType::Unknown
        | ExprType::UntypedInt
        | ExprType::Tag(_)
        | ExprType::Scalar(ScalarType::Bool | ScalarType::Word) => Ok(()),
        _ => Err(invalid(span, "condition requires bool or word")),
    }
}

pub(crate) fn range_type(lo: &ExprType, hi: &ExprType, span: Span) -> Result<ExprType, Diagnostic> {
    require_scalar(lo, span)?;
    require_scalar(hi, span)?;
    match (lo, hi) {
        (ExprType::Unknown, _) | (_, ExprType::Unknown) => Ok(ExprType::Unknown),
        (ExprType::Scalar(a), ExprType::Scalar(b)) => {
            if a != b && *a != ScalarType::Word && *b != ScalarType::Word {
                Err(invalid(span, "const fn scalar type mismatch"))
            } else {
                Ok(ExprType::Scalar(if *a == ScalarType::Word {
                    *b
                } else {
                    *a
                }))
            }
        }
        (ExprType::Scalar(a), ExprType::UntypedInt) => Ok(ExprType::Scalar(*a)),
        (ExprType::UntypedInt, ExprType::Scalar(b)) => Ok(ExprType::Scalar(*b)),
        _ => Ok(ExprType::UntypedInt),
    }
}

pub(crate) fn check_unary(op: Rule, ty: &ExprType, span: Span) -> Result<ExprType, Diagnostic> {
    let ty = &untag(ty);
    require_scalar(ty, span)?;
    if *ty == ExprType::Unknown {
        return Ok(if op == Rule::Not {
            ExprType::Scalar(ScalarType::Bool)
        } else {
            ExprType::Unknown
        });
    }
    let scalar = match ty {
        ExprType::Scalar(t) => Some(*t),
        _ => None,
    };
    if op == Rule::Not {
        if scalar.is_some_and(|t| t != ScalarType::Bool && t != ScalarType::Word) {
            return Err(invalid(span, "logical negation requires bool or word"));
        }
        return Ok(ExprType::Scalar(ScalarType::Bool));
    }
    if scalar == Some(ScalarType::Bool) {
        return Err(invalid(span, "arithmetic on bool"));
    }
    if op == Rule::Minus && scalar.is_some_and(ScalarType::is_unsigned) {
        return Err(invalid(span, "negation requires a signed scalar or word"));
    }
    if op == Rule::Complement
        && scalar.is_some_and(|t| t.is_fixed() || (!t.is_wide() && !t.allows_complement()))
    {
        return Err(invalid(
            span,
            "complement is not valid for this scalar type",
        ));
    }
    Ok(ty.clone())
}

pub(crate) fn check_binary(
    op: Rule,
    a: &ExprType,
    b: &ExprType,
    span: Span,
) -> Result<ExprType, Diagnostic> {
    use crate::types::ScalarType;
    use Rule::*;
    if let Some(result) = crate::const_enum_check::equality(op, a, b, span) {
        return result;
    }
    if let Some(result) = crate::const_eq::check(op, a, b, span) {
        return result;
    }
    let (a, b) = (&untag(a), &untag(b));
    require_scalar(a, span)?;
    require_scalar(b, span)?;
    let predicate = matches!(
        op,
        Equal
            | NotEqual
            | Less
            | LessEqual
            | Greater
            | GreaterEqual
            | SignedLess
            | SignedLessEqual
            | SignedGreater
            | SignedGreaterEqual
            | LogicalAnd
            | LogicalOr
    );
    if *a == ExprType::Unknown || *b == ExprType::Unknown {
        return Ok(if predicate {
            ExprType::Scalar(ScalarType::Bool)
        } else {
            ExprType::Unknown
        });
    }
    let ta = match a {
        ExprType::Scalar(t) => Some(*t),
        _ => None,
    };
    let tb = match b {
        ExprType::Scalar(t) => Some(*t),
        _ => None,
    };
    let rotate = matches!(op, RotateLeftAssign | RotateRightAssign);
    let shift = rotate || matches!(op, ShiftLeft | ShiftRight | ArithmeticShiftRight);
    if shift && tb == Some(ScalarType::Bool) {
        return Err(invalid(span, "shift count must be an integer"));
    }
    let ty = if shift { ta } else { ta.or(tb) };
    if rotate
        && (ta.is_some_and(|t| !t.allows_rotate() && !t.is_wide())
            || tb.is_some_and(|t| t.is_signed() || t == ScalarType::Bool))
    {
        return Err(invalid(
            span,
            "rotation requires a word-sized scalar and an unsigned count",
        ));
    }
    if let (Some(a), Some(b)) = (ta, tb) {
        if (a.is_fixed() || b.is_fixed()) && a != b {
            return Err(invalid(span, "constant operand type mismatch"));
        }
        if a != b && a != ScalarType::Word && b != ScalarType::Word && !shift {
            return Err(invalid(span, "constant operand type mismatch"));
        }
    }
    if let Some(t) = ta
        .filter(|t| t.is_fixed())
        .or_else(|| tb.filter(|t| t.is_fixed()))
    {
        crate::const_fixed::check_const_fixed_bin_op(op, t, span)?;
    }
    if ty == Some(ScalarType::Bool)
        && !matches!(
            op,
            Equal | NotEqual | LogicalAnd | LogicalOr | And | Or | Xor
        )
    {
        return Err(invalid(span, "invalid operation on bool"));
    }
    let signed = matches!(
        op,
        SignedDivide
            | SignedRemainder
            | SignedLess
            | SignedLessEqual
            | SignedGreater
            | SignedGreaterEqual
            | ArithmeticShiftRight
    );
    if signed && ty.is_some_and(|t| t.is_unsigned() || t == ScalarType::Bool) {
        return Err(invalid(span, "signed operator requires a signed scalar"));
    }
    if matches!(
        op,
        Divide | Remainder | Less | LessEqual | Greater | GreaterEqual | ShiftRight
    ) && ty.is_some_and(ScalarType::is_signed)
    {
        return Err(invalid(span, "use the signed operator for a signed scalar"));
    }
    if matches!(op, LogicalAnd | LogicalOr)
        && ty.is_some_and(|t| t != ScalarType::Bool && t != ScalarType::Word)
    {
        return Err(invalid(span, "logical operators require bool or word"));
    }
    if predicate {
        return Ok(ExprType::Scalar(ScalarType::Bool));
    }
    Ok(match ty {
        Some(t) => ExprType::Scalar(t),
        None => ExprType::UntypedInt,
    })
}
