//! The bit- and byte-order intrinsics as read-only R-MIR expressions
//! (`crate::ops`): `llvm.bitreverse` at any width and `llvm.bswap.i32`.
//! Each one is a sum (an `|` of disjoint words) of masked shifts of its
//! operand, so it computes into its value's fresh ancilla and the
//! uncompute half clears it again: no word is erased.

use crate::ops::{bin, lit, shift};
use recant_ast::ast::{BinOp, Expr, ShiftOp};

/// `llvm.bitreverse` at width `w`: bit `i` moved to bit `w - 1 - i`, one
/// masked shift per bit, the disjoint words or-ed.
pub(crate) fn bitreverse(a: &Expr, w: u32) -> Expr {
    (0..w)
        .map(|i| {
            let bit = bin(BinOp::And, shift(ShiftOp::Right, a.clone(), i), lit(1));
            shift(ShiftOp::Left, bit, w - 1 - i)
        })
        .reduce(|x, y| bin(BinOp::Or, x, y))
        .unwrap_or_else(|| lit(0))
}

/// `llvm.bswap.i32`: bytes `b3 b2 b1 b0` (`b0` the low byte) to `b0 b1 b2
/// b3`, as `(a << 24) | ((a & 0xff00) << 8) | ((a >> 8) & 0xff00) | (a >>
/// 24)` on the 32-bit word (the readers take only `i32`).
pub(crate) fn bswap(a: &Expr) -> Expr {
    let low = shift(ShiftOp::Left, a.clone(), 24);
    let b1 = shift(ShiftOp::Left, bin(BinOp::And, a.clone(), lit(0xff00)), 8);
    let b2 = bin(BinOp::And, shift(ShiftOp::Right, a.clone(), 8), lit(0xff00));
    let high = shift(ShiftOp::Right, a.clone(), 24);
    [b1, b2, high]
        .into_iter()
        .fold(low, |x, y| bin(BinOp::Or, x, y))
}

/// Signed 32-bit addition overflow flag (`((a ^ (a + b)) & (b ^ (a + b))) >> 31`).
pub(crate) fn sadd_overflow(a: &Expr, b: &Expr) -> Expr {
    let sum = bin(BinOp::Add, a.clone(), b.clone());
    shift(
        ShiftOp::Right,
        bin(
            BinOp::And,
            bin(BinOp::Xor, a.clone(), sum.clone()),
            bin(BinOp::Xor, b.clone(), sum),
        ),
        31,
    )
}

/// Signed 32-bit subtraction overflow flag (`((a ^ b) & (a ^ (a - b))) >> 31`).
pub(crate) fn ssub_overflow(a: &Expr, b: &Expr) -> Expr {
    let diff = bin(BinOp::Sub, a.clone(), b.clone());
    shift(
        ShiftOp::Right,
        bin(
            BinOp::And,
            bin(BinOp::Xor, a.clone(), b.clone()),
            bin(BinOp::Xor, a.clone(), diff),
        ),
        31,
    )
}

#[cfg(test)]
mod tests {
    use crate::ops::{eval, lit};
    use recant_ast::ast::Expr;
    use recant_ast::ast::ExprKind;

    /// `e` with every variable read replaced by the literal `v`.
    fn at(e: &Expr, v: u32) -> Expr {
        let mut e = e.clone();
        fn walk(e: &mut Expr, v: u32) {
            match &mut e.kind {
                ExprKind::Var(_) => *e = lit(v),
                ExprKind::Bin(_, a, b) => {
                    walk(a, v);
                    walk(b, v);
                }
                ExprKind::Shift(_, a, _) | ExprKind::Not(a) => walk(a, v),
                ExprKind::Wide(_, args) => args.iter_mut().for_each(|a| walk(a, v)),
                ExprKind::Lit(_) => {}
            }
        }
        walk(&mut e, v);
        e
    }

    /// `b0 b1 b2 b3 -> b3 b2 b1 b0`, equal to Rust's `swap_bytes`.
    #[test]
    fn bswap_reverses_the_four_bytes() {
        let e = super::bswap(&crate::ops::var("a"));
        for v in [
            0,
            1,
            0x1234_5678,
            0xdead_beef,
            0xff00_00ff,
            u32::MAX,
            0x8000_0000,
        ] {
            assert_eq!(eval(&at(&e, v)), Some(v.swap_bytes()), "{v:#x}");
        }
        assert_eq!(eval(&at(&e, 0x1122_3344)), Some(0x4433_2211));
    }
}
