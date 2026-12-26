#![doc = "Compile-time (`const` and `const fn`) validation and evaluation for Edition 2027 fixed-point types (`q16`, `q32`)."]

use crate::const_expr::ConstValue;
use crate::ed2027_fixed::{
    check_fixed_literal, convert_fixed_bits, fixed_mismatch, qmul_q16_bits, qmul_q32_bits,
};
use crate::grammar::Rule;
use crate::types::ScalarType;
use recant_ast::ast::Name;
use recant_ast::diag::{Code, Diagnostic};
use recant_ast::span::Span;

pub(crate) fn check_const_fixed_bin_op(
    op: Rule,
    ty: ScalarType,
    span: Span,
) -> Result<(), Diagnostic> {
    use Rule::*;
    if !ty.is_fixed() {
        return Ok(());
    }
    match op {
        Plus | Minus | And | Or | Xor | Equal | NotEqual | SignedLess | SignedLessEqual
        | SignedGreater | SignedGreaterEqual => Ok(()),
        Times => Err(fixed_mismatch(
            span,
            format!(
                "raw `*` cannot be used on fixed-point `{}`; use `qmul(a, b)` for rounded fixed-point multiplication",
                ty.name()
            ),
        )),
        Divide | SignedDivide | Remainder | SignedRemainder => Err(fixed_mismatch(
            span,
            format!(
                "raw division or remainder cannot be used directly on fixed-point `{}`",
                ty.name()
            ),
        )),
        ShiftLeft | ShiftRight | ArithmeticShiftRight | RotateLeftAssign | RotateRightAssign => {
            Err(fixed_mismatch(
                span,
                format!(
                    "bit shift or rotation cannot be applied directly to fixed-point `{}`; convert via `{}::to_raw(...)` first",
                    ty.name(),
                    ty.name()
                ),
            ))
        }
        _ => Err(fixed_mismatch(
            span,
            format!("invalid operator on fixed-point `{}`", ty.name()),
        )),
    }
}

pub(crate) fn check_const_fixed_cast(
    inner: &crate::const_fn_check::ExprType,
    target: ScalarType,
    span: Span,
) -> Result<(), Diagnostic> {
    use crate::const_fn_check::ExprType as CfType;
    match inner {
        CfType::Unknown => Ok(()),
        CfType::UntypedInt if target.is_fixed() => Ok(()),
        CfType::Scalar(src) if src.is_fixed() || target.is_fixed() => {
            if convert_fixed_bits(0, *src, target).is_some()
                && !matches!((*src, target), (ScalarType::Word | ScalarType::U64, _))
            {
                Ok(())
            } else {
                Err(fixed_mismatch(
                    span,
                    format!(
                        "unsupported cast from `{}` to `{}`; fixed-point casts support `q16 <-> i32`, `q32 <-> i64`, and `q16 <-> q32`",
                        src.name(),
                        target.name()
                    ),
                ))
            }
        }
        _ => Ok(()),
    }
}

pub(crate) fn eval_const_fixed_cast(
    bits: u64,
    source: Option<ScalarType>,
    target: ScalarType,
    span: Span,
) -> Result<u64, Diagnostic> {
    match source {
        None if target.is_fixed() => {
            if bits == 0 {
                Ok(0)
            } else {
                check_fixed_literal(target, bits, span)?;
                Ok(0)
            }
        }
        Some(src) if src.is_fixed() || target.is_fixed() => {
            if matches!(src, ScalarType::Word | ScalarType::U64) {
                return Err(fixed_mismatch(
                    span,
                    format!(
                        "unsupported cast from `{}` to `{}`; fixed-point casts support `q16 <-> i32`, `q32 <-> i64`, and `q16 <-> q32`",
                        src.name(),
                        target.name()
                    ),
                ));
            }
            convert_fixed_bits(bits, src, target).ok_or_else(|| {
                fixed_mismatch(
                    span,
                    format!(
                        "unsupported cast from `{}` to `{}`; fixed-point casts support `q16 <-> i32`, `q32 <-> i64`, and `q16 <-> q32`",
                        src.name(),
                        target.name()
                    ),
                )
            })
        }
        _ => Ok(bits),
    }
}

pub(crate) fn is_const_fixed_call(name: &Name) -> bool {
    if name.text == "qmul" {
        return true;
    }
    let Some((owner, method)) = name.text.split_once("::") else {
        return false;
    };
    matches!(owner, "q16" | "q32") && matches!(method, "from_raw" | "to_raw" | "from_int")
}

pub(crate) fn check_const_fixed(
    name: &Name,
    const_args: bool,
    args: &[crate::const_fn_check::ExprType],
) -> Result<crate::const_fn_check::ExprType, Diagnostic> {
    use crate::const_fn_check::ExprType as CfType;
    let span = name.span;
    if const_args {
        return Err(Diagnostic::new(
            Code::InvalidConst,
            span,
            format!("`{}` takes no const arguments", name.text),
        ));
    }
    if name.text == "qmul" {
        if args.len() != 2 {
            return Err(Diagnostic::new(
                Code::WrongArity,
                span,
                format!("`qmul` expects 2 arguments, found {}", args.len()),
            ));
        }
        return match (&args[0], &args[1]) {
            (CfType::Scalar(ScalarType::Q16), CfType::Scalar(ScalarType::Q16)) => {
                Ok(CfType::Scalar(ScalarType::Q16))
            }
            (CfType::Scalar(ScalarType::Q32), CfType::Scalar(ScalarType::Q32)) => {
                Ok(CfType::Scalar(ScalarType::Q32))
            }
            (CfType::Unknown, _) | (_, CfType::Unknown) => Ok(CfType::Unknown),
            _ => Err(fixed_mismatch(
                span,
                "`qmul` requires two matching `q16` or two matching `q32` operands",
            )),
        };
    }
    if args.len() != 1 {
        return Err(Diagnostic::new(
            Code::WrongArity,
            span,
            format!("`{}` expects 1 argument, found {}", name.text, args.len()),
        ));
    }
    let arg = &args[0];
    let ok = match name.text.as_str() {
        "q16::from_raw" => matches!(
            arg,
            CfType::Scalar(ScalarType::I32 | ScalarType::Word)
                | CfType::UntypedInt
                | CfType::Unknown
        ),
        "q16::to_raw" => matches!(arg, CfType::Scalar(ScalarType::Q16) | CfType::Unknown),
        "q16::from_int" => matches!(
            arg,
            CfType::Scalar(ScalarType::I8 | ScalarType::I16 | ScalarType::I32 | ScalarType::Word)
                | CfType::UntypedInt
                | CfType::Unknown
        ),
        "q32::from_raw" => matches!(
            arg,
            CfType::Scalar(ScalarType::I64 | ScalarType::Word)
                | CfType::UntypedInt
                | CfType::Unknown
        ),
        "q32::to_raw" => matches!(arg, CfType::Scalar(ScalarType::Q32) | CfType::Unknown),
        "q32::from_int" => matches!(
            arg,
            CfType::Scalar(
                ScalarType::I8
                    | ScalarType::I16
                    | ScalarType::I32
                    | ScalarType::I64
                    | ScalarType::Word
            ) | CfType::UntypedInt
                | CfType::Unknown
        ),
        _ => return Err(fixed_mismatch(span, "unknown fixed-point associated call")),
    };
    if !ok {
        return Err(fixed_mismatch(
            span,
            format!("invalid operand type for `{}`", name.text),
        ));
    }
    let out = match name.text.as_str() {
        "q16::from_raw" | "q16::from_int" => ScalarType::Q16,
        "q16::to_raw" => ScalarType::I32,
        "q32::from_raw" | "q32::from_int" => ScalarType::Q32,
        "q32::to_raw" => ScalarType::I64,
        _ => return Err(fixed_mismatch(span, "unknown fixed-point associated call")),
    };
    Ok(CfType::Scalar(out))
}

pub(crate) fn eval_const_fixed(
    name: &Name,
    const_args: bool,
    values: &[ConstValue],
) -> Result<ConstValue, Diagnostic> {
    let span = name.span;
    if const_args {
        return Err(Diagnostic::new(
            Code::InvalidConst,
            span,
            format!("`{}` takes no const arguments", name.text),
        ));
    }
    if name.text == "qmul" {
        if values.len() != 2 {
            return Err(Diagnostic::new(
                Code::WrongArity,
                span,
                format!("`qmul` expects 2 arguments, found {}", values.len()),
            ));
        }
        return match (&values[0], &values[1]) {
            (ConstValue::Scalar(ScalarType::Q16, a), ConstValue::Scalar(ScalarType::Q16, b)) => {
                Ok(ConstValue::Scalar(
                    ScalarType::Q16,
                    u64::from(qmul_q16_bits(*a as u32, *b as u32)),
                ))
            }
            (ConstValue::Scalar(ScalarType::Q32, a), ConstValue::Scalar(ScalarType::Q32, b)) => {
                Ok(ConstValue::Scalar(ScalarType::Q32, qmul_q32_bits(*a, *b)))
            }
            _ => Err(fixed_mismatch(
                span,
                "`qmul` requires two matching `q16` or two matching `q32` operands",
            )),
        };
    }
    if values.len() != 1 {
        return Err(Diagnostic::new(
            Code::WrongArity,
            span,
            format!("`{}` expects 1 argument, found {}", name.text, values.len()),
        ));
    }
    let (owner, method) = name
        .text
        .split_once("::")
        .ok_or_else(|| fixed_mismatch(span, "invalid fixed-point call"))?;
    let val = &values[0];
    match (owner, method) {
        ("q16", "from_raw") => {
            let bits = match val {
                ConstValue::Scalar(ScalarType::I32, v) => *v as u32,
                ConstValue::Word(v) if *v <= i32::MAX as u32 => *v,
                ConstValue::Wide(v) if *v <= i32::MAX as u64 => *v as u32,
                ConstValue::Word(_) | ConstValue::Wide(_) => {
                    return Err(fixed_mismatch(
                        span,
                        "`q16::from_raw` literal out of i32 range",
                    ));
                }
                ConstValue::Integer(n) => i32::try_from(*n)
                    .map_err(|_| fixed_mismatch(span, "`q16::from_raw` literal out of i32 range"))?
                    as u32,
                _ => {
                    return Err(fixed_mismatch(
                        span,
                        "`q16::from_raw` requires an `i32` operand",
                    ));
                }
            };
            Ok(ConstValue::Scalar(ScalarType::Q16, u64::from(bits)))
        }
        ("q16", "to_raw") => match val {
            ConstValue::Scalar(ScalarType::Q16, v) => Ok(ConstValue::Scalar(ScalarType::I32, *v)),
            _ => Err(fixed_mismatch(
                span,
                "`q16::to_raw` requires a `q16` operand",
            )),
        },
        ("q16", "from_int") => {
            let n = extract_signed_int(val, span, "q16::from_int", true)?;
            if n < i128::from(i16::MIN) || n > i128::from(i16::MAX) {
                return Err(fixed_mismatch(
                    span,
                    format!("`q16::from_int` value {n} is out of range (-32768..=32767)"),
                ));
            }
            Ok(ConstValue::Scalar(
                ScalarType::Q16,
                u64::from(((n as i32) << 16) as u32),
            ))
        }
        ("q32", "from_raw") => {
            let bits = match val {
                ConstValue::Scalar(ScalarType::I64, v) => *v,
                ConstValue::Word(v) => u64::from(*v),
                ConstValue::Wide(v) if *v <= i64::MAX as u64 => *v,
                ConstValue::Wide(_) => {
                    return Err(fixed_mismatch(
                        span,
                        "`q32::from_raw` literal out of i64 range",
                    ));
                }
                ConstValue::Integer(n) => i64::try_from(*n)
                    .map_err(|_| fixed_mismatch(span, "`q32::from_raw` literal out of i64 range"))?
                    as u64,
                _ => {
                    return Err(fixed_mismatch(
                        span,
                        "`q32::from_raw` requires an `i64` operand",
                    ));
                }
            };
            Ok(ConstValue::Scalar(ScalarType::Q32, bits))
        }
        ("q32", "to_raw") => match val {
            ConstValue::Scalar(ScalarType::Q32, v) => Ok(ConstValue::Scalar(ScalarType::I64, *v)),
            _ => Err(fixed_mismatch(
                span,
                "`q32::to_raw` requires a `q32` operand",
            )),
        },
        ("q32", "from_int") => {
            let n = extract_signed_int(val, span, "q32::from_int", false)?;
            if n < i128::from(i32::MIN) || n > i128::from(i32::MAX) {
                return Err(fixed_mismatch(
                    span,
                    format!("`q32::from_int` value {n} is out of i32 range"),
                ));
            }
            Ok(ConstValue::Scalar(
                ScalarType::Q32,
                (i64::from(n as i32) << 32) as u64,
            ))
        }
        _ => Err(fixed_mismatch(span, "unknown fixed-point associated call")),
    }
}

fn extract_signed_int(
    val: &ConstValue,
    span: Span,
    call: &str,
    q16_only: bool,
) -> Result<i128, Diagnostic> {
    match val {
        ConstValue::Word(v) => Ok(i128::from(*v)),
        ConstValue::Wide(v) => Ok(i128::from(*v)),
        ConstValue::Integer(n) => Ok(*n),
        ConstValue::Scalar(ScalarType::I8, v) => Ok(i128::from(*v as i8)),
        ConstValue::Scalar(ScalarType::I16, v) => Ok(i128::from(*v as i16)),
        ConstValue::Scalar(ScalarType::I32, v) => Ok(i128::from(*v as i32)),
        ConstValue::Scalar(ScalarType::I64, v) if !q16_only => Ok(i128::from(*v as i64)),
        _ => Err(fixed_mismatch(
            span,
            format!("`{call}` requires a signed integer operand"),
        )),
    }
}
