//! Core `recant` binary integration tests.

#[allow(dead_code)]
#[path = "../common/bindgen_native.rs"]
mod bindgen_native;
#[allow(dead_code)]
#[path = "../common/cli_json.rs"]
mod cli_json;
mod cli_json_tests;
#[allow(dead_code)]
#[path = "../common/lift_helpers.rs"]
mod lift_helpers;
#[allow(dead_code)]
#[path = "../../../recant-lift/tests/support/mod.rs"]
mod lift_support;
#[allow(unused_imports)]
pub(crate) use lift_support::ir;
#[allow(dead_code)]
#[path = "../common/support.rs"]
mod support;
mod support_tests;

#[cfg(feature = "opt-in")]
mod agent_onboarding;
mod analyze;
mod analyze_diff_parity;
mod analyze_lifted;
#[cfg(feature = "opt-in")]
mod analyze_lifted_cmos;
mod arena;
mod array_expr_reads;
mod arx256;
mod bank;
mod bench;
mod bench_baseline;
mod bench_native;
mod bench_zero_burn;
mod borrows;
mod build_snapshot;
mod build_v2;
mod bulk_composite_ops;
mod chacha_reg;
mod check_snapshot;
mod check_v2;
mod check_zero_burn;
#[cfg(feature = "opt-in")]
mod completions_parity;
mod completions_sarif;
mod composite_locals;
mod const_cli_e2e;
mod const_eq;
mod const_fn_let_lengths;
mod const_fn_shift_fold;
mod const_generics;
mod const_if_while_let;
mod const_iter;
mod const_tuple_aliases;
mod contract_consts;
mod contract_enums;
mod contract_indexed_enums;
mod cost;
mod cost_bound_pair;
mod cost_contract;
mod cost_loops;
mod cost_pisa;
mod cost_recur;
mod cost_v2;
mod debug_core;
mod debug_nav_audit;
mod debug_rpc;
mod debug_zero_burn;
mod declared_memory;
mod deep_cast_chains;
mod deny;
mod diagnostics;
mod doc;
mod doc_const_and_ed2027;
mod doc_gates_and_tests;
mod doc_links_and_search;
mod doc_test_modifiers;
#[cfg(unix)]
mod doctor;
#[cfg(unix)]
mod doctor_v2;
#[cfg(unix)]
mod doctor_v3;
mod editions;
mod energy;
mod energy_budgets;
mod energy_lock;
mod enum_in_enum_payloads;
mod enum_payload_substructs;
mod enum_tuple_reads;
mod examples;
mod expr_match;
mod fuzz;
mod fuzz_enum_payloads;
mod fuzz_local_arrays;
mod fuzz_opt_mir_dot;
mod fuzz_v2;
mod generics_and_traits;
mod if_exit_payloads;
mod impl_methods;
mod import_identity;
mod in_end;
mod inc_store;
mod indexed_enum_reads;
mod indexed_field_match_retag;
mod indexed_scalar_calls;
mod init_manifest;
mod init_v2;
mod io;
mod io_energy;
mod lift_native_qr;
mod lint_algebraic;
mod lint_cli_and_gates;
mod lint_diff_and_discovery;
mod lint_idle_scope;
mod lint_json;
mod lint_rewrites_and_idle;
mod lint_rules_cleanup;
mod lint_rules_matrix;
mod lint_uncompute;
mod lint_uncompute_const;
mod local_arrays;
mod local_records;
#[cfg(feature = "opt-in")]
mod man_page_parity;
mod mir_v2;
mod mir_v3;
mod multi_dim;
mod named_enums;
mod named_run_vectors;
mod named_store;
mod pattern_matching;
mod pkg_remote_e2e;
mod proc_infer_holes;
mod profile;
mod profile_analyze_zero_burn;
mod profile_core;
mod profile_core_front;
mod profile_core_stream;
mod record_arrays;
mod recursive_frames;
mod recursive_params;
mod repl_core;
mod repl_tools_audit;
mod retag;
mod run_trace;
mod run_v2;
mod runtime_for_loops;
mod runtime_match_guards;
mod scalar_casts;
mod scalar_match;
mod scorecard;
mod script_flag;
mod self_and_slices;
mod short_stores;
mod slices;
mod source_budgets;
mod spatial_cmd;
mod stdin_cache_guards;
mod stdin_parity;
mod strided_loops;
mod swaps_len;
mod target_arch;
mod targets_cmd;
mod tuples;
mod usage;
mod wide_division;
mod wide_language;
mod with_composite_locals;
mod zero_burn_parity;
