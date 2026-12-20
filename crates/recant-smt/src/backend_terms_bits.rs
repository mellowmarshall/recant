//! Trusted (#751): a conservative mask of the bits that can be 1 in a term
//! of [`crate::backend_terms`], so that its `bin(BinOp::Or, a, b)` writes
//! `a | b` as `a ^ b` when no bit can be 1 in both (`a | b == a ^ b`
//! whenever `a & b == 0`).
//!
//! Each rule is a transfer function the Tier 3 certs prove with Z3
//! (`tests/certs/backend_disjoint_or.rs`): for every word `x` with `x &
//! !m == 0`, the operator's result stays inside the rule's mask.
//!
//! Invariant: for every R-MIR expression `e`, `possible_bits(expr(e))` is a
//! subset of `recant_backend`'s `select::patterns::possible_bits(e)`, so
//! every `|` the backend splits into two exclusive-ors is also an `^` here.

use crate::backend_terms::{T, bit_mask, op_code};
use recant_mir::ir::BinOp;

fn tighten(lo: u32, hi: u32, s_bits: u32) -> (u32, u32, u32) {
    let bits = s_bits & bit_mask(hi);
    let hi = hi.min(bits);
    let bits = bits & bit_mask(hi);
    (lo.min(hi), hi, bits)
}

/// Single-pass bottom-up unsigned `(min, max, possible_bits)` bounds for `t`,
/// visiting each subterm once and tightening interval and bitmask together.
pub(crate) fn term_bounds(t: &T) -> (u32, u32, u32) {
    let (lo, hi, s_bits) = match t {
        T::Const(k) => (*k, *k, *k),
        T::Atom(_) => (0, u32::MAX, u32::MAX),
        T::Not(_) => (0, 1, 1),
        T::Mux(_, t, e) => {
            let (lt, ht, bt) = term_bounds(t);
            let (le, he, be) = term_bounds(e);
            (lt.min(le), ht.max(he), bt | be)
        }
        T::Shift(_, _, 32..) => (0, 0, 0),
        T::Shift(false, a, k) => {
            let (lo, hi, ba) = term_bounds(a);
            (lo >> k, hi >> k, ba >> *k)
        }
        T::Shift(true, a, k) => {
            let (lo, hi, ba) = term_bounds(a);
            let max = u64::from(hi) << k;
            let (rlo, rhi) = if max <= u64::from(u32::MAX) {
                (lo << k, max as u32)
            } else {
                (0, u32::MAX)
            };
            (rlo, rhi, ba << *k)
        }
        T::Rot(left, a, n) => {
            let s_bits = match n.as_ref() {
                T::Const(n) if *left => term_bounds(a).2.rotate_left(*n & 31),
                T::Const(n) => term_bounds(a).2.rotate_right(*n & 31),
                _ => u32::MAX,
            };
            (0, u32::MAX, s_bits)
        }
        T::Xor(k, ts) => {
            let mut hi = bit_mask(*k);
            let mut s_bits = *k;
            let mut maxes = Vec::with_capacity(ts.len());
            for x in ts {
                let (_, xhi, xb) = term_bounds(x);
                hi |= bit_mask(xhi);
                s_bits |= xb;
                maxes.push(xhi);
            }
            let and_of = |t: &T, u: &T| matches!(t, T::Bin(4, p, q) if **p == *u || **q == *u);
            match (*k, ts.as_slice()) {
                (0, [u, v]) => {
                    if and_of(v, u) {
                        hi = hi.min(maxes[0]);
                    }
                    if and_of(u, v) {
                        hi = hi.min(maxes[1]);
                    }
                }
                (_, [t]) if *k != 0 && and_of(t, &T::Const(*k)) => hi = hi.min(*k),
                _ => {}
            }
            (0, hi, s_bits)
        }
        T::Sum(k, ts) => {
            let (lo, hi) = sum_range(*k, ts);
            (lo, hi, u32::MAX)
        }
        T::Bin(code, a, b) => {
            if *code == op_code(BinOp::Lt) {
                (0, 1, 1)
            } else {
                let ((la, ha, ba), (lb, hb, bb)) = (term_bounds(a), term_bounds(b));
                match *code {
                    c if c == op_code(BinOp::And) => {
                        (0, (bit_mask(ha) & bit_mask(hb)).min(ha).min(hb), ba & bb)
                    }
                    c if c == op_code(BinOp::Or) => (0, bit_mask(ha) | bit_mask(hb), ba | bb),
                    c if c == op_code(BinOp::Mul) => {
                        let max = u64::from(ha) * u64::from(hb);
                        let (rlo, rhi) = if max <= u64::from(u32::MAX) {
                            ((u64::from(la) * u64::from(lb)) as u32, max as u32)
                        } else {
                            (0, u32::MAX)
                        };
                        let sb = match (ba, bb) {
                            (0, _) | (_, 0) => 0,
                            (1, _) => bb,
                            (_, 1) => ba,
                            _ => u32::MAX,
                        };
                        (rlo, rhi, sb)
                    }
                    _ => (0, u32::MAX, u32::MAX),
                }
            }
        }
    };
    tighten(lo, hi, s_bits)
}

fn sum_range(k: u32, ts: &[(T, u32)]) -> (u32, u32) {
    let (mut pmin, mut pmax) = (0i128, 0i128);
    let (mut nmin, mut nmax) = (0i128, 0i128);
    for (x, c) in ts {
        let (lo, hi, _) = term_bounds(x);
        if *c <= i32::MAX as u32 {
            let w = i128::from(*c);
            pmin = match pmin.checked_add(w * i128::from(lo)) {
                Some(v) => v,
                None => return (0, u32::MAX),
            };
            pmax = match pmax.checked_add(w * i128::from(hi)) {
                Some(v) => v,
                None => return (0, u32::MAX),
            };
        } else {
            let w = i128::from(c.wrapping_neg());
            nmin = match nmin.checked_add(w * i128::from(lo)) {
                Some(v) => v,
                None => return (0, u32::MAX),
            };
            nmax = match nmax.checked_add(w * i128::from(hi)) {
                Some(v) => v,
                None => return (0, u32::MAX),
            };
        }
    }
    if let (Some(base_lo), Some(pspan), Some(nspan)) = (
        i128::from(k)
            .checked_add(pmin)
            .and_then(|v| v.checked_sub(nmax)),
        pmax.checked_sub(pmin),
        nmax.checked_sub(nmin),
    ) && let Some(span) = pspan.checked_add(nspan)
    {
        let lo = base_lo.rem_euclid(1i128 << 32);
        if let Some(hi) = lo.checked_add(span)
            && hi <= i128::from(u32::MAX)
        {
            return (lo as u32, hi as u32);
        }
    }
    (0, u32::MAX)
}

/// The bits that can be 1 in `t`: for every value of every atom,
/// `word(t) & !possible_bits(t) == 0`. Its structure, cut to the bits below
/// `term_max(t)` (a sum or a stripped `!!` that is 0 or 1 has mask 1).
pub(crate) fn possible_bits(t: &T) -> u32 {
    term_bounds(t).2
}
