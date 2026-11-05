//! The differential suite, slices 1 and 2 (issues #154 and #210, part of
//! #53): real,
//! published scalar algorithms, written as `no_std` Rust on words of at
//! most 32 bits, with no memory. Each function cites its source in its
//! doc comment.
//!
//! The lifter's tests (`crates/recant-lift/tests/suite.rs`) compile this
//! crate's root with `rustc --emit=llvm-ir` as the crate `suite` (the
//! command is in `crates/recant-lift/tests/support/ir.rs`; no IR is
//! committed), lift each function by its Rust path (`suite::bits::pop`),
//! and check that native code, the R-MIR interpreter and the PISA-T
//! emulator give the same words on the published test vectors and on a
//! seeded sweep. The functions the lifter refuses stay here: each
//! refusal, with its exact reason, is a row of the suite's table
//! (`crates/recant-lift/tests/support/suite.rs`).
//!
//! The modules are the domains: bit manipulation, integer arithmetic,
//! hashes and generators, checksums, comparison and overflow predicates.

#![no_std]

/// The workloads' Adler-32 (RFC 1950), from its own source file (one
/// source): its modulus, and the reference for [`checksum::adler32_byte`].
#[path = "../../recant-workloads/src/adler32.rs"]
pub mod adler32;
pub mod arith;
pub mod bits;
pub mod checksum;
pub mod compare;
pub mod hash;
