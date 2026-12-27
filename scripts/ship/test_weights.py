"""Deterministic duration weights (in seconds) for LPT test scheduling (#2632).

Calibrated from x86_64 baseline profiling on `origin/main` so weighted LPT
sharding and chunking eliminate multi-x shard/chunk skew deterministically
across separate shard processes without mutable runtime state.
"""

from __future__ import annotations

DEFAULT_WEIGHT = 0.1

# Exact per-test Tier 2 durations (seconds) measured single-threaded.
TIER2_EXACT: dict[str, float] = {
    "selfhost_emit::tier2_stage1_c_matches_every_run_line_and_compiles_its_own_source": 48.0,
    "cost_pisa::tier2_pisa_worst_cases_cover_the_core_on_every_example_run": 36.1,
    "cgen::tier2_native_c_matches_every_run_line_of_spec_lang": 34.3,
    "cost::tier2_worst_cases_cover_seeded_runs_of_every_lifted_program": 17.4,
    "cgen_undo::tier2_native_c_keeps_many_memory_pairs_off_the_stack": 5.7,
    "grammar::tier2_every_line_mutant_is_refused_by_both_gates_or_read_alike": 5.2,
    "slice::tests::tier2_two_level_and_places_two_columns": 4.3,
    "cost_pisa::tier2_pisa_worst_cases_cover_the_core_on_every_lifted_program": 4.1,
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
    "x25519::x25519_certificates_prove_with_z3": 15.5,
    "iir_push::iir_cascade_push_proves_cold_and_refutes_mutants_with_z3": 12.7,
    "algorithms::suite_lift_and_backend_certificates": 12.6,
    "opt_park_z3::with_the_solver_parked_programs_prove_cold_both_ways_and_mutants_are_refuted": 8.4,
    "q16_round_div::q16_round_div_fast_path_dirty_ancilla_inverse_mutant_refutes_with_z3": 2.0,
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
    "q16_round_div": 11.1,
    "x25519": 7.7,
    "iir_push": 6.3,
    "algorithms": 4.2,
    "scall_aes_call": 2.8,
    "q16_div": 2.7,
    "gaps": 2.4,
    "target32": 2.3,
    "aes_round_expand": 2.3,
    "lift_sim": 2.1,
    "backend_range_closed": 1.8,
    "sim_backend_blocks": 1.7,
    "flows": 1.5,
    "cache": 1.4,
    "egraph_certs": 1.4,
    "backend_far_join": 1.3,
    "lift_sim_tops": 1.2,
    "rewrite": 1.0,
    "proofs": 1.0,
    "backend_memory_flow": 0.9,
    "slices_ptr_near": 0.9,
    "backend_range": 0.8,
    "lift_loops": 0.8,
    "slices_ptr": 0.7,
    "backend_split": 0.7,
}

# Exact per-test Tier 1 durations (seconds) for top single-test Tier 1 stragglers.
TIER1_EXACT: dict[str, float] = {
    "q16_round_div::q16_round_div_readers_agree_refuse_near_misses_and_build_certs": 42.0,
    "iir_push::iir_cascade_push_dual_readers_certs_near_misses_and_mutants": 16.5,
}

# Per-test Tier 1 module weights (seconds/test) for heavy Tier 1 modules.
TIER1_MODULES: dict[str, float] = {
    "q16_round_div": 42.0,
    "iir_push": 16.5,
    "q16_sqrt": 8.1,
    "ship_select": 7.9,
    "cost": 6.9,
    "proc_infer_holes": 6.6,
    "stdlib_ekf": 5.9,
    "sim_backend_blocks": 5.8,
    "backend_shift": 4.9,
    "app_leak_locator": 4.6,
    "app_spike_sorter": 4.5,
    "aes_round_expand": 4.3,
    "trace": 4.2,
    "lint_uncompute": 4.2,
    "app_beamformer": 3.7,
    "macro_tile": 3.2,
    "app_grid_phasor": 2.8,
    "scall_aes_call": 2.8,
    "opt_sched": 2.4,
    "stdlib_xcorr": 2.4,
    "aarch64": 2.4,
    "sha256": 2.3,
    "grammar": 2.2,
    "examples": 2.0,
    "q16_div": 1.9,
    "qgemm_lcg": 1.9,
    "backend_range_closed": 1.8,
    "indexed_field_match_retag": 1.6,
    "onnx": 1.6,
    "stdlib_hmac": 1.6,
    "joins": 1.6,
    "stdlib_lz77": 1.5,
    "stdlib_fft": 1.5,
    "qmatrix_fit": 1.5,
    "wf_links": 1.4,
    "thumbv7em": 1.4,
    "bindgen": 1.4,
    "xcorr_direct": 1.4,
    "qconv_at": 1.4,
    "energy_budgets": 1.3,
    "indexed_scalar_calls": 1.3,
    "stage_cell": 1.2,
    "stdlib_spike": 1.2,
    "stdlib_aes": 1.2,
    "doc": 1.1,
    "programs": 1.1,
    "backend_andn": 1.0,
    "struct_widths": 1.0,
    "stdlib_x25519": 1.0,
    "aes_call": 0.8,
    "park_env": 0.75,
    "backend_disjoint_or": 0.65,
    "names": 0.6,
    "target32": 0.55,
    "trips_odd": 0.55,
    "clock_tree": 0.5,
    "stdin_parity": 0.5,
    "macro_svg": 0.5,
}

# Fallback target-level per-test weights for binaries whose modules aren't individually listed.
TIER1_TARGETS: dict[str, float] = {
    "recant-netlist::adiabatic": 1.5,
    "recant-lsp::lsp": 0.3,
    "recant-syntax::syntax": 0.2,
    "recant-opt::egraph_parity": 0.5,
    "recant-cgen::spatial": 0.8,
    "recant-engine::engine": 0.25,
    "recant-core-model::model": 0.25,
    "recant-workloads::workloads": 0.25,
}


def infer_tier(libtest_args: list[str]) -> str:
    if "--ignored" in libtest_args:
        if any(a == "tier2_" or "tier2_" in a for a in libtest_args):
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
