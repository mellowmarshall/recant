//! Expression patterns for the selector ([`super::select::Sel`]), slice 2:
//! the boolean select that maps to `CSWAP`, and the single-bit test that
//! maps to two shifts; slice 3: the disjoint `|` that maps as `^`. The same forms as the backend's selector
//! (`recant-backend`, `select::patterns`), restated here for the PE.

use recant_mir::ir::{BinOp, Expr, ShiftOp};

/// Does `e` always evaluate to 0 or 1, for every value of every variable?
pub(super) fn is_bool(e: &Expr) -> bool {
    match e {
        Expr::Lit(0 | 1) | Expr::Not(_) | Expr::Bin(BinOp::Eq | BinOp::Lt, ..) => true,
        Expr::Shift(ShiftOp::Right, _, k) => *k >= 31,
        Expr::Bin(BinOp::And, a, b) => is_bool(a) || is_bool(b),
        Expr::Bin(BinOp::Or | BinOp::Xor | BinOp::Mul, a, b) => is_bool(a) && is_bool(b),
        _ => false,
    }
}

/// Strip outer `0 ^`, `^ 0` and `!!`: the result is non-zero exactly when
/// `e` is (`CSWAP` tests `rc ≠ 0`).
pub(super) fn condition(mut e: &Expr) -> &Expr {
    loop {
        match e {
            Expr::Bin(BinOp::Xor, a, b) if matches!(a.as_ref(), Expr::Lit(0)) => e = b,
            Expr::Bin(BinOp::Xor, a, b) if matches!(b.as_ref(), Expr::Lit(0)) => e = a,
            Expr::Not(a) if matches!(a.as_ref(), Expr::Not(_)) => {
                let Expr::Not(b) = a.as_ref() else {
                    return e;
                };
                e = b;
            }
            _ => return e,
        }
    }
}

/// A select `y ^ (c * (x ^ y))` with `is_bool(c)`: `x` when `c` is 1,
/// else `y`.
pub(super) struct Select<'a> {
    /// The condition with [`condition`] applied.
    pub(super) c: &'a Expr,
    /// The arm taken when the condition holds.
    pub(super) x: &'a Expr,
    /// The arm taken otherwise.
    pub(super) y: &'a Expr,
}

/// Match `y ^ (c * (x ^ y))` in every commutative order of the three
/// operators, with `is_bool(c)`.
pub(super) fn select(e: &Expr) -> Option<Select<'_>> {
    let Expr::Bin(BinOp::Xor, lhs, rhs) = e else {
        return None;
    };
    for (y, mul) in [(lhs.as_ref(), rhs.as_ref()), (rhs.as_ref(), lhs.as_ref())] {
        let Expr::Bin(BinOp::Mul, m1, m2) = mul else {
            continue;
        };
        for (c, diff) in [(m1.as_ref(), m2.as_ref()), (m2.as_ref(), m1.as_ref())] {
            let Expr::Bin(BinOp::Xor, d1, d2) = diff else {
                continue;
            };
            if !is_bool(c) {
                continue;
            }
            let x = if d2.as_ref() == y {
                d1.as_ref()
            } else if d1.as_ref() == y {
                d2.as_ref()
            } else {
                continue;
            };
            return Some(Select {
                c: condition(c),
                x,
                y,
            });
        }
    }
    None
}

/// Match a single-bit test `!!(a & 2^k)`, `!((a & 2^k) == 0)` or
/// `!(0 == (a & 2^k))`, the mask on either side: returns `(a, k)`.
pub(super) fn bit_test(e: &Expr) -> Option<(&Expr, u32)> {
    let Expr::Not(inner) = e else {
        return None;
    };
    let masked = match inner.as_ref() {
        Expr::Not(x) => x.as_ref(),
        Expr::Bin(BinOp::Eq, a, b) => match (a.as_ref(), b.as_ref()) {
            (x, Expr::Lit(0)) | (Expr::Lit(0), x) => x,
            _ => return None,
        },
        _ => return None,
    };
    let Expr::Bin(BinOp::And, a, b) = masked else {
        return None;
    };
    match (a.as_ref(), b.as_ref()) {
        (x, Expr::Lit(m)) | (Expr::Lit(m), x) if m.is_power_of_two() => {
            Some((x, m.trailing_zeros()))
        }
        _ => None,
    }
}

/// A conservative mask of the bits that can be 1 in `e`: for every value
/// of every variable, `eval(e) & !possible_bits(e) == 0` (the backend's
/// `select::patterns::possible_bits`).
pub(super) fn possible_bits(e: &Expr) -> u32 {
    match e {
        Expr::Lit(k) => *k,
        Expr::Not(_) | Expr::Bin(BinOp::Eq | BinOp::Lt, ..) => 1,
        Expr::Shift(_, _, k) if *k >= 32 => 0,
        Expr::Shift(ShiftOp::Left, a, k) => possible_bits(a) << *k,
        Expr::Shift(ShiftOp::Right, a, k) => possible_bits(a) >> *k,
        Expr::Bin(BinOp::And, a, b) => possible_bits(a) & possible_bits(b),
        Expr::Bin(BinOp::Or | BinOp::Xor, a, b) => possible_bits(a) | possible_bits(b),
        Expr::Bin(BinOp::Mul, a, b) => {
            let (ma, mb) = (possible_bits(a), possible_bits(b));
            if ma == 0 || mb == 0 {
                0
            } else if ma <= 1 {
                mb
            } else if mb <= 1 {
                ma
            } else {
                u32::MAX
            }
        }
        Expr::Val(_) | Expr::Bin(BinOp::Add | BinOp::Sub, ..) => u32::MAX,
    }
}

/// Can no bit be 1 in both `a` and `b`? Then `a & b == 0` for every
/// input, so `a | b == a ^ b`.
pub(super) fn disjoint_or(a: &Expr, b: &Expr) -> bool {
    possible_bits(a) & possible_bits(b) == 0
}
