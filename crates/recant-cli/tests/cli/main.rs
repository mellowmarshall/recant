//! The real `recant` binary (`CARGO_BIN_EXE_recant`), end to end (crate
//! README, Tests): the examples' run lines on both engines, `mir` and
//! `build` against the stage crates, `profile` against both engines' counts and its `--energy` figure, `analyze`'s per-procedure attribution, tiers and cost sites, the worst cases against R-MIR runs (the recursion rule's among them) and the PISA-T ones against the core model's, `check` against recant-syntax's
//! renderings, `--opt` with and without the solver, and the usage errors
//! and exit codes; and the workspace's test tiers (`tiers`), their work budgets
//! (`budgets`), and certificate replay trust (`cert_trust`).

mod analyze;
mod analyze_diff_parity;
mod analyze_lifted;
mod apps_auv;
mod apps_battery;
mod array_expr_reads;
mod arx256;
mod bank;
mod bench;
mod bench_baseline;
mod bindgen;
mod bindgen_composite_consts;
mod bindgen_cpp;
mod bindgen_go;
mod bindgen_js;
mod bindgen_native;
mod bindgen_opt_consts;
mod bindgen_python;
mod bindgen_python_validation;
mod bindgen_tagged_c_rust;
mod bindgen_tagged_python;
mod bindgen_v2;
mod bindgen_v3;
mod borrows;
mod budgets;
mod build_v2;
mod bulk_composite_ops;
mod cert_trust;
mod chacha_reg;
mod check_explain;
mod check_gate;
mod check_prove_loops;
mod check_v2;
mod check_zero_burn;
mod completions_parity;
mod completions_sarif;
mod const_array_combinators;
mod const_array_param_patterns;
mod const_arrays;
mod cost;
mod cost_contract;
mod cost_loops;
mod cost_pisa;
mod cost_recur;
mod cost_recur_facts;
mod cost_recur_more;
mod cost_recur_tight;
mod cost_v2;
mod debug;
mod debug_v2;
mod debug_v3;
mod debug_v4;
mod debug_v5;
mod debug_v6;
mod debug_v7;
mod debug_v8;
mod declared_memory;
mod deny;
mod derived_ops;
mod diagnostics;
mod diff;
mod diff_eta;
mod diff_v2;
mod doc;
mod doc_gate;
mod doc_test_v2;
mod doc_test_v3;
mod doc_v2;
mod doc_v3;
mod doc_v4;
mod doc_v5;
mod doc_v6;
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
mod if_exit_payloads;
mod impl_methods;
mod init_manifest;
mod init_v2;
mod io;
mod lifted_opt;
mod lifted_opt_mem;
mod lifted_store_mixed;
mod lint;
mod lint_algebraic;
mod lint_diff_walk;
mod lint_doc_ed2027;
mod lint_options;
mod lint_v2;
mod lint_v3;
mod lint_v4;
mod lint_v5;
mod lint_v6;
mod local_arrays;
mod local_records;
mod onnx;
mod opt;
mod opt_certs;
mod opt_certs_z3;
mod opt_corpus;
mod opt_energy;
mod opt_energy_lifted;
mod opt_energy_pins;
mod opt_park;
mod opt_park_bend;
mod opt_park_z3;
mod pattern_matching;
mod profile;
mod record_arrays;
mod repl;
mod repl_v2;
mod repl_v3;
mod repl_v4;
mod repl_v5;
mod repl_v6;
mod repl_v7;
mod repl_v8;
mod repl_v9;
mod retag;
mod runtime_for_loops;
mod scalar_casts;
mod scalar_match;
mod scorecard;
mod script_flag;
mod secret;
mod self_and_slices;
mod ship_select;
mod signed;
mod source_budgets;
mod stdlib;
mod stdlib_slice;
mod stdlib_v2;
mod support;
mod swaps_len;
mod test_runner;
mod test_v2;
mod test_zero_burn;
mod tier_targets;
mod tiers;
mod tuples;
mod usage;
mod with_uncompute;
mod zero_burn_parity;

mod wide_language;

mod const_exprs;
mod const_generic_types;
mod const_generics;
mod const_grammar_polish;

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

mod fmt_cmd;
mod fmt_v2;
mod stdlib_codec;
mod stdlib_codec_targets;
mod stdlib_matrix;

mod stdlib_bignum;

mod composite_locals;
mod const_assert;
mod const_builtins;
mod const_builtins_v10;
mod const_builtins_v11;
mod const_builtins_v12;
mod const_builtins_v2;
mod const_builtins_v4;
mod const_builtins_v6;
mod const_builtins_v7;
mod const_builtins_v8;
mod const_builtins_v9;
mod const_chained_writes;
mod const_eq;
mod const_fn;
mod const_fn_arrays_match;
mod const_fn_destructure;
mod const_fn_enums;
mod const_fn_generics;
mod const_fn_records;
mod const_fn_while_control;
mod const_from_bytes;
mod const_if_while_let;
mod const_impl_fn;
mod const_int_math;
mod const_iter;
mod const_match_guards;
mod const_postfix_receivers;
mod const_records;
mod const_struct_assign;
mod const_tuple_aliases;
mod const_typed_array_refs;
mod const_value_expr;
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

mod stdlib_checksum;
mod stdlib_cipher;
mod stdlib_filter;
mod stdlib_galois;
mod stdlib_number;
mod stdlib_permute;
mod stdlib_prng_ecc_transform;
mod stdlib_sort;
mod stdlib_sponge;

mod strided_loops;

mod run_trace;
mod run_v2;
