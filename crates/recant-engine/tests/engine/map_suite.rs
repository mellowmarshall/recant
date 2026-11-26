//! The automatic mapper (slice 3) on every straight-line algorithm of the
//! differential suite (`recant-lift-suite`) that the lifter lifts and the
//! mapper maps: each on 2 lanes of 3 records, checked bit-exact against
//! the native Rust function as `map_ops.rs`'s `lifted_rows` does it, with
//! its measured iteration length. The suite's loops are refused
//! (`map_refuse.rs`); `isqrt` and `icbrt`, too many registers for one
//! PE, map on a cluster of 3 (`map_spread.rs`).

use crate::map_ops::{Row, lifted_rows};
use recant_lift_suite::{arith, bits, checksum, compare, hash};

/// The suite, compiled for a 32-bit target.
const SUITE: &str = include_str!("../../../recant-lift-kernels/ir32/suite.ll");

#[test]
fn the_suite_arithmetic_maps() {
    let rows: &[Row] = &[
        (
            "suite::arith::abs",
            |a| vec![arith::abs(a[0] as i32) as u32],
            36,
        ),
        (
            "suite::arith::avg_floor",
            |a| vec![arith::avg_floor(a[0], a[1])],
            19,
        ),
        (
            "suite::arith::fix16_sadd",
            |a| vec![arith::fix16_sadd(a[0] as i32, a[1] as i32) as u32],
            164,
        ),
        ("suite::arith::ilog10", |a| vec![arith::ilog10(a[0])], 78),
        ("suite::arith::divu10", |a| vec![arith::divu10(a[0])], 60),
    ];
    lifted_rows(SUITE, rows);
}

#[test]
fn the_suite_bit_manipulation_maps() {
    let rows: &[Row] = &[
        ("suite::bits::pop", |a| vec![bits::pop(a[0])], 74),
        ("suite::bits::parity", |a| vec![bits::parity(a[0])], 24),
        // a 32-deep chain of disjoint `|`s (`llvm.bitreverse`), split as `^`
        ("suite::bits::rev", |a| vec![bits::rev(a[0])], 452),
        (
            "suite::bits::gray_encode",
            |a| vec![bits::gray_encode(a[0])],
            5,
        ),
        (
            "suite::bits::gray_decode",
            |a| vec![bits::gray_decode(a[0])],
            21,
        ),
        (
            "suite::bits::morton",
            |a| vec![bits::morton(a[0] as u16, a[1] as u16)],
            126,
        ),
        ("suite::bits::clp2", |a| vec![bits::clp2(a[0])], 37),
        ("suite::bits::flp2", |a| vec![bits::flp2(a[0])], 37),
        ("suite::bits::haszero", |a| vec![bits::haszero(a[0])], 22),
        ("suite::bits::shuffle", |a| vec![bits::shuffle(a[0])], 196),
        (
            "suite::bits::unshuffle",
            |a| vec![bits::unshuffle(a[0])],
            196,
        ),
        (
            "suite::bits::hasvalue",
            |a| vec![bits::hasvalue(a[0], a[1] as u8)],
            118,
        ),
        (
            "suite::bits::hasless",
            |a| vec![bits::hasless(a[0], a[1] as u8)],
            34,
        ),
    ];
    lifted_rows(SUITE, rows);
}

#[test]
fn the_suite_checksums_map() {
    let rows: &[Row] = &[
        (
            "suite::checksum::crc32c_byte",
            |a| vec![checksum::crc32c_byte(a[0], a[1] as u8)],
            200,
        ),
        (
            "suite::checksum::adler32_byte",
            |a| vec![checksum::adler32_byte(a[0], a[1] as u8)],
            60,
        ),
        (
            "suite::checksum::fletcher16_byte",
            |a| {
                vec![u32::from(checksum::fletcher16_byte(
                    a[0] as u16,
                    a[1] as u8,
                ))]
            },
            160,
        ),
    ];
    lifted_rows(SUITE, rows);
}

#[test]
fn the_suite_comparisons_map() {
    let rows: &[Row] = &[
        (
            "suite::compare::sign",
            |a| vec![compare::sign(a[0] as i32) as u32],
            50,
        ),
        (
            "suite::compare::sign_bth",
            |a| vec![compare::sign_bth(a[0] as i32) as u32],
            22,
        ),
        (
            "suite::compare::is_pow2",
            |a| vec![compare::is_pow2(a[0])],
            54,
        ),
        (
            "suite::compare::cmp3",
            |a| vec![compare::cmp3(a[0] as i32, a[1] as i32) as u32],
            42,
        ),
        (
            "suite::compare::add_overflows",
            |a| vec![compare::add_overflows(a[0], a[1])],
            16,
        ),
        (
            "suite::compare::sub_overflows",
            |a| vec![compare::sub_overflows(a[0], a[1])],
            40,
        ),
        (
            "suite::compare::add_carries",
            |a| vec![compare::add_carries(a[0], a[1])],
            42,
        ),
        (
            "suite::compare::le_signed",
            |a| vec![compare::le_signed(a[0], a[1])],
            62,
        ),
        (
            "suite::compare::doz",
            |a| vec![compare::doz(a[0] as i32, a[1] as i32)],
            16,
        ),
        (
            "suite::compare::max_doz",
            |a| vec![compare::max_doz(a[0] as i32, a[1] as i32) as u32],
            24,
        ),
        (
            "suite::compare::abs_diff",
            |a| vec![compare::abs_diff(a[0] as i32, a[1] as i32)],
            20,
        ),
        (
            "suite::compare::in_bounds",
            |a| vec![compare::in_bounds(a[0] as i32, a[1] as i32, a[2] as i32)],
            13,
        ),
        (
            "suite::compare::in_bounds_direct",
            |a| {
                vec![compare::in_bounds_direct(
                    a[0] as i32,
                    a[1] as i32,
                    a[2] as i32,
                )]
            },
            24,
        ),
    ];
    lifted_rows(SUITE, rows);
}

#[test]
fn the_suite_hashes_map() {
    let rows: &[Row] = &[
        (
            "suite::hash::xorshift32",
            |a| vec![hash::xorshift32(a[0])],
            13,
        ),
        // a rotation by a value: five stages
        (
            "suite::hash::pcg_rxs_m_xs",
            |a| vec![hash::pcg_rxs_m_xs(a[0])],
            207,
        ),
        ("suite::hash::pcg_step", |a| vec![hash::pcg_step(a[0])], 7),
        // a rotation by a value: five stages
        ("suite::hash::pcg_hash", |a| vec![hash::pcg_hash(a[0])], 215),
        ("suite::hash::fmix32", |a| vec![hash::fmix32(a[0])], 25),
        (
            "suite::hash::murmur3_word",
            |a| vec![hash::murmur3_word(a[0], a[1])],
            57,
        ),
        (
            "suite::hash::lowbias32",
            |a| vec![hash::lowbias32(a[0])],
            25,
        ),
        (
            "suite::hash::lowbias32_r",
            |a| vec![hash::lowbias32_r(a[0])],
            29,
        ),
        ("suite::hash::triple32", |a| vec![hash::triple32(a[0])], 35),
        (
            "suite::hash::triple32_r",
            |a| vec![hash::triple32_r(a[0])],
            47,
        ),
        (
            "suite::hash::fnv1a_byte",
            |a| vec![hash::fnv1a_byte(a[0], a[1] as u8)],
            8,
        ),
        (
            "suite::hash::oaat_byte",
            |a| vec![hash::oaat_byte(a[0], a[1] as u8)],
            13,
        ),
        (
            "suite::hash::oaat_final",
            |a| vec![hash::oaat_final(a[0])],
            12,
        ),
    ];
    lifted_rows(SUITE, rows);
}
