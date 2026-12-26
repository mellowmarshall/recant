#![doc = "Host C99 benchmark for reversible Edition 2027 kernels. Run the native_bench example from the workspace with a POSIX host clock and cc. One operation is one complete forward or inverse kernel call. The 1.0x baseline is the matching handwritten C function."]

mod kernels;
mod render;
mod runner;

use std::{io, string::String, vec::Vec};

const SAMPLES: usize = 9;
const WARMUP: u32 = 4096;
const CASES: u32 = 32;
const PROVENANCE: &str = "measured_host_wall_clock_o3";

/// Median wall-clock time for one direction, including the same indirect call on both sides.
#[derive(Clone, Copy, Debug)]
pub struct Timing {
    /// Nanoseconds per emitted C call.
    pub recant_ns_per_op: f64,
    /// Nanoseconds per handwritten C call.
    pub reference_ns_per_op: f64,
}

impl Timing {
    /// Emitted C time divided by reference time.
    pub fn slowdown_ratio(self) -> f64 {
        self.recant_ns_per_op / self.reference_ns_per_op
    }
}

/// Both directions of one kernel that passed parity and round-trip checks.
#[derive(Debug)]
pub struct Measurement {
    /// Kernel name.
    pub kernel: &'static str,
    /// Forward call times.
    pub forward: Timing,
    /// Inverse call times.
    pub backward: Timing,
}

/// A single run, rendered without rerunning the timers.
#[derive(Debug)]
pub struct Report {
    /// First line of the host C compiler's version output.
    pub compiler: String,
    /// Host CPU architecture.
    pub arch: &'static str,
    /// Calls in each timed sample.
    pub iterations: u32,
    /// Results in suite order.
    pub measurements: Vec<Measurement>,
}

/// Compile each source with the workspace CLI and time it alongside its C reference.
/// Returns an error on zero iterations, compilation, parity, clock or protocol failure.
pub fn run(iterations: u32) -> io::Result<Report> {
    runner::run(iterations)
}
