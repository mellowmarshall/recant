//! The workloads' inputs: the one source for the firmware
//! (`firmware/src/main.rs`) and for recant-baseline's golden results
//! (`recant_baseline::inputs`), which both include this file, as does the
//! workload driver `suite.rs`.

/// The inputs the CRC-32 workload checksums, in order: the published check
/// inputs that `crates/recant-workloads/tests/standard_vectors.rs` also
/// uses as test oracles (the strings are the oracles' inputs, not facts
/// this flow depends on: any input works, the golden values are computed).
pub const CRC32: [&[u8]; 2] = [b"123456789", b"The quick brown fox jumps over the lazy dog"];

/// The inputs the Adler-32 workload checksums, in order: the published
/// example that `crates/recant-workloads/tests/deflate_fixtures.rs` uses
/// as a test oracle, and the CRC-32 pangram.
pub const ADLER32: [&[u8]; 2] = [b"Wikipedia", b"The quick brown fox jumps over the lazy dog"];

/// The PID workload: `recant_workloads::pid::PidQ15` in closed loop with a
/// first-order plant. Gains Kp, Ki, Kd in Q16.16: 0.5, 0.125, 0.25.
pub const PID_GAINS_Q16: [i32; 3] = [32_768, 8_192, 16_384];
/// The controller's output range, Q15.
pub const PID_OUTPUT: (i16, i16) = (-32_768, 32_767);
/// The setpoint, Q15: from sample `n` on, the value (a step up at 0 and a
/// step down at 16).
pub const PID_SETPOINTS: [(usize, i16); 2] = [(0, 16_384), (16, -8_192)];
/// The plant: `y[n+1] = y[n] + (u[n] - y[n]) / 2^PID_PLANT_SHIFT`
/// (arithmetic shift), from `y[0] = 0`.
pub const PID_PLANT_SHIFT: u32 = 3;
/// Samples the loop runs; the outputs `u[n]` are the results, two per word.
pub const PID_SAMPLES: usize = 32;
