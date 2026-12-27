#![doc = "Backend PISA-T, memory, call-link, and crypto kernel SMT certificates."]

extern crate alloc;

#[allow(dead_code)]
#[path = "../certs_common/clauses.rs"]
mod clauses;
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
mod arx256;
mod backend;
mod backend_backward_ends;
mod backend_backward_sim;
mod backend_backward_stops;
mod backend_call_links;
mod backend_call_transfers;
mod backend_cancel;
mod backend_cond_xordiff;
mod backend_far_join;
mod backend_far_sim;
mod backend_flow_park;
mod backend_memory;
mod backend_memory_effect;
mod backend_memory_flow;
mod backend_memory_near;
mod backend_memory_rules;
mod backend_memory_sim;
mod backend_memory_sim_near;
mod backend_memory_stop;
mod backend_pow2_guard;
mod backend_shift;
mod backend_wide_stop;
mod backend_zero;
mod backend_zero_kernels;
mod chacha20_block_rv32;
#[cfg(feature = "opt-in")]
mod chacha20_reg;
mod checker;
mod long_calls;
mod pisa;
mod select_cswap;
