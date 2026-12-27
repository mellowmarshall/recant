#![doc = "Optimizer, e-graph, rewrite, pebbling, and schedule SMT certificates."]

#[allow(dead_code)]
#[path = "../certs_common/proof_helpers.rs"]
mod proof_helpers;
#[allow(dead_code)]
#[path = "../certs_common/support.rs"]
mod support;
#[allow(unused_imports)]
pub(crate) use support::ir;
#[cfg(feature = "opt-in")]
#[allow(unused_imports)]
pub(crate) use support::pid_fft_ir;
mod costing;
mod egraph;
mod egraph_certs;
mod optimized;
mod pebble;
mod pebble_calibrated;
mod rewrite;
mod rewrite_frame;
mod rules;
mod sched;
mod sched_live;
mod spatial_pisa;
