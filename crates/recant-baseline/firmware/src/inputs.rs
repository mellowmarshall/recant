//! The CRC-32 workload's inputs: the one source for the firmware
//! (`firmware/src/main.rs`) and for recant-baseline's golden results
//! (`recant_baseline::inputs`), which both include this file.

/// The inputs the firmware checksums, in order: the published check
/// inputs of `crates/recant-workloads/tests/standard_vectors.rs`.
pub const INPUTS: [&[u8]; 2] = [b"123456789", b"The quick brown fox jumps over the lazy dog"];
