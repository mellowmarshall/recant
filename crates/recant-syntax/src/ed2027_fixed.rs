#![doc = "Edition 2027 native fixed-point scalar types (`q16`, `q32`) rounding, operator checks, and conversions."]

use crate::engine::MAX_DEPTH;
use crate::read::too_deep;
use crate::read_expr::Value;
use crate::signed::{self, At};
use crate::types::{ExprType, ScalarType};
use crate::wide64::{self, bin, lit};
use recant_ast::ast::{BinOp, Expr, ExprKind, ShiftOp};
use recant_ast::diag::{Code, Diagnostic};
use recant_ast::span::Span;

#[doc = "Round-to-nearest ties-toward-+infinity arithmetic shift matching `recant-workloads::q16::round_shift`."]
pub(crate) fn round_shift(v: i128, s: u32) -> i128 {
    if s == 0 {
        v
    } else {
        (v >> s) + ((v >> (s - 1)) & 1)
    }
}

#[doc = "Exact Q16.16 product rounded to nearest with ties toward +infinity."]
pub(crate) fn qmul_q16_bits(a: u32, b: u32) -> u32 {
    let prod = i128::from(a as i32) * i128::from(b as i32);
    round_shift(prod, 16) as i32 as u32
}

#[doc = "Exact Q32.32 product rounded to nearest with ties toward +infinity."]
pub(crate) fn qmul_q32_bits(a: u64, b: u64) -> u64 {
    let prod = i128::from(a as i64) * i128::from(b as i64);
    round_shift(prod, 32) as i64 as u64
}

pub(crate) fn fixed_mismatch(span: Span, msg: impl Into<String>) -> Diagnostic {
    Diagnostic::new(Code::TypeMismatch, span, msg)
}

pub(crate) fn shift_const(a: Expr, op: ShiftOp, amount: u32, span: Span) -> Expr {
    if let ExprKind::Lit(v) = a.kind {
        let word = match op {
            ShiftOp::Left => v.checked_shl(amount),
            ShiftOp::Right => v.checked_shr(amount),
        };
        return lit(word.unwrap_or(0), span);
    }
    Expr {
        kind: ExprKind::Shift(op, Box::new(a), amount),
        span,
    }
}

pub(crate) fn check_fixed_literal(
    target: ScalarType,
    value: u64,
    span: Span,
) -> Result<(), Diagnostic> {
    if value == 0 {
        return Ok(());
    }
    Err(fixed_mismatch(
        span,
        format!(
            "integer literal requires explicit conversion to `{}` (use `{}::from_raw(...)` or `{}::from_int(...)`)",
            target.name(),
            target.name(),
            target.name()
        ),
    ))
}

pub(crate) fn check_fixed_bin_op(
    op: BinOp,
    ty: ScalarType,
    rhs_zero: bool,
    span: Span,
) -> Result<(), Diagnostic> {
    if !ty.is_fixed() {
        return Ok(());
    }
    match op {
        BinOp::Add | BinOp::Sub | BinOp::Xor | BinOp::And | BinOp::Or | BinOp::Eq | BinOp::Lt => {
            Ok(())
        }
        BinOp::Mul => Err(fixed_mismatch(
            span,
            format!(
                "raw `*` cannot be used on fixed-point `{}`; use `qmul(a, b)` for rounded fixed-point multiplication",
                ty.name()
            ),
        )),
        BinOp::Div | BinOp::SDiv | BinOp::Rem | BinOp::SRem => {
            let msg = if rhs_zero {
                format!(
                    "division by zero is not permitted on fixed-point `{}`",
                    ty.name()
                )
            } else {
                format!(
                    "raw division or remainder cannot be used directly on fixed-point `{}`",
                    ty.name()
                )
            };
            Err(fixed_mismatch(span, msg))
        }
        BinOp::Shl | BinOp::Shr | BinOp::Sar => Err(fixed_mismatch(
            span,
            format!(
                "bit shift cannot be applied directly to fixed-point `{}`; convert via `{}::to_raw(...)` first",
                ty.name(),
                ty.name()
            ),
        )),
    }
}

pub(crate) fn convert_fixed_bits(bits: u64, source: ScalarType, target: ScalarType) -> Option<u64> {
    match (source, target) {
        (ScalarType::Q16, ScalarType::Q16)
        | (ScalarType::Q16, ScalarType::I32)
        | (ScalarType::I32, ScalarType::Q16) => Some(bits as u32 as u64),
        (ScalarType::Q32, ScalarType::Q32)
        | (ScalarType::Q32, ScalarType::I64)
        | (ScalarType::I64, ScalarType::Q32) => Some(bits),
        (ScalarType::Q16, ScalarType::Q32) => Some((i64::from(bits as u32 as i32) << 16) as u64),
        (ScalarType::Q32, ScalarType::Q16) => {
            Some(round_shift(i128::from(bits as i64), 16) as i32 as u32 as u64)
        }
        (ScalarType::Word | ScalarType::U64, ScalarType::Q16 | ScalarType::Q32) if bits == 0 => {
            Some(0)
        }
        _ => None,
    }
}

pub(crate) fn convert_fixed(
    value: Value,
    source: ScalarType,
    target: ScalarType,
    span: Span,
) -> Result<Value, Diagnostic> {
    let previous = value.depth;
    let taint = value.taint.clone();
    let out = match (source, target) {
        (ScalarType::Q16, ScalarType::Q16) | (ScalarType::Q32, ScalarType::Q32) => value,
        (ScalarType::Q16, ScalarType::I32) => {
            Value::word(value.lo, ExprType::Known(ScalarType::I32), taint)
        }
        (ScalarType::I32, ScalarType::Q16) => {
            Value::word(value.lo, ExprType::Known(ScalarType::Q16), taint)
        }
        (ScalarType::Q32, ScalarType::I64) => {
            Value::wide(value.pair(), ScalarType::I64, taint, false)
        }
        (ScalarType::I64, ScalarType::Q32) => {
            Value::wide(value.pair(), ScalarType::Q32, taint, false)
        }
        (ScalarType::Q16, ScalarType::Q32) => {
            crate::wide_expr::ensure_budget(&value, None, span)?;
            let at = At {
                op: span,
                whole: span,
            };
            let lo = shift_const(value.lo.clone(), ShiftOp::Left, 16, span);
            let hi = signed::shift_right(value.lo, 16, at);
            Value::wide([lo, hi], ScalarType::Q32, taint, false)
        }
        (ScalarType::Q32, ScalarType::Q16) => {
            crate::wide_expr::ensure_budget(&value, None, span)?;
            let [lo, hi] = value.pair();
            let shifted = bin(
                BinOp::Or,
                shift_const(lo.clone(), ShiftOp::Right, 16, span),
                shift_const(hi, ShiftOp::Left, 16, span),
                span,
            );
            let round = bin(
                BinOp::And,
                shift_const(lo, ShiftOp::Right, 15, span),
                lit(1, span),
                span,
            );
            Value::word(
                bin(BinOp::Add, shifted, round, span),
                ExprType::Known(ScalarType::Q16),
                taint,
            )
        }
        (_, ScalarType::Q16) if value.narrow_literal == Some(0) => {
            Value::word(lit(0, span), ExprType::Known(ScalarType::Q16), taint)
        }
        (_, ScalarType::Q32) if value.narrow_literal == Some(0) => {
            Value::wide(wide64::literal(0, span), ScalarType::Q32, taint, false)
        }
        _ => {
            return Err(fixed_mismatch(
                span,
                format!(
                    "unsupported cast from `{}` to `{}`; fixed-point casts support `q16 <-> i32`, `q32 <-> i64`, and `q16 <-> q32`",
                    source.name(),
                    target.name()
                ),
            ));
        }
    };
    let mut out = out;
    out.set_span(span);
    out.depth = previous + 1;
    if out.depth > MAX_DEPTH {
        return Err(too_deep(span, false));
    }
    Ok(out)
}

pub(crate) fn is_fixed_assoc(ty: ScalarType, method: &str) -> bool {
    ty.is_fixed() && matches!(method, "from_raw" | "to_raw" | "from_int")
}
