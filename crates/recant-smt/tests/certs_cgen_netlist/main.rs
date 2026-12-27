#![doc = "C99 codegen and reversible netlist SMT certificates."]

#[allow(dead_code)]
#[path = "../certs_common/support.rs"]
mod support;
#[allow(unused_imports)]
pub(crate) use support::ir;
#[cfg(feature = "opt-in")]
#[allow(unused_imports)]
pub(crate) use support::pid_fft_ir;
mod cgen;
mod ed2027;
mod netlist;
