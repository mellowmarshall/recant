"""Deterministic duration weights (in seconds) for LPT test scheduling (#2632).

Calibrated from x86_64 baseline profiling on `origin/main` so weighted LPT
sharding and chunking eliminate multi-x shard/chunk skew deterministically
across separate shard processes without mutable runtime state.
"""

from __future__ import annotations

DEFAULT_WEIGHT = 0.1

# Exact per-test Tier 2 durations (seconds) measured single-threaded.
TIER2_EXACT: dict[str, float] = {
    "selfhost_emit::tier2_stage1_c_matches_every_run_line_and_compiles_its_own_source": 58.5,
    "cost_pisa::tier2_pisa_worst_cases_cover_the_core_on_every_example_run": 36.1,
    "cgen::tier2_native_c_matches_every_run_line_of_spec_lang": 34.3,
    "cost::tier2_worst_cases_cover_seeded_runs_of_every_lifted_program": 17.4,
    "cgen_undo::tier2_native_c_keeps_many_memory_pairs_off_the_stack": 5.7,
    "grammar::tier2_every_line_mutant_is_refused_by_both_gates_or_read_alike": 5.2,
    "slice::tests::tier2_two_level_and_places_two_columns": 4.3,
    "cost_pisa::tier2_pisa_worst_cases_cover_the_core_on_every_lifted_program": 4.1,
    "selfhost_ed2028::tier2_ed2028_spatial_parity": 4.0,
    "stdlib_zlib::tier2_zlib_streams": 4.0,
    "far::tier2_a_wrong_far_branch_offset_is_caught": 3.7,
    "tier2_audit_reproduces_certs_lock": 3.3,
    "costing::tier2_the_cost_by_procedure_is_the_whole_compiles_on_the_real_programs": 2.7,
    "flows::tier2_near_misses_of_the_far_flows_are_refused": 2.7,
    "scorecard::tier2_beachhead_scorecard_covers_all_12_workloads_without_fabricated_cmos": 2.5,
    "opt_energy_lifted::tier2_opt_lowers_calibrated_energy_on_every_lifted_kernel_it_rewrites": 2.5,
    "conv::tier2_cnn2d_matches_ort_on_every_row": 2.4,
    "locals::tier2_near_misses_of_local_arrays_and_copies_are_refused_by_the_checker": 2.3,
    "egraph::tier2_the_egraph_pass_on_every_real_program": 2.3,
    "diff_eta::tier2_diff_eta_report_covers_every_algorithm_of_both_suites": 2.0,
    "flows::tier2_far_forms_match_and_compose": 2.0,
    "lift_checker::tier2_near_misses_of_the_lift_are_refused": 1.6,
    "tests::tier2_placed_and_routes_in_two_rows": 1.4,
    "far::tier2_each_conditional_pair_is_near_at_its_limit_and_far_past_it": 1.3,
    "limits::tier2_long_flat_body": 1.3,
    "lift_loops::tier2_every_lifted_loop_passes_the_structural_check": 1.1,
}

# Exact per-test Tier 3 durations (seconds) on warm cert cache.
TIER3_EXACT: dict[str, float] = {
    "q16_round_div::q16_round_div_proves_cold_and_refutes_mutants_with_z3": 20.0,
    "x25519::x25519_certificates_prove_with_z3": 18.7,
    "algorithms::suite_lift_and_backend_certificates": 16.7,
    "iir_push::iir_cascade_push_proves_cold_and_refutes_mutants_with_z3": 14.2,
    "opt_park_z3::with_the_solver_parked_programs_prove_cold_both_ways_and_mutants_are_refuted": 8.4,
    "target32::the_rv32im_lifts_are_certified": 6.6,
    "q16_div::q16_div_certificates_prove_with_z3": 5.4,
    "scall_aes_call::call_certificates_prove_with_z3": 5.3,
    "sim_backend_blocks::multi_procedure_blocks_prove_and_mutated_fix16_div_block_is_refuted": 5.0,
    "aes_round_expand::round_and_expand_key_certificates_prove_with_z3": 4.9,
    "backend_range_closed::closed_offset_code_is_certified": 3.5,
    "lift_sim::a_counter_that_does_not_step_by_one_is_refuted": 3.0,
    "cache::a_model_is_kept_whole_under_the_rlimit_it_ran_at": 2.8,
    "gaps::gaps_lift_and_backend_certificates": 2.7,
    "flows::backend_flow_lemmas_are_proved": 2.1,
    "flows::wrong_flow_templates_are_refuted": 2.0,
    "gaps::a_wrong_bound_guess_is_refuted": 1.7,
    "q16_round_div::q16_round_div_fast_path_dirty_ancilla_inverse_mutant_refutes_with_z3": 1.6,
    "opt::with_the_solver_every_kept_rewrite_is_proved": 1.6,
    "check_explain::induction_names_failed_obligations_and_reports_model_states": 0.85,
    "harness::with_the_solver_harness_proves_and_refuses_on_a_fresh_cache": 0.6,
    "diff::diff_live_z3_proved_refuted_unknown_and_no_contracts": 0.5,
    "opt_pebble::with_the_solver_a_burn_is_kept_only_when_its_certificate_proves": 0.45,
    "lifted_opt_mem::with_the_solver_memory_wrappers_are_proved_and_near_misses_refused": 0.4,
    "check_explain::feistel_counterexample_replays_on_the_cli": 0.35,
    "check_prove_loops::annotated_loops_are_proved_with_no_fuel_and_no_run_line": 0.35,
    "test_runner::prove_checks_contracts_and_loop_invariants": 0.25,
    "narrow_contracts::narrow_contract_terms_prove_what_the_body_runs": 0.25,
}

# Per-test Tier 3 module weights (seconds/test) for `recant-smt` solver suites.
TIER3_MODULES: dict[str, float] = {
    "q16_round_div": 2.0,
    "x25519": 7.7,
    "iir_push": 6.3,
    "algorithms": 4.2,
    "scall_aes_call": 5.2,
    "q16_div": 5.4,
    "aes_round_expand": 5.0,
    "sim_backend_blocks": 5.0,
    "backend_range_closed": 3.5,
    "lift_sim": 2.2,
    "slices_ptr_near": 2.0,
    "target32": 1.5,
    "slices_ptr": 1.45,
    "egraph_certs": 1.4,
    "backend_far_join": 1.3,
    "slices_near": 1.2,
    "thumbv7em": 1.1,
    "rewrite": 1.0,
    "backend_memory_flow": 0.9,
    "lift_sim_tops": 0.86,
    "cache": 0.85,
    "gaps": 0.8,
    "lift_loops": 0.8,
    "encoder": 0.55,
    "proofs": 0.42,
    "backend_split": 0.4,
    "flows": 0.35,
    "lift_checker": 0.26,
    "backend_range": 0.25,
}

# Exact per-test Tier 1 durations (seconds) for top single-test Tier 1 stragglers.
# `selfhost::stage1_emit_smoke_accepts_core_and_refuses_invalid` builds the shared
# disk-cached Stage-1 compiler (~76s cold; ~2s warm) so pinning it to 76.0s
# starts `cli_selfhost` at t=0 on one shard while the sibling shard hits warm cache.
TIER1_EXACT: dict[str, float] = {
    "selfhost::stage1_emit_smoke_accepts_core_and_refuses_invalid": 76.0,
    "q16_round_div::q16_round_div_readers_agree_refuse_near_misses_and_build_certs": 63.8,
    "live_solver_and_rust_oracles_cover_every_bound": 34.2,
    "iir_push::iir_cascade_push_dual_readers_certs_near_misses_and_mutants": 29.0,
    "examples::scoped_examples_run_forward_and_backward_on_both_engines": 26.0,
    "every_island_count_through_pisa_t": 25.1,
    "independent_exports_are_identical_even_with_reordered_inputs": 16.9,
    "proc_infer_holes::number_example_and_four_ntt_convolutions_16_to_128_match_explicit_and_both_engines": 16.7,
    "manifest_replays_all_three_live_suites": 16.1,
    "cost::worst_cases_cover_every_example_run": 13.2,
    "stdlib_ekf::stdlib_ekf_has_zero_erasure_and_is_canonical_and_documented": 12.9,
    "lint_uncompute::lint_001_scoped_transform_and_stdlib_have_no_broken_fixes": 11.4,
    "panels_match_the_manifest_and_have_bounded_geometry": 8.5,
    "adversarial_names_and_rejected_telemetry": 8.1,
    "stdlib_ekf::stdlib_ekf_update_matches_recant_workloads_on_both_engines": 6.4,
    "app_leak_locator::app_leak_locator_stops_on_a_sample_word_outside_q15": 5.3,
    "stdlib_xcorr::stdlib_xcorr_is_canonical_lint_clean_documented_and_erases_nothing": 5.1,
    "stdlib_ekf::stdlib_ekf_update_statuses_come_in_recant_workloads_order": 5.1,
    "app_spike_sorter::app_spike_sorter_stops_on_a_sample_word_outside_q15": 5.0,
    "stdlib_ekf::stdlib_ekf_predict_matches_recant_workloads_on_both_engines": 4.4,
    "stdlib_xcorr::stdlib_xcorr_via_fft_run_lines_match_recant_workloads_on_both_engines": 4.3,
    "app_beamformer::app_beamformer_stops_on_a_sample_word_outside_q15": 4.3,
    "app_leak_locator::app_leak_locator_is_canonical_documented_and_erases_only_its_samples": 4.3,
    "app_spike_sorter::app_spike_sorter_is_canonical_documented_and_erases_only_its_samples": 4.0,
    "app_beamformer::app_beamformer_is_canonical_documented_and_erases_only_its_samples": 3.5,
    "proc_infer_holes::matrix_product_all_seven_subsets_and_row_shear_match_explicit_and_both_engines": 2.9,
    "proc_infer_holes::bit_transpose_byte_transpose_and_mtf_match_explicit_and_both_engines": 2.4,
    "optimal_chain_and_live_ort_transport": 1.3,
    "pool_and_view_probe_at_three_islands": 1.1,
}

# Per-test Tier 1 module weights (seconds/test) for heavy Tier 1 modules.
TIER1_MODULES: dict[str, float] = {
    "q16_round_div": 63.8,
    "iir_push": 29.0,
    "q16_sqrt": 8.1,
    "sim_backend_blocks": 5.7,
    "backend_shift": 4.9,
    "app_leak_locator": 4.8,
    "app_spike_sorter": 4.5,
    "thumbv7em": 4.6,
    "trace": 4.2,
    "app_beamformer": 3.8,
    "macro_tile": 3.2,
    "app_grid_phasor": 3.1,
    "aes_round_expand": 2.9,
    "lint_cli_and_gates": 2.6,
    "opt_sched": 2.4,
    "aarch64": 2.3,
    "sha256": 2.3,
    "scall_aes_call": 2.2,
    "selfhost_emit": 2.2,
    "q16_div": 2.0,
    "qgemm_lcg": 1.9,
    "lint_uncompute": 1.8,
    "stdlib_xcorr": 1.7,
    "selfhost_modern": 1.6,
    "onnx": 1.6,
    "stdlib_ekf": 1.6,
    "selfhost": 1.5,
    "qmatrix_fit": 1.5,
    "x25519": 1.5,
    "wf_links": 1.4,
    "bindgen": 1.4,
    "xcorr_direct": 1.4,
    "qconv_at": 1.4,
    "energy_budgets": 1.4,
    "lint_rules_cleanup": 1.4,
    "selfhost_secret": 1.3,
    "wide_division": 1.3,
    "stdlib_hmac": 1.3,
    "stdlib_fft": 1.3,
    "stdlib_lz77": 1.3,
    "stage_cell": 1.2,
    "stdlib_aes": 1.2,
    "grammar": 1.2,
    "doc": 1.1,
    "programs": 1.1,
    "app_authenticator": 1.0,
    "stdlib_spike": 0.9,
    "stdlib_x25519": 0.9,
    "check_v2": 0.8,
    "park_env": 0.75,
    "stdlib_poly1305": 0.66,
    "cost_pisa": 0.64,
    "stdlib_zlib": 0.64,
    "diagnostics": 0.61,
    "struct_widths": 0.56,
    "joins": 0.54,
    "indexed_scalar_calls": 0.52,
    "backend_range_closed": 0.51,
    "stdlib_huffman": 0.51,
    "stdlib_sha2": 0.50,
    "clock_tree": 0.5,
    "macro_svg": 0.5,
    "stdlib_beamform": 0.49,
    "bench_native": 0.47,
    "lift_sim_tops": 0.41,
    "ship_select": 0.4,
    "proc_infer_holes": 0.35,
    "indexed_field_match_retag": 0.28,
    "names": 0.27,
    "backend_disjoint_or": 0.24,
    "backend_andn": 0.23,
    "stdin_parity": 0.21,
    "examples": 0.15,
}

# Fallback target-level per-test weights for binaries whose modules aren't individually listed.
TIER1_TARGETS: dict[str, float] = {
    "recant-netlist::adiabatic": 1.5,
    "recant-cgen::spatial": 0.8,
    "recant-opt::egraph_parity": 0.5,
    "recant-viz::spatial_transient_atlas": 0.4,
    "recant-lsp::lsp": 0.3,
    "recant-engine::engine": 0.25,
    "recant-core-model::model": 0.25,
    "recant-workloads::workloads": 0.25,
    "recant-syntax::syntax": 0.2,
}


_LIBTEST_VALUE_FLAGS: frozenset[str] = frozenset({
    "--skip",
    "--test-threads",
    "--format",
    "--color",
    "--logfile",
    "--shuffle-seed",
    "-Z",
})


def infer_tier(libtest_args: list[str]) -> str:
    if "--ignored" in libtest_args:
        skip_next = False
        for a in libtest_args:
            if skip_next:
                skip_next = False
                continue
            if a in _LIBTEST_VALUE_FLAGS:
                skip_next = True
                continue
            if a.startswith("-"):
                continue
            if "tier2_" in a:
                return "tier2"
        return "tier3"
    return "tier1"


def test_weight(tier: str, label: str, test_name: str) -> float:
    """Return estimated duration weight in seconds for one test."""
    mod = test_name.split("::", 1)[0] if "::" in test_name else test_name
    if tier == "tier2":
        if test_name in TIER2_EXACT:
            return TIER2_EXACT[test_name]
        return 0.5
    if tier == "tier3":
        if test_name in TIER3_EXACT:
            return TIER3_EXACT[test_name]
        if mod in TIER3_MODULES:
            return TIER3_MODULES[mod]
        return 0.25
    # tier1
    if test_name in TIER1_EXACT:
        return TIER1_EXACT[test_name]
    if mod in TIER1_MODULES:
        return TIER1_MODULES[mod]
    if label in TIER1_TARGETS:
        return TIER1_TARGETS[label]
    return DEFAULT_WEIGHT
