#![doc = "Edition 2028 shared libraries for finite spatial programs."]

mod emit_c;
mod emit_cpp;
mod emit_py;
pub mod spec;

use recant_mir::spatial::SpatialProgram;
use spec::{AbiError, Layout};

/// The four sources for a single library. Compile the C source with
/// `-std=c11 -fPIC -shared -pthread` and keep the library next to the Python module.
#[derive(Debug, PartialEq, Eq)]
pub struct SpatialAbi {
    /// Buffer sizes and ordering shared by all hosts.
    pub layout: Layout,
    /// C11 declarations for `<prefix>.h`.
    pub header: String,
    /// POSIX threaded implementation for `<prefix>.c`.
    pub source: String,
    /// C++20 binding for `<prefix>.hpp`.
    pub cpp: String,
    /// Standard library binding for `<prefix>.py`.
    pub python: String,
}

/// Check the whole program before emitting any host source. The run functions
/// publish registers, resident words, receipts and telemetry only on success.
/// Each channel occupies its full capacity in the queue buffer. Only its first
/// `lengths[i]` words are live, in FIFO order. Occupancy is invariant.
/// The caller supplies disjoint buffers and may omit zero-sized buffers.
/// MIR costs describe one traversal, including for a round trip.
pub fn emit_spatial_abi(program: &SpatialProgram, prefix: &str) -> Result<SpatialAbi, AbiError> {
    let (layout, costs) = spec::check(program, prefix)?;
    Ok(SpatialAbi {
        header: emit_c::header(prefix),
        source: emit_c::source(program, prefix, &layout, &costs)?,
        cpp: emit_cpp::wrapper(prefix),
        python: emit_py::wrapper(prefix),
        layout,
    })
}
