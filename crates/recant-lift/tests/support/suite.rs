//! The differential suite's table (issue #154): every algorithm of
//! `crates/recant-lift-suite`, its native function, an independent check
//! of its output where one exists, and what the pipeline does with it
//! (it lifts, or the lifter's exact refusal);
//! the seeded sweep; and the suite's IR (the published test vectors are
//! in `suite_vectors.rs`). These two files are the one place for these
//! facts: `tests/suite.rs` here and recant-smt's certificate tests read
//! them.

use recant_lift_suite::{adler32, arith, bits, checksum, hash};
use std::sync::OnceLock;

/// The suite crate's root.
const SOURCE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../recant-lift-suite/src/lib.rs"
);

/// The suite's IR without debug info, compiled once per test binary by
/// the toolchain's rustc, as the crate `suite` (`super::ir::compile_crate`).
pub fn ir() -> &'static str {
    static IR: OnceLock<String> = OnceLock::new();
    IR.get_or_init(|| super::ir::compile_crate(SOURCE, "suite", 0))
}

/// A native function on its argument words; the variant is its arity.
#[derive(Clone, Copy)]
pub enum Native {
    /// One parameter.
    One(fn(u32) -> u32),
    /// Two parameters.
    Two(fn(u32, u32) -> u32),
    /// Three parameters.
    Three(fn(u32, u32, u32) -> u32),
}

impl Native {
    /// The number of parameters.
    pub fn arity(self) -> usize {
        match self {
            Native::One(_) => 1,
            Native::Two(_) => 2,
            Native::Three(_) => 3,
        }
    }

    /// The result on `a` (one word per parameter).
    pub fn call(self, a: &[u32]) -> u32 {
        match self {
            Native::One(f) => f(a[0]),
            Native::Two(f) => f(a[0], a[1]),
            Native::Three(f) => f(a[0], a[1], a[2]),
        }
    }
}

/// What the pipeline does with an algorithm: it lifts (and the backend
/// compiles it, or refuses it as too long), or the lifter refuses it, with
/// the reason it names (`recant_lift::Error`, the IR line left out).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Expect {
    /// Lifted, and compiled by the backend.
    Lifts,
    /// `Error::NotInPlace` with this message.
    NotInPlace(&'static str),
    /// `Error::Unstructured` with this message.
    Unstructured(&'static str),
    /// Lifted, but the PISA-T program is too long for the backend's 16-bit
    /// branch offsets (`recant_backend::compile` refuses it with
    /// [`TOO_LONG`]): checked on native code and the interpreter only.
    TooLong,
    /// Lifted and compiled, and checked on the three engines, but its
    /// certificates are not built: the reason.
    Uncertified(&'static str),
}

/// The start of the backend's refusal of a program whose branches reach
/// past a 16-bit offset.
pub const TOO_LONG: &str = "the program is too long";

/// One algorithm of the suite.
pub struct Algo {
    /// Its Rust path in the suite's IR.
    pub path: &'static str,
    /// The native function.
    pub native: Native,
    /// An independent check of an output (Rust core's own function, a
    /// defining property, or a reference written another way), where one
    /// exists: is `out` right for the arguments `a`?
    pub holds: Option<fn(&[u32], u32) -> bool>,
    /// What the pipeline does with it.
    pub expect: Expect,
}

/// libfixmath's 64-bit `fix16_mul` (the default build, rounding and
/// overflow detection on), the reference for its 32-bit form.
fn fix16_mul_64(a: i32, b: i32) -> i32 {
    let mut p = i64::from(a) * i64::from(b);
    let upper = (p >> 47) as u32;
    if p < 0 {
        if !upper != 0 {
            return arith::FIX16_OVERFLOW;
        }
        p -= 1;
    } else if upper != 0 {
        return arith::FIX16_OVERFLOW;
    }
    ((p >> 16) as i32).wrapping_add(((p & 0x8000) >> 15) as i32)
}

/// Q16.16 divide in 64 bits, `(|a| << 16) / |b|` rounded half up, with
/// libfixmath's results for a zero divisor and for overflow: the
/// reference for its 32-bit restoring division.
fn fix16_div_64(a: i32, b: i32) -> i32 {
    if b == 0 {
        return arith::FIX16_OVERFLOW;
    }
    let (n, d) = (i64::from(a).abs() << 16, i64::from(b).abs());
    let q = (2 * n + d) / (2 * d);
    if q > i64::from(i32::MAX) {
        return arith::FIX16_OVERFLOW;
    }
    let q = q as i32;
    if (a < 0) != (b < 0) { -q } else { q }
}

/// Euclid's algorithm, the reference for the binary GCD.
fn euclid(mut a: u32, mut b: u32) -> u32 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

/// The Morton code bit by bit, the reference for the magic-number form.
fn interleave(x: u32, y: u32) -> u32 {
    (0..16).fold(0, |z, i| {
        z | (((x >> i) & 1) << (2 * i)) | (((y >> i) & 1) << (2 * i + 1))
    })
}

/// The CRC-32C register after `data`, bit by bit with a branch: the
/// reference for the branch-free word and byte steps.
fn crc32c_bytes(mut crc: u32, data: &[u8]) -> u32 {
    for &byte in data {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = match crc & 1 {
                1 => (crc >> 1) ^ checksum::CRC32C_POLY,
                _ => crc >> 1,
            };
        }
    }
    crc
}

/// Every algorithm of the suite, by domain.
pub const ALGOS: &[Algo] = &[
    Algo {
        path: "suite::bits::pop",
        native: Native::One(bits::pop),
        holds: Some(|a, out| out == a[0].count_ones()),
        expect: Expect::Lifts,
    },
    Algo {
        path: "suite::bits::parity",
        native: Native::One(bits::parity),
        holds: Some(|a, out| out == a[0].count_ones() & 1),
        expect: Expect::Lifts,
    },
    Algo {
        path: "suite::bits::nlz",
        native: Native::One(bits::nlz),
        holds: Some(|a, out| out == a[0].leading_zeros()),
        expect: Expect::Lifts,
    },
    Algo {
        path: "suite::bits::ntz",
        native: Native::One(bits::ntz),
        holds: Some(|a, out| out == a[0].trailing_zeros()),
        expect: Expect::Lifts,
    },
    Algo {
        path: "suite::bits::ilog2",
        native: Native::One(bits::ilog2),
        holds: Some(|a, out| out == a[0].checked_ilog2().unwrap_or(u32::MAX)),
        expect: Expect::Lifts,
    },
    Algo {
        path: "suite::bits::rev",
        native: Native::One(bits::rev),
        holds: Some(|a, out| out == a[0].reverse_bits()),
        expect: Expect::Lifts,
    },
    Algo {
        path: "suite::bits::gray_encode",
        native: Native::One(bits::gray_encode),
        holds: Some(|a, out| bits::gray_decode(out) == a[0]),
        expect: Expect::Lifts,
    },
    Algo {
        path: "suite::bits::gray_decode",
        native: Native::One(bits::gray_decode),
        holds: Some(|a, out| (0..32).fold(0, |b, i| b ^ (a[0] >> i)) == out),
        expect: Expect::Lifts,
    },
    Algo {
        path: "suite::bits::morton",
        native: Native::Two(|x, y| bits::morton(x as u16, y as u16)),
        holds: Some(|a, out| out == interleave(a[0] & 0xffff, a[1] & 0xffff)),
        expect: Expect::Lifts,
    },
    Algo {
        path: "suite::bits::clp2",
        native: Native::One(bits::clp2),
        holds: Some(|a, out| {
            out == a[0]
                .checked_next_power_of_two()
                .map_or(0, |p| p * u32::from(a[0] != 0))
        }),
        expect: Expect::Lifts,
    },
    Algo {
        path: "suite::bits::flp2",
        native: Native::One(bits::flp2),
        holds: Some(|a, out| out == a[0].checked_ilog2().map_or(0, |l| 1 << l)),
        expect: Expect::Lifts,
    },
    Algo {
        path: "suite::bits::haszero",
        native: Native::One(bits::haszero),
        holds: Some(|a, out| (out != 0) == a[0].to_le_bytes().contains(&0)),
        expect: Expect::Lifts,
    },
    Algo {
        path: "suite::arith::abs",
        native: Native::One(|x| arith::abs(x as i32) as u32),
        holds: Some(|a, out| out == (a[0] as i32).wrapping_abs() as u32),
        expect: Expect::Lifts,
    },
    Algo {
        path: "suite::arith::avg_floor",
        native: Native::Two(arith::avg_floor),
        holds: Some(|a, out| u64::from(out) == (u64::from(a[0]) + u64::from(a[1])) >> 1),
        expect: Expect::Lifts,
    },
    Algo {
        path: "suite::arith::isqrt",
        native: Native::One(arith::isqrt),
        holds: Some(|a, out| {
            let (r, x) = (u64::from(out), u64::from(a[0]));
            r * r <= x && x < (r + 1) * (r + 1)
        }),
        expect: Expect::Lifts,
    },
    Algo {
        path: "suite::arith::gcd",
        native: Native::Two(arith::gcd),
        holds: Some(|a, out| out == euclid(a[0], a[1])),
        expect: Expect::Unstructured(
            "a loop inside a loop (`%bb11` inside the loop at `%bb11.outer`)",
        ),
    },
    Algo {
        path: "suite::arith::modexp16",
        native: Native::Three(|b, e, m| arith::modexp16(b as u16, e, m as u16)),
        holds: Some(|a, out| {
            let m = u64::from(a[2] & 0xffff);
            let (mut r, mut b) = (1u64, u64::from(a[0] & 0xffff));
            for i in 0..32 {
                if (a[1] >> i) & 1 == 1 {
                    r = r * b % m.max(1);
                }
                b = b * b % m.max(1);
            }
            u64::from(out) == if m <= 1 { 0 } else { r }
        }),
        expect: Expect::TooLong,
    },
    Algo {
        path: "suite::arith::collatz_steps",
        native: Native::Two(arith::collatz_steps),
        holds: None,
        expect: Expect::NotInPlace(
            "the next value of `%n.sroa.0.011` is not an in-place update of it, and it has no trip-count bound the lifter can state (a constant trip count, or a word shifted to zero)",
        ),
    },
    Algo {
        path: "suite::arith::fix16_mul",
        native: Native::Two(|a, b| arith::fix16_mul(a as i32, b as i32) as u32),
        holds: Some(|a, out| out == fix16_mul_64(a[0] as i32, a[1] as i32) as u32),
        expect: Expect::Lifts,
    },
    Algo {
        path: "suite::arith::fix16_sadd",
        native: Native::Two(|a, b| arith::fix16_sadd(a as i32, b as i32) as u32),
        holds: Some(|a, out| {
            let s = i64::from(a[0] as i32) + i64::from(a[1] as i32);
            out == s.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32 as u32
        }),
        expect: Expect::Lifts,
    },
    Algo {
        path: "suite::arith::fix16_div",
        native: Native::Two(|a, b| arith::fix16_div(a as i32, b as i32) as u32),
        holds: Some(|a, out| out == fix16_div_64(a[0] as i32, a[1] as i32) as u32),
        expect: Expect::Uncertified(
            "two loops unrolled 33 times (693 variables, 835 R-MIR blocks): Z3 decides none of its three claims within 60 s and 1024 MB a query (one lift-sim claim times out; the backend-sim and backend-back-sim queries, about 70 MB each, reach the memory limit)",
        ),
    },
    Algo {
        path: "suite::hash::xorshift32",
        native: Native::One(hash::xorshift32),
        holds: None,
        expect: Expect::Lifts,
    },
    Algo {
        path: "suite::hash::pcg_rxs_m_xs",
        native: Native::One(hash::pcg_rxs_m_xs),
        holds: None,
        expect: Expect::Lifts,
    },
    Algo {
        path: "suite::hash::pcg_step",
        native: Native::One(hash::pcg_step),
        holds: None,
        expect: Expect::Lifts,
    },
    Algo {
        path: "suite::hash::pcg_hash",
        native: Native::One(hash::pcg_hash),
        holds: Some(|a, out| out == hash::pcg_rxs_m_xs(hash::pcg_step(a[0]))),
        expect: Expect::Lifts,
    },
    Algo {
        path: "suite::hash::fmix32",
        native: Native::One(hash::fmix32),
        holds: None,
        expect: Expect::Lifts,
    },
    Algo {
        path: "suite::hash::murmur3_word",
        native: Native::Two(hash::murmur3_word),
        holds: None,
        expect: Expect::Lifts,
    },
    Algo {
        path: "suite::hash::lowbias32",
        native: Native::One(hash::lowbias32),
        holds: Some(|a, out| hash::lowbias32_r(out) == a[0]),
        expect: Expect::Lifts,
    },
    Algo {
        path: "suite::hash::lowbias32_r",
        native: Native::One(hash::lowbias32_r),
        holds: Some(|a, out| hash::lowbias32(out) == a[0]),
        expect: Expect::Lifts,
    },
    Algo {
        path: "suite::hash::triple32",
        native: Native::One(hash::triple32),
        holds: Some(|a, out| hash::triple32_r(out) == a[0]),
        expect: Expect::Lifts,
    },
    Algo {
        path: "suite::hash::triple32_r",
        native: Native::One(hash::triple32_r),
        holds: Some(|a, out| hash::triple32(out) == a[0]),
        expect: Expect::Lifts,
    },
    Algo {
        path: "suite::hash::fnv1a_byte",
        native: Native::Two(|h, b| hash::fnv1a_byte(h, b as u8)),
        holds: None,
        expect: Expect::Lifts,
    },
    Algo {
        path: "suite::hash::oaat_byte",
        native: Native::Two(|h, b| hash::oaat_byte(h, b as u8)),
        holds: None,
        expect: Expect::Lifts,
    },
    Algo {
        path: "suite::hash::oaat_final",
        native: Native::One(hash::oaat_final),
        holds: None,
        expect: Expect::Lifts,
    },
    Algo {
        path: "suite::checksum::crc32c_word",
        native: Native::Two(checksum::crc32c_word),
        holds: Some(|a, out| out == crc32c_bytes(a[0], &a[1].to_le_bytes())),
        expect: Expect::Lifts,
    },
    Algo {
        path: "suite::checksum::crc32c_byte",
        native: Native::Two(|c, b| checksum::crc32c_byte(c, b as u8)),
        holds: Some(|a, out| out == crc32c_bytes(a[0], &[a[1] as u8])),
        expect: Expect::Lifts,
    },
    Algo {
        path: "suite::checksum::adler32_byte",
        native: Native::Two(|s, b| checksum::adler32_byte(s, b as u8)),
        holds: Some(|a, out| {
            let (lo, hi, m) = (a[0] & 0xffff, a[0] >> 16, adler32::MOD);
            // zlib's one-byte path is the modulo form only on a valid
            // register (both halves below the modulus)
            lo >= m || hi >= m || out == adler32::update(a[0], &[a[1] as u8])
        }),
        expect: Expect::Lifts,
    },
    Algo {
        path: "suite::checksum::fletcher16_byte",
        native: Native::Two(|s, b| u32::from(checksum::fletcher16_byte(s as u16, b as u8))),
        holds: None,
        expect: Expect::Lifts,
    },
];

/// The algorithm at `path`.
pub fn algo(path: &str) -> &'static Algo {
    ALGOS
        .iter()
        .find(|a| a.path == path)
        .unwrap_or_else(|| panic!("no algorithm {path} in the suite"))
}

/// The random tuples of the sweep, per algorithm: the cap, stated once.
pub const SWEEP: usize = 256;

/// Edge words: zero, one, two, the sign boundary, all ones and their
/// neighbours, a byte and a half-word boundary.
pub const EDGES: [u32; 11] = [
    0,
    1,
    2,
    0xff,
    0xffff,
    0x7fff_ffff,
    0x8000_0000,
    0x8000_0001,
    0xffff_fffe,
    0xffff_ffff,
    0xdead_beef,
];

/// The sweep of an algorithm with `arity` parameters: every tuple of edge
/// words (the diagonal for three parameters), then [`SWEEP`] tuples of
/// seeded splitmix64 words, the seed `seed`.
pub fn sweep(arity: usize, seed: u64) -> Vec<Vec<u32>> {
    let mut out: Vec<Vec<u32>> = match arity {
        1 => EDGES.iter().map(|&e| vec![e]).collect(),
        2 => EDGES
            .iter()
            .flat_map(|&a| EDGES.iter().map(move |&b| vec![a, b]))
            .collect(),
        n => EDGES.iter().map(|&e| vec![e; n]).collect(),
    };
    let mut s = seed;
    let mut next = || {
        s = s.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = s;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        (z ^ (z >> 31)) as u32
    };
    out.extend((0..SWEEP).map(|_| (0..arity).map(|_| next()).collect()));
    out
}
