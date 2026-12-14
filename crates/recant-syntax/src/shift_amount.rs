//! Constant shift amounts (#2080): a shift whose amount reads as a closed
//! word, such as `9 - fft_log2(N)` once `N` is a number or a typed `const`,
//! lowers as the literal shift by that word when a literal amount type-checks
//! there. A literal shift keeps the run-time meaning: by 32 or more `<<` and
//! `>>` give 0, and `>>$` gives the sign fill.

use crate::types::ExprType;
use recant_ast::ast::{BinOp, Expr, ExprKind, ShiftOp};
use recant_ast::span::Span;

/// The literal amount of `lhs op amount`, if `op` is a shift and `amount`
/// reads no variable.
pub(crate) fn literal(op: BinOp, lhs: ExprType, rhs: ExprType, amount: &Expr) -> Option<u32> {
    if !op.is_shift() {
        return None;
    }
    match rhs {
        ExprType::Literal(k) => Some(k),
        ExprType::Known(ty) if ty.width().is_some() && !ty.is_wide() => {
            let k = closed(amount)?;
            let mut errors = Vec::new();
            crate::typecheck::check_shift(
                op,
                lhs,
                ExprType::Literal(k),
                Span::default(),
                &mut errors,
            );
            errors.is_empty().then_some(k)
        }
        _ => None,
    }
}

fn closed(e: &Expr) -> Option<u32> {
    match &e.kind {
        ExprKind::Lit(v) => Some(*v),
        ExprKind::Var(_) => None,
        ExprKind::Not(a) => Some(u32::from(closed(a)? == 0)),
        ExprKind::Shift(ShiftOp::Left, a, k) => BinOp::Shl.word(closed(a)?, *k),
        ExprKind::Shift(ShiftOp::Right, a, k) => BinOp::Shr.word(closed(a)?, *k),
        ExprKind::Bin(op, a, b) => op.word(closed(a)?, closed(b)?),
        ExprKind::Wide(lane, args) => {
            let [a0, a1, b0, b1] = &**args;
            lane.word([closed(a0)?, closed(a1)?, closed(b0)?, closed(b1)?])
        }
    }
}
