#![doc = "Concurrent Law L13 actors over bounded C11 single-producer, single-consumer rings."]

pub use crate::spatial::SpatialCgenError;
use crate::spatial::{Runtime, write_tables};
use recant_mir::spatial::SpatialProgram;

/// Validate a finite spatial program and emit a standalone C11 translation
/// unit. Compile with `-std=c11 -pthread` on a POSIX host with lock-free
/// atomic indices. Each region runs on a separate thread per traversal.
///
/// Use `--input 'r17:1,2;r2:0'` to set register prefixes by region ID and
/// `--queue 'c70:3,4'` for resident FIFO words. The empty-queue trace must
/// pass MIR validation. If resident tokens eliminate the last free credit,
/// the executable detects global blockage and exits with `DEADLOCK`.
///
/// `--backward` executes the inverse. `--roundtrip` starts with empty FIFOs,
/// joins all forward threads before starting the inverse, and checks every
/// register and slot. Both modes reject any Commit before launching threads.
///
/// `--repeat N` replays the same input with shuffled launch orders. `--json`
/// reports the last state, per-channel pop logs, receipts in channel ID order
/// and MIR costs per traversal. Thread, total transfer and backpressure spin
/// counts accumulate over repeats, separately for each direction.
pub fn emit_spatial_mt(program: &SpatialProgram) -> Result<String, SpatialCgenError> {
    let mut out = String::from(include_str!("spatial_mt/types.h"));
    write_tables(&mut out, program, Runtime::Threaded)?;
    out.push_str(include_str!("spatial/common.c"));
    out.push_str(include_str!("spatial/local.c"));
    out.push_str(include_str!("spatial_mt/runtime.c"));
    out.push_str(include_str!("spatial_mt/driver.c"));
    out.push_str(include_str!("spatial/io.c"));
    out.push_str(include_str!("spatial_mt/cli.c"));
    Ok(out)
}
