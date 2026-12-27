//! CLI prover, optimizer, diff, harness, and test-runner integration tests (including Tier 3 Z3 CLI proofs).

#[allow(dead_code)]
#[path = "../common/cli_json.rs"]
mod cli_json;
#[allow(dead_code)]
#[path = "../common/lift_helpers.rs"]
mod lift_helpers;
#[allow(dead_code)]
#[path = "../../../recant-lift/tests/support/mod.rs"]
mod lift_support;
#[allow(unused_imports)]
pub(crate) use lift_support::ir;
mod check_explain;
mod check_gate;
mod check_prove_loops;
mod diff;
mod diff_eta;
mod diff_v2;
mod diff_zero_burn;
mod harness;
mod harness_zero_burn;
mod junit_xml;
mod lifted_opt;
mod lifted_opt_mem;
#[cfg(feature = "opt-in")]
mod lifted_store_mixed;
mod narrow_contracts;
mod opt;
mod opt_certify_incremental;
mod opt_certs;
mod opt_certs_z3;
mod opt_corpus;
mod opt_energy;
mod opt_energy_lifted;
mod opt_energy_pins;
mod opt_park;
#[cfg(feature = "opt-in")]
mod opt_park_bend;
mod opt_park_cli;
mod opt_park_cli_z3;
mod opt_park_z3;
mod opt_pebble;
mod opt_sched;
mod opt_sched_offline;
mod opt_skip;
mod rewrite_frame;
#[allow(dead_code)]
#[path = "../common/support.rs"]
mod support;
mod test_runner;
mod test_v2;
mod test_zero_burn;
