//! The starter sources that `recant init --template` writes.

use recant_syntax::edition::{DEFAULT_EDITION, MODERN_EDITION};

/// A starter project layout.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Template {
    /// A counter in `src/main.rc`.
    Minimal,
    /// A secret Feistel permutation from `std/crypto.rc`.
    Crypto,
    /// Lossless delta and Haar transforms from `std/transform.rc`.
    Dsp,
    /// A SECDED(8,4) codec from `std/ecc.rc`.
    Ecc,
    /// A library module, an entry point and a round-trip test.
    Lib,
}

impl Template {
    /// Every template name, in help order.
    pub const NAMES: [&'static str; 5] = ["minimal", "crypto", "dsp", "ecc", "lib"];

    const ALL: [Template; 5] = [
        Template::Minimal,
        Template::Crypto,
        Template::Dsp,
        Template::Ecc,
        Template::Lib,
    ];

    pub(crate) fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|t| t.name() == name)
    }

    pub(crate) const fn name(self) -> &'static str {
        match self {
            Template::Minimal => "minimal",
            Template::Crypto => "crypto",
            Template::Dsp => "dsp",
            Template::Ecc => "ecc",
            Template::Lib => "lib",
        }
    }

    pub(crate) const fn default_edition(self) -> &'static str {
        match self {
            Template::Minimal => DEFAULT_EDITION,
            _ => MODERN_EDITION,
        }
    }

    pub(crate) fn has_test_file(self) -> bool {
        matches!(self, Template::Lib)
    }

    pub(crate) fn sources(self, edition: &str) -> &'static [(&'static str, &'static str)] {
        match self {
            Template::Minimal if edition == DEFAULT_EDITION => &[("src/main.rc", MINIMAL_2026)],
            Template::Minimal => &[("src/main.rc", MINIMAL_2027)],
            Template::Crypto => &[("src/main.rc", CRYPTO)],
            Template::Dsp => &[("src/main.rc", DSP)],
            Template::Ecc => &[("src/main.rc", ECC)],
            Template::Lib => &[
                ("src/lib.rc", LIB),
                ("src/main.rc", LIB_MAIN),
                ("tests/roundtrip.rc", LIB_TEST),
            ],
        }
    }
}

const MINIMAL_2026: &str = "// run: [0] -> [1]\n// run: [4294967295] -> [0]\n\n\
x\n\nprocedure main\n  ensures x == old(x) + 1\n  x += 1\n";

const MINIMAL_2027: &str = r#"//! A minimal edition 2027 Recant program.
edition "2027"

/// A counter that `main` increments.
x: u32

/// Add one to `x`; `recant` subtracts it again.
fn main() ensures x == old(x) + 1 {
  x += 1
}
// run: [0] -> [1]
// run: [4294967295] -> [0]
"#;

const CRYPTO: &str = r#"//! A zero-burn Feistel permutation over secret words from `std/crypto.rc`.
edition "2027"

import "std/crypto.rc" as crypto

/// The secret two-word block, permuted in place.
block: crypto::FeistelBlock
/// The secret round keys, kept so `recant` can undo every round.
secret keys: [u32; 4]

/// Apply four keyed Feistel rounds with no erased bits.
#[budget(erased_bits <= 0)]
fn main() {
  cant block.rounds(&keys)
}
// run: [305419896, 2271560481, 0, 0, 0, 0, 4294967295, 305419896, 42] -> [2108666452, 442442063, 0, 0, 0, 0, 4294967295, 305419896, 42]
// run: [0, 0, 0, 0, 0, 1, 2, 3, 4] -> [2130176, 272679680, 0, 0, 0, 1, 2, 3, 4]
"#;

const DSP: &str = r#"//! A lossless integer transform pipeline from `std/transform.rc`.
edition "2027"

import "std/transform.rc" as transform

/// Unsigned samples replaced by their running differences.
deltas: [u32; 4]
/// Signed samples replaced by Haar low and high bands.
bands: [i32; 4]

/// Delta-code `deltas` and Haar-lift `bands` with no erased bits.
#[budget(erased_bits <= 0)]
fn main() {
  cant transform::delta_encode(&mut deltas)
  cant transform::haar_lift_array(&mut bands)
}
// run: [0, 0, 0, 0, 0, 0, 10, 7, 7, 0, 5, 8, 4294967291, 4294967288] -> [0, 0, 0, 0, 0, 0, 10, 4294967293, 0, 4294967289, 6, 3, 4294967289, 4294967293]
// run: [0, 0, 0, 0, 0, 0, 1, 2, 4, 8, 100, 4294967196, 7, 7] -> [0, 0, 0, 0, 0, 0, 1, 1, 2, 4, 0, 4294967096, 7, 0]
"#;

const ECC: &str = r#"//! A SECDED(8,4) codec from `std/ecc.rc` that corrects one flipped bit.
edition "2027"

import "std/ecc.rc" as ecc

/// The four data bits to encode.
data: u32
/// A noise mask XORed into the codeword before decoding.
noise: u32
/// The received codeword; zero on entry.
code: u32
/// The corrected bit position; zero on entry.
error_pos: u32
/// 0 for clean, 1 for corrected, 2 for a detected double error.
status: u32

/// Encode `data`, add `noise`, then correct with no erased bits.
#[budget(erased_bits <= 0)]
fn main() {
  cant ecc::secded84_encode_acc(&data, &mut code)
  code ^= noise
  cant ecc::secded84_correct(&mut code, &mut error_pos, &mut status)
}
// run: [11, 16, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0] -> [11, 16, 85, 5, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]
// run: [6, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0] -> [6, 0, 51, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]
// run: [6, 129, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0] -> [6, 129, 178, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]
"#;

const LIB: &str = r#"//! Reusable reversible counter steps.
edition "2027"

/// The amount `bump` adds for a given scale.
const fn step(scale: u32) -> u32 {
  scale * 2 + 1
}

const assert step(3) == 7

/// The amount `bump` adds.
const STEP = step(3)

/// A private counter for this module's own self-test.
probe: u32

/// Add `STEP` to `value`; `recant` subtracts it.
#[budget(erased_bits <= 0)]
fn bump(value: &mut u32) ensures value == old(value) + STEP {
  value += STEP
}

/// Bump `probe` once; importers do not see this entry point.
#[budget(erased_bits <= 0)]
fn main() {
  cant bump(&mut probe)
}
// run: [0] -> [7]
// run: [4294967293] -> [4]
"#;

const LIB_MAIN: &str = r#"//! The application entry point, built on `lib.rc`.
edition "2027"

import "lib.rc" as lib

/// The counter that `main` bumps.
count: u32

/// Bump `count` once with no erased bits.
#[budget(erased_bits <= 0)]
fn main() {
  cant lib::bump(&mut count)
}
// run: [0] -> [7]
// run: [4294967295] -> [6]
"#;

const LIB_TEST: &str = r#"//! Check that two `bump` calls add twice `STEP`.
edition "2027"

import "../src/lib.rc" as lib

/// The value bumped twice.
value: u32

/// Bump `value` two times with no erased bits.
#[budget(erased_bits <= 0)]
fn main() {
  cant lib::bump(&mut value)
  cant lib::bump(&mut value)
}
// run: [5] -> [19]
// run: [4294967290] -> [8]
"#;

pub(crate) const AGENT_STARTER_TEST: &str = r#"//! Starter reversible verification test scaffolded by `recant init --agent`.
edition "2027"

/// Input value preserved across the computation.
a: u32
/// Accumulator updated reversibly from `a`.
out: u32

/// Compute `out += (a ^ 0x5A) + 1` with zero erased bits and automatic uncomputation.
#[budget(erased_bits <= 0)]
fn mix(src: &u32, dst: &mut u32) ensures src == old(src) {
  with {
    let tmp: u32 = src ^ 0x5A
  } {
    dst += tmp + 1
  }
}

/// Entry point verified forward and backward by `recant test --engine both`.
#[budget(erased_bits <= 0)]
fn main() {
  cant mix(&a, &mut out)
}
// run: [0, 0, 0] -> [0, 91, 0]
// run: [15, 10, 0] -> [15, 96, 0]
"#;
