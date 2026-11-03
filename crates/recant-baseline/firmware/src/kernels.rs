//! The recant-workloads kernels the firmware runs, compiled from their own
//! source files: recant-workloads as a whole needs `std` (its f64 and
//! `Vec` kernels), but these files use only `core`. No code is copied; the
//! kernels that run on the core are the golden models themselves.
//! recant-baseline's `kernels` module names the same modules of the
//! recant-workloads crate, so `suite.rs` builds against either.

#[path = "../../../recant-workloads/src/adler32.rs"]
pub mod adler32;
#[path = "../../../recant-workloads/src/crc32.rs"]
pub mod crc32;
#[path = "../../../recant-workloads/src/pid.rs"]
pub mod pid;
