//! The checksum workloads (#101, #109): CRC-32, bitwise and by table
//! (#341), and Adler-32.

use super::Emit;
use core::hint::black_box;
use recant_workloads::{adler32 as adler, crc32 as crc};

/// The inputs the CRC-32 workload checksums, in order: the published check
/// inputs that `crates/recant-workloads/tests/standard_vectors.rs` also
/// uses as test oracles (the strings are the oracles' inputs, not facts
/// this flow depends on: any input works, the golden values are computed).
pub const CRC32: [&[u8]; 2] = [b"123456789", b"The quick brown fox jumps over the lazy dog"];

/// The inputs the Adler-32 workload checksums, in order: the published
/// example that `crates/recant-workloads/tests/deflate_fixtures.rs` uses
/// as a test oracle, and the CRC-32 pangram.
pub const ADLER32: [&[u8]; 2] = [b"Wikipedia", b"The quick brown fox jumps over the lazy dog"];

/// The CRC-32 of each [`CRC32`] input.
pub fn crc32(emit: Emit) {
    for i in CRC32 {
        emit(crc::checksum(black_box(i)));
    }
}

/// The CRC-32 of each [`CRC32`] input by table lookups (#341): one `lw`
/// from the 1 KiB `crc32::TABLE` in data memory per byte, the best RV32
/// code for crc32 that the bitwise [`crc32`] workload is read against.
pub fn crc32_table(emit: Emit) {
    for i in CRC32 {
        emit(crc::checksum_table(black_box(i)));
    }
}

/// The Adler-32 of each [`ADLER32`] input.
pub fn adler32(emit: Emit) {
    for i in ADLER32 {
        emit(adler::checksum(black_box(i)));
    }
}
