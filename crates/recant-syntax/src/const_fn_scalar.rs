use crate::const_expr::ConstValue;
use crate::const_fn::invalid;
use crate::grammar::Rule;
use crate::types::ScalarType;
use recant_ast::diag::Diagnostic;
use recant_ast::span::Span;

pub(crate) fn parts(
    value: &ConstValue,
    span: Span,
) -> Result<(Option<ScalarType>, u64), Diagnostic> {
    match value {
        ConstValue::Integer(v) => Ok((None, *v as u64)),
        ConstValue::Word(v) | ConstValue::Tag(_, v) => Ok((None, u64::from(*v))),
        ConstValue::Wide(v) => Ok((None, *v)),
        ConstValue::Scalar(t, v) => Ok((Some(*t), if t.is_wide() { *v } else { *v as u32 as u64 })),
        _ => Err(invalid(span, "expected a constant scalar")),
    }
}

pub(crate) fn integer(value: &ConstValue, span: Span) -> Result<i128, Diagnostic> {
    if let ConstValue::Integer(v) = value {
        return Ok(*v);
    }
    let (ty, bits) = parts(value, span)?;
    Ok(match ty {
        Some(t) if t.is_signed() && t.is_wide() => i128::from(bits as i64),
        Some(t) if t.is_signed() => i128::from(bits as i32),
        _ => i128::from(bits),
    })
}

fn is_wide(value: &ConstValue) -> bool {
    matches!(value, ConstValue::Wide(_))
        || matches!(value, ConstValue::Integer(n) if *n < i128::from(i32::MIN) || *n > i128::from(u32::MAX))
}

pub(crate) fn coerce(
    ty: ScalarType,
    value: ConstValue,
    span: Span,
) -> Result<ConstValue, Diagnostic> {
    let (source, bits) = parts(&value, span)?;
    if let Some(source) = source {
        if ty.is_fixed() || source.is_fixed() {
            if source != ty {
                return Err(invalid(span, "const fn scalar type mismatch"));
            }
            return Ok(ConstValue::Scalar(ty, bits));
        }
        if source != ty && source != ScalarType::Word {
            return Err(invalid(span, "const fn scalar type mismatch"));
        }
        return Ok(ConstValue::Scalar(ty, bits));
    }
    let number = integer(&value, span)?;
    if ty.is_fixed() {
        if number != 0 {
            crate::ed2027_fixed::check_fixed_literal(ty, number as u64, span)?;
        }
        return Ok(ConstValue::Scalar(ty, 0));
    }
    let width = ty.width().unwrap_or(1);
    let (min, max) = if ty.is_signed() {
        (-(1i128 << (width - 1)), (1i128 << (width - 1)) - 1)
    } else {
        (0, (1i128 << width) - 1)
    };
    if number < min || number > max {
        return Err(invalid(span, "constant is outside the scalar type range"));
    }
    Ok(ConstValue::Scalar(
        ty,
        if ty.is_wide() {
            number as u64
        } else {
            number as u32 as u64
        },
    ))
}

pub(crate) fn coerce_range_bound(
    ty: ScalarType,
    value: ConstValue,
    span: Span,
) -> Result<ConstValue, Diagnostic> {
    let value = match value {
        ConstValue::Scalar(ScalarType::Word, bits) if ty != ScalarType::Word => {
            ConstValue::Word(bits as u32)
        }
        value => value,
    };
    coerce(ty, value, span)
}

fn untag(value: ConstValue) -> ConstValue {
    match value {
        ConstValue::Tag(_, tag) => ConstValue::Word(tag),
        value => value,
    }
}

pub(crate) fn unary(op: Rule, value: ConstValue, span: Span) -> Result<ConstValue, Diagnostic> {
    let value = untag(value);
    if op == Rule::Minus
        && matches!(
            value,
            ConstValue::Word(_) | ConstValue::Wide(_) | ConstValue::Integer(_)
        )
    {
        return integer(&value, span)?
            .checked_neg()
            .map(ConstValue::Integer)
            .ok_or_else(|| invalid(span, "constant integer overflow"));
    }
    let (ty, bits) = parts(&value, span)?;
    if op == Rule::Not {
        if ty.is_some_and(|t| t != ScalarType::Bool && t != ScalarType::Word) {
            return Err(invalid(span, "logical negation requires bool or word"));
        }
        return Ok(ConstValue::Scalar(ScalarType::Bool, u64::from(bits == 0)));
    }
    if ty == Some(ScalarType::Bool) {
        return Err(invalid(span, "arithmetic on bool"));
    }
    if op == Rule::Minus && ty.is_some_and(ScalarType::is_unsigned) {
        return Err(invalid(span, "negation requires a signed scalar or word"));
    }
    if op == Rule::Complement
        && ty.is_some_and(|t| t.is_fixed() || (!t.is_wide() && !t.allows_complement()))
    {
        return Err(invalid(
            span,
            "complement is not valid for this scalar type",
        ));
    }
    let wide = ty.is_some_and(ScalarType::is_wide) || is_wide(&value);
    let bits = match op {
        Rule::Minus => bits.wrapping_neg(),
        Rule::Complement => !bits,
        _ => return Err(invalid(span, "invalid constant unary operator")),
    };
    Ok(result(ty, bits, wide))
}

fn result(ty: Option<ScalarType>, bits: u64, wide: bool) -> ConstValue {
    let bits = if wide { bits } else { bits as u32 as u64 };
    match ty {
        Some(t) => ConstValue::Scalar(t, crate::const_operators::wrapped(t, bits)),
        None if wide => ConstValue::Wide(bits),
        None => ConstValue::Word(bits as u32),
    }
}

pub(crate) fn binary(
    op: Rule,
    a: ConstValue,
    b: ConstValue,
    span: Span,
) -> Result<ConstValue, Diagnostic> {
    use crate::types::ScalarType;
    use Rule::*;
    if let Some(result) = crate::const_enum_eval::equal(op, &a, &b, span) {
        return result;
    }
    if let Some(result) = crate::const_eq::eval(op, &a, &b, span) {
        return result;
    }
    let (a, b) = (untag(a), untag(b));
    if matches!(a, ConstValue::Integer(_)) || matches!(b, ConstValue::Integer(_)) {
        let untyped = |v: &ConstValue| {
            matches!(
                v,
                ConstValue::Integer(_) | ConstValue::Word(_) | ConstValue::Wide(_)
            )
        };
        if untyped(&a) && untyped(&b) && matches!(op, Plus | Minus | Times) {
            let (a, b) = (integer(&a, span)?, integer(&b, span)?);
            return match op {
                Plus => a.checked_add(b),
                Minus => a.checked_sub(b),
                _ => a.checked_mul(b),
            }
            .map(ConstValue::Integer)
            .ok_or_else(|| invalid(span, "constant integer overflow"));
        }
    }
    let (ta, mut a_bits) = parts(&a, span)?;
    let (tb, mut b_bits) = parts(&b, span)?;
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
    if let Some(t) = ty {
        if ta.is_none() {
            a_bits = parts(&coerce(t, a.clone(), span)?, span)?.1;
        }
        if tb.is_none() && !shift {
            b_bits = parts(&coerce(t, b.clone(), span)?, span)?.1;
        }
    }
    let wide = ty.is_some_and(ScalarType::is_wide) || ty.is_none() && (is_wide(&a) || is_wide(&b));
    let width = ty
        .and_then(ScalarType::width)
        .unwrap_or(if wide { 64 } else { 32 });
    let (sa, sb) = if wide {
        (a_bits as i64, b_bits as i64)
    } else {
        (a_bits as i32 as i64, b_bits as i32 as i64)
    };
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
    if ty == Some(ScalarType::Bool)
        && !matches!(
            op,
            Equal | NotEqual | LogicalAnd | LogicalOr | And | Or | Xor
        )
    {
        return Err(invalid(span, "invalid operation on bool"));
    }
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
    if shift
        && (integer(&b, span)? < 0
            || b_bits >= u64::from(width)
                && !(rotate && (ty.is_none() || ty == Some(ScalarType::Word))))
    {
        return Err(invalid(span, "constant shift count is out of range"));
    }
    let predicate = match op {
        Equal => Some(a_bits == b_bits),
        NotEqual => Some(a_bits != b_bits),
        Less => Some(a_bits < b_bits),
        LessEqual => Some(a_bits <= b_bits),
        Greater => Some(a_bits > b_bits),
        GreaterEqual => Some(a_bits >= b_bits),
        SignedLess => Some(sa < sb),
        SignedLessEqual => Some(sa <= sb),
        SignedGreater => Some(sa > sb),
        SignedGreaterEqual => Some(sa >= sb),
        LogicalAnd | LogicalOr => {
            if ty.is_some_and(|t| t != ScalarType::Bool && t != ScalarType::Word) {
                return Err(invalid(span, "logical operators require bool or word"));
            }
            Some(if op == LogicalAnd {
                a_bits != 0 && b_bits != 0
            } else {
                a_bits != 0 || b_bits != 0
            })
        }
        _ => None,
    };
    if let Some(p) = predicate {
        return Ok(ConstValue::Scalar(ScalarType::Bool, u64::from(p)));
    }
    let zero = || invalid(span, "division or remainder by zero or signed overflow");
    let bits = match op {
        Plus => a_bits.wrapping_add(b_bits),
        Minus => a_bits.wrapping_sub(b_bits),
        Times => a_bits.wrapping_mul(b_bits),
        And => a_bits & b_bits,
        Or => a_bits | b_bits,
        Xor => a_bits ^ b_bits,
        RotateLeftAssign => {
            if wide {
                a_bits.rotate_left(b_bits as u32)
            } else {
                u64::from((a_bits as u32).rotate_left(b_bits as u32))
            }
        }
        RotateRightAssign => {
            if wide {
                a_bits.rotate_right(b_bits as u32)
            } else {
                u64::from((a_bits as u32).rotate_right(b_bits as u32))
            }
        }
        ShiftLeft => a_bits << b_bits,
        ShiftRight => a_bits >> b_bits,
        ArithmeticShiftRight => (sa >> b_bits) as u64,
        Divide => a_bits.checked_div(b_bits).ok_or_else(zero)?,
        Remainder => a_bits.checked_rem(b_bits).ok_or_else(zero)?,
        SignedDivide | SignedRemainder => {
            if sb == -1 && i128::from(sa) == -(1i128 << (width - 1)) {
                return Err(zero());
            }
            if op == SignedDivide {
                sa.checked_div(sb).ok_or_else(zero)? as u64
            } else {
                sa.checked_rem(sb).ok_or_else(zero)? as u64
            }
        }
        _ => return Err(invalid(span, "invalid constant binary operator")),
    };
    if ty.is_none() && matches!(op, SignedDivide | SignedRemainder | ArithmeticShiftRight) {
        return Ok(ConstValue::Integer(if wide {
            i128::from(bits as i64)
        } else {
            i128::from(bits as i32)
        }));
    }
    Ok(result(ty, bits, wide))
}
