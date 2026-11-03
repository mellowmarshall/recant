//! The memory map that the firmware and the testbench share: the one
//! source for the firmware (`firmware/src/main.rs`), for the link script
//! (`firmware/link.x`, generated from it by `scripts/generate/all.sh`) and
//! for recant-baseline's testbench (`recant_baseline::memory_map`), which
//! all include this file.

/// The RAM: this many bytes from address 0, PicoRV32's default
/// `PROGADDR_RESET`. The stack starts at its top.
pub const MEMORY_BYTES: usize = 16 * 1024;
/// The result port: a store to `RESULT + 4 i` records result `i`.
pub const RESULT: usize = 0x1000_0000;
/// The number of result words the testbench holds.
pub const RESULT_WORDS: usize = 16;
/// The done port, just above the results: a store here ends the run; the
/// value is the number of results.
pub const DONE: usize = RESULT + 4 * RESULT_WORDS;
/// The select port, above the done port: a load returns the index of the
/// workload to run (`suite::NAMES`), which the testbench takes from its
/// `+workload=` argument.
pub const SELECT: usize = DONE + 4;
