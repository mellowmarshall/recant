//! Expression pattern matchers and immediate classification for
//! instruction selection ([`super::Sel`]).

use recant_mir::ir::{BinOp, Expr, ShiftOp};

/// An `ADDI` immediate for `v`, if it fits with its negation (`-32767..=32767`).
pub(super) fn imm(v: u32) -> Option<i16> {
    let s = v as i32;
    match (-32767..=32767).contains(&s) {
        true => Some(s as i16),
        false => None,
    }
}

/// Strip `0 ^` / `^ 0` wrappers (no variables dropped, exact 32-bit identity).
pub(super) fn strip_xor_zero(mut e: &Expr) -> &Expr {
    while let Expr::Bin(BinOp::Xor, a, b) = e {
        if matches!(a.as_ref(), Expr::Lit(0)) {
            e = b;
        } else if matches!(b.as_ref(), Expr::Lit(0)) {
            e = a;
        } else {
            break;
        }
    }
    e
}

/// Strip outer `0 ^` / `^ 0` and `!!` wrappers (no variables dropped; `CSWAP`
/// already tests `rc != 0`, matching `backend_struct`'s `not(not(rc))`).
pub(super) fn unwrap_bool_cond(mut e: &Expr) -> &Expr {
    loop {
        e = strip_xor_zero(e);
        if let Expr::Not(a) = e
            && let Expr::Not(b) = a.as_ref()
        {
            e = b;
            continue;
        }
        return e;
    }
}

/// Does `e` always evaluate to 0 or 1 for every value of every variable
/// (the same bound `recant_smt::backend_terms::term_max(t) <= 1` proves)?
pub(super) fn is_bool(e: &Expr) -> bool {
    match e {
        Expr::Lit(0 | 1) | Expr::Not(_) | Expr::Bin(BinOp::Eq | BinOp::Lt, ..) => true,
        Expr::Shift(ShiftOp::Right, _, k) => *k >= 31,
        Expr::Bin(BinOp::And, a, b) => is_bool(a) || is_bool(b),
        Expr::Bin(BinOp::Or | BinOp::Xor | BinOp::Mul, a, b) => is_bool(a) && is_bool(b),
        _ => false,
    }
}

/// Is `e` the negation `0 - b` of a boolean expression?
pub(super) fn is_neg_bool(e: &Expr) -> bool {
    matches!(e, Expr::Bin(BinOp::Sub, a, b) if matches!(a.as_ref(), Expr::Lit(0)) && is_bool(b))
}

/// Match `b ^ (c * (a ^ b))` (in any commutative order) with `is_bool(c)`:
/// returns `(c, a, b)`.
pub(super) fn match_select(e: &Expr) -> Option<(&Expr, &Expr, &Expr)> {
    let Expr::Bin(BinOp::Xor, lhs, rhs) = e else {
        return None;
    };
    for (b, mul) in [(lhs.as_ref(), rhs.as_ref()), (rhs.as_ref(), lhs.as_ref())] {
        let Expr::Bin(BinOp::Mul, m1, m2) = mul else {
            continue;
        };
        for (c, diff) in [(m1.as_ref(), m2.as_ref()), (m2.as_ref(), m1.as_ref())] {
            if !is_bool(c) {
                continue;
            }
            let Expr::Bin(BinOp::Xor, d1, d2) = diff else {
                continue;
            };
            if d2.as_ref() == b {
                return Some((c, d1.as_ref(), b));
            }
            if d1.as_ref() == b {
                return Some((c, d2.as_ref(), b));
            }
        }
    }
    None
}

/// Match `c * x` or `x * c` where `is_bool(c)` and the unwrapped condition
/// `sc = unwrap_bool_cond(c)` is not a literal: returns `(c, sc, strip_xor_zero(x))`.
pub(super) fn match_bool_mul<'a>(
    a: &'a Expr,
    b: &'a Expr,
) -> Option<(&'a Expr, &'a Expr, &'a Expr)> {
    let pick = |cand: &'a Expr, other: &'a Expr| {
        if is_bool(cand) {
            let sc = unwrap_bool_cond(cand);
            if !matches!(sc, Expr::Lit(_)) {
                return Some((cand, sc, strip_xor_zero(other)));
            }
        }
        None
    };
    pick(a, b).or_else(|| pick(b, a))
}

/// Match `k + x`, `x + k`, or `x - k` where `±k` fits [`imm`] and `x` is a
/// non-trivial non-additive expression (not `Lit`, `Val`, `Add`, `Sub`, or
/// `Mul`): returns `(x, signed_imm)` so [`super::Sel::fresh`] computes `x`
/// directly into `t` and emits `ADDI t, signed_imm` in place.
pub(super) fn match_const_offset(e: &Expr) -> Option<(&Expr, i16)> {
    let non_add = |x: &Expr| {
        !matches!(
            x,
            Expr::Lit(_) | Expr::Val(_) | Expr::Bin(BinOp::Add | BinOp::Sub | BinOp::Mul, ..)
        )
    };
    match e {
        Expr::Bin(BinOp::Add, a, b) => match (a.as_ref(), b.as_ref()) {
            (Expr::Lit(k), x) | (x, Expr::Lit(k)) if non_add(x) => imm(*k).map(|i| (x, i)),
            _ => None,
        },
        Expr::Bin(BinOp::Sub, a, b) => match b.as_ref() {
            Expr::Lit(k) if non_add(a) => imm(k.wrapping_neg()).map(|i| (a.as_ref(), i)),
            _ => None,
        },
        _ => None,
    }
}

/// Match `(a == 0)` / `(0 == a)`: returns the non-zero side when one operand
/// of an equality is `Expr::Lit(0)`.
pub(super) fn match_eq_zero<'a>(a: &'a Expr, b: &'a Expr) -> Option<&'a Expr> {
    match (strip_xor_zero(a), strip_xor_zero(b)) {
        (Expr::Lit(0), other) | (other, Expr::Lit(0)) => Some(other),
        _ => None,
    }
}

/// Match a branch condition `!(a == b)` with no zero side ([`match_eq_zero`],
/// the boundary `xor_not` keeps): returns `(a, b)`, whose `a ^ b` is nonzero
/// exactly when the condition holds (#769).
pub(crate) fn match_branch_ne(x: &Expr) -> Option<(&Expr, &Expr)> {
    let Expr::Not(inner) = x else {
        return None;
    };
    match inner.as_ref() {
        Expr::Bin(BinOp::Eq, a, b) if match_eq_zero(a, b).is_none() => Some((a, b)),
        _ => None,
    }
}

/// Whether `e` is an equality `a == b` with no zero side ([`match_eq_zero`],
/// the inner form [`match_branch_ne`] matches): its negation lowers as
/// `a ^ b` (#769), so a loop exiting on it defers its return part (#770).
pub(crate) fn is_nonzero_eq(e: &Expr) -> bool {
    matches!(e, Expr::Bin(BinOp::Eq, a, b) if match_eq_zero(a, b).is_none())
}

/// Whether `e` is a zero equality `v == 0` or `0 == v` on a value: its
/// negation branches directly on `v`'s register when `v` is resident
/// (#692), so a loop in a memory module exiting on it defers its return
/// part (#784).
pub(crate) fn is_zero_eq(e: &Expr) -> bool {
    matches!(e, Expr::Bin(BinOp::Eq, a, b) if matches!(
        (a.as_ref(), b.as_ref()),
        (Expr::Val(_), Expr::Lit(0)) | (Expr::Lit(0), Expr::Val(_))
    ))
}

/// Lowering form for a boolean-guarded `&` (`neg_side & bool_side`) into
/// `SLTUX` (`lhs <u rhs`, identical to `(!lhs) & rhs` whenever `rhs` is 0 or 1).
pub(super) enum BoolAndLt<'a> {
    /// `(!x) & b`, `(x == 0) & b`, or `(x ^ 1) & b` (`is_bool(x)`): `x <u b`.
    Direct(&'a Expr, &'a Expr),
    /// `(u == v) & b` (nonzero difference): `zero_diff(u, v) <u b`.
    Eq(&'a Expr, &'a Expr, &'a Expr),
}

/// Match `a & b` (either order) where one side is boolean (`is_bool`) and the
/// other is a negation, equality, or `bool ^ 1`, avoiding `Op::Not` or `XORI 1`.
/// Prefers `Eq`/`Not` over `Xor(_, 1)` when both sides qualify.
pub(super) fn match_bool_and_lt<'a>(a: &'a Expr, b: &'a Expr) -> Option<BoolAndLt<'a>> {
    let as_eq_or_not = |neg: &'a Expr, bool_s: &'a Expr| -> Option<BoolAndLt<'a>> {
        if !is_bool(bool_s) {
            return None;
        }
        match strip_xor_zero(neg) {
            Expr::Bin(BinOp::Eq, u, v) => match match_eq_zero(u, v) {
                Some(other) => Some(BoolAndLt::Direct(other, bool_s)),
                None => Some(BoolAndLt::Eq(u, v, bool_s)),
            },
            Expr::Not(x)
                if !matches!(
                    strip_xor_zero(x),
                    Expr::Not(_) | Expr::Bin(BinOp::Eq, ..) | Expr::Lit(_)
                ) =>
            {
                Some(BoolAndLt::Direct(x, bool_s))
            }
            _ => None,
        }
    };
    let as_xor1 = |neg: &'a Expr, bool_s: &'a Expr| -> Option<BoolAndLt<'a>> {
        if !is_bool(bool_s) {
            return None;
        }
        let Expr::Bin(BinOp::Xor, u, v) = strip_xor_zero(neg) else {
            return None;
        };
        match (strip_xor_zero(u), strip_xor_zero(v)) {
            (Expr::Lit(1), x) | (x, Expr::Lit(1)) if is_bool(x) => {
                Some(BoolAndLt::Direct(x, bool_s))
            }
            _ => None,
        }
    };
    as_eq_or_not(a, b)
        .or_else(|| as_eq_or_not(b, a))
        .or_else(|| as_xor1(a, b))
        .or_else(|| as_xor1(b, a))
}

/// A conservative mask of the bits that can be 1 in `e`: for every value of
/// every variable, `eval(e) & !possible_bits(e) == 0`.
///
/// Invariant (#751): `recant_smt::backend_terms_bits::possible_bits` of
/// `backend_terms::expr(e)` is a subset of `possible_bits(e)`, so a pair
/// with `pa != u32::MAX && pb != u32::MAX && (pa & pb) == 0` is also proven
/// disjoint by the structural check without hitting its `Const(u32::MAX)`
/// short-circuit (which simplifies `u32::MAX | b` to `u32::MAX` instead of
/// `u32::MAX ^ b`). The `*` rule is weaker than the term side for the same
/// subset invariant: `u32::MAX * z` scales into a sum there.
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
            if ma <= 1 {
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

/// Can no bit be 1 in both `a` and `b`, with neither side able to fold to
/// `u32::MAX`? Then `a | b == a ^ b` and `backend_terms::bin(Or)` rewrites
/// it to `xor(a, b)` rather than short-circuiting to `Const(u32::MAX)`.
pub(super) fn disjoint_or(a: &Expr, b: &Expr) -> bool {
    let (pa, pb) = (possible_bits(a), possible_bits(b));
    pa != u32::MAX && pb != u32::MAX && (pa & pb) == 0
}

/// Expression whose `backend_terms` normal form is always Atom / Shift / Not
/// (never Const, Sum, or Xor).
fn plain(e: &Expr) -> bool {
    match strip_xor_zero(e) {
        Expr::Val(_) => true,
        Expr::Shift(_, p, 1..=31) | Expr::Not(p) => plain(p),
        _ => false,
    }
}

/// Match `y ^ u32::MAX` / `u32::MAX ^ y` (under `0 ^` wrappers) with
/// [`plain`] `y`, whose term is `T::Xor(u32::MAX, [y])`: returns `y`.
fn match_not_mask(e: &Expr) -> Option<&Expr> {
    let Expr::Bin(BinOp::Xor, p, q) = strip_xor_zero(e) else {
        return None;
    };
    let other = match (strip_xor_zero(p), strip_xor_zero(q)) {
        (Expr::Lit(u32::MAX), _) => q,
        (_, Expr::Lit(u32::MAX)) => p,
        _ => return None,
    };
    let y = strip_xor_zero(other);
    plain(y).then_some(y)
}

/// Lowering form of an AND-NOT `&` (#760), the same identities
/// `recant_smt::backend_terms::bin(And)` writes.
pub(super) enum Andn<'a> {
    /// `a & (y ^ u32::MAX)`: `a ^ (a & y)`, as `(a, y)`.
    One(&'a Expr, &'a Expr),
    /// `(x ^ u32::MAX) & (y ^ u32::MAX)`: `u32::MAX ^ x ^ y ^ (x & y)`.
    Both(&'a Expr, &'a Expr),
}

/// Match `a & b` (either order) as an AND-NOT ([`Andn`]): the NOT's
/// operand is [`plain`], and so is a lone NOT's other side, or a literal.
/// These are the leaves (`backend_terms::is_leaf`) over which
/// `backend_terms::bin(And)` writes the same identities. The literals `0`
/// and `u32::MAX` are left to `ANDX` for code size only: both sides of
/// the check build the term by the same `bin`.
pub(super) fn match_andn<'a>(a: &'a Expr, b: &'a Expr) -> Option<Andn<'a>> {
    let lone = |o: &Expr| {
        plain(o) || matches!(strip_xor_zero(o), Expr::Lit(k) if *k != 0 && *k != u32::MAX)
    };
    match (match_not_mask(a), match_not_mask(b)) {
        (Some(x), Some(y)) => Some(Andn::Both(x, y)),
        (Some(y), None) if lone(b) => Some(Andn::One(b, y)),
        (None, Some(y)) if lone(a) => Some(Andn::One(a, y)),
        _ => None,
    }
}
