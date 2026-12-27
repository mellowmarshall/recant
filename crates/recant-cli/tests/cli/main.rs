//! The real `recant` binary (`CARGO_BIN_EXE_recant`), end to end (crate
//! README, Tests): the examples' run lines on both engines, `mir` and
//! `build` against the stage crates, `profile` against both engines' counts and its `--energy` figure, `analyze`'s per-procedure attribution, tiers and cost sites, the worst cases against R-MIR runs (the recursion rule's among them) and the PISA-T ones against the core model's, `check` against recant-syntax's
//! renderings, `--opt` with and without the solver, and the usage errors
//! and exit codes; and the workspace's test tiers (`tiers`), their work budgets
//! (`budgets`), and certificate replay trust (`cert_trust`).

#[cfg(feature = "opt-in")]
mod agent_onboarding;
mod analyze;
mod analyze_diff_parity;
mod analyze_lifted;
#[cfg(feature = "opt-in")]
mod analyze_lifted_cmos;
mod app_authenticator;
mod app_auv_nav_tick;
mod app_beamformer;
mod app_grid_phasor;
mod app_leak_locator;
mod app_spike_sorter;
mod app_vibration_monitor;
mod apps_auv;
mod apps_battery;
mod arena;
mod array_expr_reads;
mod arx256;
mod bank;
mod bench;
mod bench_baseline;
mod bench_native;
mod bench_zero_burn;
mod bindgen;
#[cfg(feature = "opt-in")]
mod bindgen_arm64_abi;
#[cfg(feature = "opt-in")]
mod bindgen_cpp;
mod bindgen_fixtures;
mod bindgen_go_reject;
mod bindgen_go_ts_tier2;
#[cfg(feature = "opt-in")]
mod bindgen_js;
mod bindgen_native;
#[cfg(feature = "opt-in")]
mod bindgen_python;
mod bindgen_v2;
mod bindgen_vectors;
mod borrows;
mod budgets;
mod build_snapshot;
mod build_v2;
mod bulk_composite_ops;
mod burn_composite;
mod cert_trust;
mod cgen;
mod cgen_literal;
mod cgen_undo;
mod chacha_reg;
mod check_explain;
mod check_gate;
mod check_prove_loops;
mod check_snapshot;
mod check_v2;
mod check_zero_burn;
mod cli_json;
#[cfg(feature = "opt-in")]
mod completions_parity;
mod completions_sarif;
mod const_cli_e2e;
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
mod derived_ops;
mod diagnostics;
mod diff;
mod diff_eta;
mod diff_v2;
mod diff_zero_burn;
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
mod ed2027;
mod editions;
mod energy;
mod energy_budgets;
mod energy_lock;
mod examples;
mod expr_match;
mod fleet_reads;
mod fuzz;
mod fuzz_enum_payloads;
mod fuzz_local_arrays;
mod fuzz_opt_mir_dot;
mod fuzz_v2;
mod harness;
mod harness_zero_burn;
mod if_exit_payloads;
mod impl_methods;
mod import_identity;
mod in_end;
mod inc_store;
mod indexed_scalar_calls;
mod init_manifest;
mod init_v2;
mod io;
mod io_energy;
mod junit_xml;
mod lifted_opt;
mod lifted_opt_mem;
#[cfg(feature = "opt-in")]
mod lifted_store_mixed;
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
mod narrow_contracts;
mod native_run;
mod netlist;
mod netlist_optical;
mod onnx;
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
mod rewrite_frame;
mod runtime_for_loops;
mod scalar_casts;
mod scalar_match;
mod scorecard;
mod script_flag;
mod secret;
mod self_and_slices;
mod selfhost;
#[cfg(feature = "opt-in")]
mod selfhost_aparams;
#[cfg(feature = "opt-in")]
mod selfhost_array_reads;
#[cfg(feature = "opt-in")]
mod selfhost_budget;
#[cfg(feature = "opt-in")]
mod selfhost_budget_classes;
#[cfg(feature = "opt-in")]
mod selfhost_bytes;
mod selfhost_cache;
#[cfg(feature = "opt-in")]
mod selfhost_cagg;
#[cfg(feature = "opt-in")]
mod selfhost_casts;
#[cfg(feature = "opt-in")]
mod selfhost_cfn;
#[cfg(feature = "opt-in")]
mod selfhost_cfn_rec;
#[cfg(feature = "opt-in")]
mod selfhost_cgen;
#[cfg(feature = "opt-in")]
mod selfhost_cgen_fn;
#[cfg(feature = "opt-in")]
mod selfhost_cgen_infer;
#[cfg(feature = "opt-in")]
mod selfhost_cloop;
#[cfg(feature = "opt-in")]
mod selfhost_const_exprs;
#[cfg(feature = "opt-in")]
mod selfhost_consts;
#[cfg(feature = "opt-in")]
mod selfhost_contracts;
#[cfg(feature = "opt-in")]
mod selfhost_crec;
mod selfhost_emit;
#[cfg(feature = "opt-in")]
mod selfhost_enums;
#[cfg(feature = "opt-in")]
mod selfhost_expr_match;
#[cfg(feature = "opt-in")]
mod selfhost_generics_traits;
#[cfg(feature = "opt-in")]
mod selfhost_generics_traits_neg;
#[cfg(feature = "opt-in")]
mod selfhost_gimpl;
#[cfg(feature = "opt-in")]
mod selfhost_idxarg;
#[cfg(feature = "opt-in")]
mod selfhost_impl;
#[cfg(feature = "opt-in")]
mod selfhost_imports;
#[cfg(feature = "opt-in")]
mod selfhost_limits;
#[cfg(feature = "opt-in")]
mod selfhost_limits_parity;
#[cfg(feature = "opt-in")]
mod selfhost_main_bugs;
#[cfg(feature = "opt-in")]
mod selfhost_match;
#[cfg(feature = "opt-in")]
mod selfhost_mempark;
mod selfhost_modern;
#[cfg(feature = "opt-in")]
mod selfhost_params;
#[cfg(feature = "opt-in")]
mod selfhost_rcasts;
#[cfg(feature = "opt-in")]
mod selfhost_rec_ed27;
#[cfg(feature = "opt-in")]
mod selfhost_records;
#[cfg(feature = "opt-in")]
mod selfhost_recursion;
#[cfg(feature = "opt-in")]
mod selfhost_scalar_match;
mod selfhost_secret;
#[cfg(feature = "opt-in")]
mod selfhost_secret_matrix;
#[cfg(feature = "opt-in")]
mod selfhost_simd_fixed_law;
#[cfg(feature = "opt-in")]
mod selfhost_simd_fixed_law_neg;
#[cfg(feature = "opt-in")]
mod selfhost_slice_bounds;
#[cfg(feature = "opt-in")]
mod selfhost_slices;
#[cfg(feature = "opt-in")]
mod selfhost_strided_loops;
#[cfg(feature = "opt-in")]
mod selfhost_swaps;
#[cfg(feature = "opt-in")]
mod selfhost_types;
#[cfg(feature = "opt-in")]
mod selfhost_vis_eff;
#[cfg(feature = "opt-in")]
mod selfhost_wide;
#[cfg(feature = "opt-in")]
mod selfhost_wide_loops;
#[cfg(feature = "opt-in")]
mod selfhost_with;
#[cfg(feature = "opt-in")]
mod selfhost_with_scalar;
mod ship_select;
mod short_stores;
mod signed;
mod slices;
mod source_budgets;
mod stdin_cache_guards;
mod stdin_parity;
mod stdlib;
#[cfg(feature = "opt-in")]
mod stdlib_bend;
mod stdlib_slice;
mod stdlib_v2;
mod support;
mod swaps_len;
mod target_arch;
mod targets_cmd;
mod test_runner;
mod test_v2;
mod test_zero_burn;
mod tier_opt_in;
mod tier_targets;
mod tiers;
mod tuples;
mod usage;
mod with_uncompute;
mod zero_burn_parity;

mod wide_division;
mod wide_language;

mod const_generics;
mod generics_and_traits;

mod stdlib_ed2027;

mod stdlib_ed2027_artifacts;

mod lift_native_qr;
#[path = "../../../recant-lift/tests/support/mod.rs"]
#[allow(dead_code)]
mod lift_support;
#[allow(unused_imports)]
pub(crate) use lift_support::ir;

mod mir_v2;
mod mir_v3;
mod multi_dim;
mod named_enums;
mod named_run_vectors;
mod named_store;

mod fix_cmd;
mod fmt_cmd;
mod fmt_v2;
mod stdlib_codec;
#[cfg(feature = "opt-in")]
mod stdlib_codec_targets;
mod stdlib_matrix;

mod stdlib_bignum;

mod composite_locals;
mod const_eq;
mod const_fn_let_lengths;
mod const_fn_shift_fold;
mod const_if_while_let;
mod const_iter;
mod const_tuple_aliases;
mod contract_consts;
mod contract_enums;
mod contract_indexed_enums;
mod enum_in_enum_payloads;
mod enum_payload_substructs;
mod enum_tuple_reads;
mod indexed_enum_reads;
mod indexed_field_match_retag;
mod runtime_match_guards;
mod with_composite_locals;

mod engine_program;
mod stdlib_aes;
mod stdlib_beamform;
mod stdlib_checksum;
mod stdlib_cipher;
mod stdlib_cordic;
mod stdlib_ekf;
mod stdlib_fft;
mod stdlib_filter;
mod stdlib_fips;
mod stdlib_fir_q15;
mod stdlib_galois;
mod stdlib_hmac;
mod stdlib_huffman;
mod stdlib_lz77;
mod stdlib_number;
mod stdlib_permute;
mod stdlib_pid_q15;
mod stdlib_poly1305;
mod stdlib_prng_ecc_transform;
mod stdlib_qconv;
mod stdlib_qgemm;
mod stdlib_qgemm_fixed;
mod stdlib_sha2;
mod stdlib_sort;
mod stdlib_spike;
mod stdlib_sponge;
mod stdlib_wavelet;
mod stdlib_x25519;
mod stdlib_xcorr;
mod stdlib_zlib;

mod strided_loops;

mod run_trace;
mod run_v2;
