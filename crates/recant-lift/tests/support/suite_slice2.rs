//! The suite table's rows for slice 2 (issue #210): the comparison,
//! overflow, range and difference predicates (`suite::compare`), and the
//! roots, logarithm, division, GCD, shuffles and byte tests added to `suite::arith`
//! and `suite::bits`. One table: `super::algos` joins these rows to slice
//! 1's.

use super::{Algo, Expect, Native, euclid, interleave};
use recant_lift_suite::{arith, bits, compare};

/// `x` as a signed word.
fn s(x: u32) -> i32 {
    x as i32
}

/// `x` widened, signed.
fn w(x: u32) -> i64 {
    i64::from(x as i32)
}

/// The slice-2 rows, by domain.
pub const SLICE_2: &[Algo] = &[
    Algo {
        path: "suite::bits::shuffle",
        native: Native::One(bits::shuffle),
        holds: Some(|a, out| out == interleave(a[0] & 0xffff, a[0] >> 16)),
        expect: Expect::Lifts,
    },
    Algo {
        path: "suite::bits::unshuffle",
        native: Native::One(bits::unshuffle),
        holds: Some(|a, out| bits::shuffle(out) == a[0]),
        expect: Expect::Lifts,
    },
    Algo {
        path: "suite::bits::hasvalue",
        native: Native::Two(|x, n| bits::hasvalue(x, n as u8)),
        holds: Some(|a, out| out == u32::from(a[0].to_le_bytes().contains(&(a[1] as u8)))),
        expect: Expect::Lifts,
    },
    Algo {
        path: "suite::bits::hasless",
        native: Native::Two(|x, n| bits::hasless(x, n as u8)),
        holds: Some(|a, out| {
            let n = a[1] as u8;
            n > 128 || out == u32::from(a[0].to_le_bytes().iter().any(|&b| b < n))
        }),
        expect: Expect::Lifts,
    },
    Algo {
        path: "suite::arith::icbrt",
        native: Native::One(arith::icbrt),
        holds: Some(|a, out| {
            let (r, x) = (u64::from(out), u64::from(a[0]));
            r * r * r <= x && x < (r + 1) * (r + 1) * (r + 1)
        }),
        expect: Expect::Lifts,
    },
    Algo {
        path: "suite::arith::ilog10",
        native: Native::One(arith::ilog10),
        holds: Some(|a, out| out == a[0].checked_ilog10().unwrap_or(u32::MAX)),
        expect: Expect::Lifts,
    },
    Algo {
        path: "suite::arith::divu10",
        native: Native::One(arith::divu10),
        holds: Some(|a, out| out == a[0] / 10),
        expect: Expect::Lifts,
    },
    Algo {
        path: "suite::arith::isqrt_newton",
        native: Native::One(arith::isqrt_newton),
        holds: Some(|a, out| out == a[0].isqrt()),
        // its guarded panic is read as a precondition (#212); the Newton
        // loop has no bound by either rule
        expect: Expect::Unstructured(
            "a loop of more than one block (`%bb17` jumps back to `%bb16`) with no trip-count bound the lifter can state (a constant trip count, or a word shifted to zero)",
        ),
    },
    Algo {
        path: "suite::arith::gcd_euclid",
        native: Native::Two(arith::gcd_euclid),
        holds: Some(|a, out| out == euclid(a[0], a[1])),
        // refused (#212): Lamé's bound (at most 46 remainder steps for
        // 32-bit words) is no rule of the lifter, and its bound lemma
        // would chain 46 run-time 32-bit remainders, which Z3 does not
        // decide (one alone is undecided: `gaps::ops_divide`, #156)
        expect: Expect::NotInPlace(
            "the next value of `%u.sroa.0.06` is not an in-place update of it, and it has no trip-count bound the lifter can state (a constant trip count, or a word shifted to zero)",
        ),
    },
    Algo {
        path: "suite::compare::sign",
        native: Native::One(|x| compare::sign(s(x)) as u32),
        holds: Some(|a, out| s(out) == s(a[0]).signum()),
        expect: Expect::Lifts,
    },
    Algo {
        path: "suite::compare::sign_bth",
        native: Native::One(|x| compare::sign_bth(s(x)) as u32),
        holds: Some(|a, out| s(out) == s(a[0]).signum()),
        expect: Expect::Lifts,
    },
    Algo {
        path: "suite::compare::is_pow2",
        native: Native::One(compare::is_pow2),
        holds: Some(|a, out| out == u32::from(a[0].is_power_of_two())),
        expect: Expect::Lifts,
    },
    Algo {
        path: "suite::compare::cmp3",
        native: Native::Two(|x, y| compare::cmp3(s(x), s(y)) as u32),
        holds: Some(|a, out| s(out) == s(a[0]).cmp(&s(a[1])) as i32),
        expect: Expect::Lifts,
    },
    Algo {
        path: "suite::compare::add_overflows",
        native: Native::Two(compare::add_overflows),
        holds: Some(|a, out| out == u32::from(s(a[0]).checked_add(s(a[1])).is_none())),
        expect: Expect::Lifts,
    },
    Algo {
        path: "suite::compare::sub_overflows",
        native: Native::Two(compare::sub_overflows),
        holds: Some(|a, out| out == u32::from(s(a[0]).checked_sub(s(a[1])).is_none())),
        expect: Expect::Lifts,
    },
    Algo {
        path: "suite::compare::add_carries",
        native: Native::Two(compare::add_carries),
        holds: Some(|a, out| out == u32::from(a[0].checked_add(a[1]).is_none())),
        expect: Expect::Lifts,
    },
    Algo {
        path: "suite::compare::le_signed",
        native: Native::Two(compare::le_signed),
        holds: Some(|a, out| out == u32::from(s(a[0]) <= s(a[1]))),
        expect: Expect::Lifts,
    },
    Algo {
        path: "suite::compare::doz",
        native: Native::Two(|x, y| compare::doz(s(x), s(y))),
        holds: Some(|a, out| i64::from(out) == (w(a[0]) - w(a[1])).max(0)),
        expect: Expect::Lifts,
    },
    Algo {
        path: "suite::compare::max_doz",
        native: Native::Two(|x, y| compare::max_doz(s(x), s(y)) as u32),
        holds: Some(|a, out| s(out) == s(a[0]).max(s(a[1]))),
        expect: Expect::Lifts,
    },
    Algo {
        path: "suite::compare::abs_diff",
        native: Native::Two(|x, y| compare::abs_diff(s(x), s(y))),
        holds: Some(|a, out| out == s(a[0]).abs_diff(s(a[1]))),
        expect: Expect::Lifts,
    },
    Algo {
        path: "suite::compare::in_bounds",
        native: Native::Three(|x, a, b| compare::in_bounds(s(x), s(a), s(b))),
        holds: Some(|a, out| {
            let (x, lo, hi) = (s(a[0]), s(a[1]), s(a[2]));
            lo > hi || out == u32::from(lo <= x && x <= hi)
        }),
        expect: Expect::Lifts,
    },
    Algo {
        path: "suite::compare::in_bounds_direct",
        native: Native::Three(|x, a, b| compare::in_bounds_direct(s(x), s(a), s(b))),
        holds: Some(|a, out| {
            let (x, lo, hi) = (s(a[0]), s(a[1]), s(a[2]));
            out == u32::from((lo..=hi).contains(&x))
        }),
        expect: Expect::Lifts,
    },
];
