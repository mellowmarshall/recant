//! The work budgets of the heavy tests and the work limits of the tiers
//! (scripts/ship/tiers.md, #173), each stated once, here. The units are
//! [`Unit`]s, counted by the engines themselves: the same on every host.
//!
//! **Calibration (2026-11-05).** A budget is its test's spend times 1.25,
//! rounded up to two significant digits: room for 25% more work, while
//! twice the work fails. A test fails when it spends more than its budget
//! in any unit, or less than half of it (so a meter that stops counting
//! fails too); a unit it does not list has the budget 0. A tier's limit is
//! the sum of its tests' budgets times 1.25, rounded up the same way; a
//! unit a tier does not list has the limit 0. A test's tier is not written
//! here: the tier check reads it from the test's ignore reason
//! (`crates/recant-cli/tests/cli/budgets.rs`).
//!
//! The Tier 1 tests budgeted (the heavy ones) are those that took 2.5 s
//! or more on the reference host, with their work in the test's process
//! (not `usage::a_program_that_does_not_compile`, whose work is in the
//! `recant` binary). To raise a budget or a limit is to say why, in the PR.
//!
//! A value built once and shared (`crate::Once`) is charged in full to
//! each test that reads it, so the tier sums count it once per reader:
//! more than the tier's real work, never less.

use crate::Unit::{self, *};

/// Each heavy test's budget, by test function name.
pub const BUDGETS: &[(&str, &[(Unit, u64)])] = &[
    // Tier 1
    (
        "its_certificates_build",
        &[(Query, 53_000_000), (Parse, 6_900), (Compile, 110)],
    ),
    (
        "every_shift_as_one_expression_agrees_with_the_reference",
        &[(Sweep, 25_000)],
    ),
    (
        "every_division_by_a_constant_agrees_with_the_reference",
        &[(Sweep, 6_600_000)],
    ),
    (
        "every_algorithm_lifts_or_is_refused_as_the_table_states",
        &[(Compile, 620_000), (Lift, 3_500)],
    ),
    (
        "scmp_and_ctpop_agree_on_the_three_engines_on_edge_words",
        &[
            (Emu, 25_000),
            (Interp, 580),
            (Compile, 620_000),
            (Lift, 3_800),
        ],
    ),
    (
        "gcd_agrees_on_the_three_engines_on_edge_pairs",
        &[
            (Emu, 210_000),
            (Interp, 12_000),
            (Compile, 620_000),
            (Lift, 3_500),
        ],
    ),
    (
        "isqrt_newton_states_its_levels_and_its_facts_are_built",
        &[(Query, 270_000), (Compile, 620_000), (Lift, 4_200)],
    ),
    (
        "gcd_euclid_states_its_levels_and_its_facts_are_built",
        &[(Query, 130_000), (Compile, 620_000), (Lift, 4_200)],
    ),
    (
        "the_newton_loop_is_unrolled_five_times_and_its_bound_is_in_pieces",
        &[(Query, 1_100_000), (Compile, 620_000), (Lift, 3_900)],
    ),
    (
        "a_shift_loop_inside_an_unrolled_loop_matches_native",
        &[
            (Emu, 240_000),
            (Interp, 24_000),
            (Compile, 3_200),
            (Lift, 100),
        ],
    ),
    (
        "the_bound_reads_each_shift_loop_as_its_summary",
        &[(Query, 210_000), (Lift, 4_300)],
    ),
    (
        "vectors_on_the_three_engines",
        &[
            (Emu, 2_400_000),
            (Interp, 150_000),
            (Compile, 620_000),
            (Lift, 3_800),
        ],
    ),
    // Tier 2
    (
        "tier2_pisa_worst_cases_cover_the_core_on_every_example_run",
        &[(Parse, 27_000), (Compile, 3_100), (Core, 3_500_000)],
    ),
    (
        "tier2_every_restoring_division_agrees_with_the_reference_and_undoes",
        &[(Sweep, 15_000_000)],
    ),
    (
        "tier2_every_lifted_loop_passes_the_structural_check",
        &[(Query, 49_000_000), (Compile, 620_000), (Lift, 11_000)],
    ),
    (
        "tier2_near_misses_of_reads_and_back_edges_are_refused",
        &[(Query, 9_100_000), (Compile, 620_000), (Lift, 11_000)],
    ),
    (
        "tier2_near_misses_of_freshness_joins_and_stops_are_refused",
        &[(Query, 1_500_000), (Compile, 620_000), (Lift, 11_000)],
    ),
    (
        "tier2_near_misses_of_guarded_rotations_are_refused",
        &[(Query, 1_200_000), (Compile, 620_000), (Lift, 8_400)],
    ),
    (
        "tier2_near_misses_of_nested_loops_are_refused",
        &[(Query, 1_100_000), (Compile, 620_000), (Lift, 11_000)],
    ),
    (
        "tier2_near_misses_of_in_place_loops_are_refused",
        &[(Query, 77_000), (Compile, 620_000), (Lift, 11_000)],
    ),
    (
        "tier2_near_misses_of_the_stated_relation_are_refused",
        &[(Query, 8_500_000), (Compile, 620_000), (Lift, 11_000)],
    ),
    (
        "tier2_near_misses_of_unrolled_loops_are_refused",
        &[(Query, 3_200_000), (Compile, 620_000), (Lift, 11_000)],
    ),
    (
        "tier2_a_rule_with_the_wrong_precondition_is_refused",
        &[(Compile, 620_000), (Lift, 5_000)],
    ),
    (
        "tier2_every_loop_free_lifted_function_passes_the_structural_check",
        &[(Query, 7_400_000), (Compile, 620_000), (Lift, 5_000)],
    ),
    (
        "tier2_near_misses_of_the_lift_are_refused",
        &[(Query, 17_000_000), (Compile, 4_900_000), (Lift, 40_000)],
    ),
    (
        "tier2_a_false_assertion_in_a_far_form_stops_on_the_condition_register",
        &[
            (Emu, 82_000),
            (Interp, 82_000),
            (Parse, 820_000),
            (Compile, 83_000),
        ],
    ),
    (
        "tier2_a_far_label_can_push_another_pair_out_of_reach",
        &[
            (Emu, 83_000),
            (Interp, 41_000),
            (Parse, 820_000),
            (Compile, 83_000),
        ],
    ),
    (
        "tier2_generated_programs_agree_with_r_mir",
        &[
            (Emu, 410_000),
            (Interp, 34_000),
            (Parse, 300_000),
            (Compile, 510_000),
        ],
    ),
    ("tier2_long_flat_body", &[(Parse, 1_100_000)]),
    (
        "tier2_suite_certificate_queries_are_built_and_the_same_on_every_build",
        &[(Query, 440_000_000), (Compile, 620_000), (Lift, 3_800)],
    ),
    (
        "tier2_the_link_offset_field_is_used_to_its_exact_limit",
        &[(Emu, 170_000), (Parse, 820_000), (Compile, 82_000)],
    ),
    (
        "tier2_the_pass_on_every_real_program",
        &[
            (Interp, 5_500_000),
            (Parse, 15_000),
            (Compile, 11_000_000),
            (Lift, 2_000),
        ],
    ),
    (
        "tier2_wrong_or_costlier_operands_are_refused",
        &[
            (Interp, 5_700_000),
            (Parse, 15_000),
            (Compile, 53_000_000),
            (Lift, 2_000),
        ],
    ),
    (
        "tier2_every_line_mutant_is_refused_by_both_gates_or_read_alike",
        &[(Lift, 26_000)],
    ),
    (
        "tier2_long_calls_and_a_real_far_jump_run_and_match",
        &[
            (Emu, 300_000),
            (Interp, 150_000),
            (Parse, 670_000),
            (Compile, 96_000),
        ],
    ),
    (
        "tier2_near_misses_of_long_calls_are_refused",
        &[(Parse, 260_000), (Compile, 51_000)],
    ),
    (
        "tier2_a_wrong_far_branch_offset_is_caught",
        &[
            (Emu, 14_000_000),
            (Interp, 330_000),
            (Parse, 2_100_000),
            (Compile, 210_000),
        ],
    ),
    (
        "tier2_each_conditional_pair_is_near_at_its_limit_and_far_past_it",
        &[
            (Emu, 1_200_000),
            (Interp, 580_000),
            (Parse, 3_300_000),
            (Compile, 330_000),
        ],
    ),
    (
        "tier2_every_accepted_algorithm_agrees_on_the_sweep",
        &[
            (Emu, 200_000_000),
            (Interp, 17_000_000),
            (Compile, 620_000),
            (Lift, 3_800),
        ],
    ),
    (
        "tier2_gnu_gzip_decodes_deflater_output",
        &[(Deflate, 1_100_000), (Extern, 1_700_000)],
    ),
    ("tier2_mutated_examples", &[(Parse, 1_300_000)]),
    (
        "tier2_the_cost_by_procedure_is_the_whole_compiles_on_the_real_programs",
        &[
            (Interp, 5_600_000),
            (Egraph, 420_000),
            (Parse, 15_000),
            (Compile, 82_000_000),
            (Lift, 2_000),
        ],
    ),
    (
        "tier2_optimized_programs_run_as_the_originals",
        &[
            (Emu, 150_000_000),
            (Interp, 12_000_000),
            (Egraph, 840_000),
            (Parse, 44_000),
            (Compile, 34_000_000),
            (Lift, 6_000),
        ],
    ),
    (
        "tier2_the_egraph_pass_on_every_real_program",
        &[
            (Interp, 12_000_000),
            (Egraph, 970_000),
            (Parse, 15_000),
            (Compile, 35_000_000),
            (Lift, 2_000),
        ],
    ),
    (
        "tier2_the_largest_programs_backend_back_queries_are_the_same_on_every_build",
        &[(Query, 390_000_000), (Compile, 620_000), (Lift, 3_800)],
    ),
    (
        "tier2_the_largest_programs_backend_queries_are_the_same_on_every_build",
        &[(Query, 360_000_000), (Compile, 620_000), (Lift, 3_800)],
    ),
    (
        "tier2_far_forms_match_and_compose",
        &[(Parse, 990_000), (Compile, 130_000)],
    ),
    (
        "tier2_near_misses_of_the_far_flows_are_refused",
        &[(Parse, 1_000_000), (Compile, 160_000), (Lift, 2_000)],
    ),
    (
        "tier2_nested_loops_match_native",
        &[
            (Emu, 88_000),
            (Interp, 93_000),
            (Compile, 14_000),
            (Lift, 450),
        ],
    ),
    (
        "tier2_unrolled_loops_match_native",
        &[(Interp, 340_000), (Lift, 3_800)],
    ),
    (
        "tier2_lifted_kernels_run_equal_there_and_back",
        &[
            (Emu, 520_000),
            (Compile, 30_000),
            (Lift, 610),
            (Core, 710_000),
        ],
    ),
    (
        "tier2_crc32_optimized_on_core_against_baseline_a",
        &[
            (Emu, 95_000),
            (Interp, 3_200_000),
            (Egraph, 260),
            (Compile, 89_000),
            (Lift, 210),
            (Core, 400_000),
        ],
    ),
    (
        "tier2_chacha20_on_core_against_baseline_a",
        &[
            (Emu, 140_000),
            (Parse, 4_400),
            (Compile, 20_000),
            (Lift, 1_100),
            (Core, 340_000),
        ],
    ),
    (
        "tier2_dual_issue_energy_against_baseline_a",
        &[
            (Emu, 310_000),
            (Interp, 2_800_000),
            (Egraph, 130),
            (Parse, 12_000),
            (Compile, 50_000),
            (Lift, 1_600),
            (Core, 770_000),
        ],
    ),
    (
        "tier2_crc32_table_block_on_core_against_baseline_a",
        &[(Emu, 6_100), (Compile, 1_200), (Lift, 52), (Core, 26_000)],
    ),
    (
        "tier2_crc32_table_on_core_against_baseline_a",
        &[(Emu, 8_100), (Parse, 2_300), (Compile, 110), (Core, 33_000)],
    ),
    (
        "tier2_crc32_table_rom_on_core_against_baseline_a",
        &[
            (Emu, 17_000),
            (Parse, 2_300),
            (Compile, 110),
            (Core, 66_000),
        ],
    ),
    (
        "tier2_crc32_workload_energy_against_baseline_a",
        &[
            (Emu, 310_000),
            (Compile, 1_500),
            (Lift, 70),
            (Core, 1_100_000),
        ],
    ),
    (
        "tier2_placed_and_routes_in_two_rows",
        &[(Route, 11_000_000)],
    ),
    ("tier2_placed_or_routes_in_two_rows", &[(Route, 7_300_000)]),
    (
        "tier2_placed_latch_routes_in_four_rows",
        &[(Route, 68_000_000)],
    ),
    (
        "tier2_pisa_worst_cases_cover_the_core_on_every_lifted_program",
        &[(Compile, 640_000), (Lift, 5_200), (Core, 20_000_000)],
    ),
    (
        "tier2_worst_cases_cover_seeded_runs_of_every_lifted_program",
        &[(Interp, 410_000), (Lift, 5_200)],
    ),
    ("tier2_a_block_count_is_its_texts_extent", &[]),
    (
        "tier2_a_block_whose_own_label_becomes_far_is_emitted_again",
        &[],
    ),
    (
        "tier2_a_block_with_one_of_its_reads_changed_is_emitted_again",
        &[],
    ),
    ("tier2_a_link_that_moves_out_is_refused", &[]),
    ("tier2_a_module_that_is_not_well_formed_is_refused", &[]),
    ("tier2_a_pairs_ends_are_found_again_in_a_grown_block", &[]),
    (
        "tier2_a_procedure_longer_than_the_link_field_is_too_far",
        &[],
    ),
    ("tier2_a_program_that_does_not_compile", &[]),
    (
        "tier2_a_second_instruction_after_an_attachment_is_refused",
        &[],
    ),
    ("tier2_accepted_generated_programs_never_stop_parked", &[]),
    (
        "tier2_all_copies_of_adler32_update_and_checksum_lift_and_run",
        &[],
    ),
    (
        "tier2_bank_holds_lock_over_the_gcd_trace_only_with_ballast",
        &[],
    ),
    ("tier2_constant_load_holds_lock_and_balances", &[]),
    (
        "tier2_every_error_wave_of_the_margins_and_the_evens_is_periodic_too",
        &[],
    ),
    (
        "tier2_every_program_slice_1_accepts_is_compiled_and_encoded",
        &[],
    ),
    ("tier2_every_real_line_changed_by_a_token_is_refused", &[]),
    (
        "tier2_every_real_line_changed_by_a_token_is_refused_by_the_checker",
        &[],
    ),
    ("tier2_front_decks_are_the_measured_ones", &[]),
    ("tier2_gcd_joint_plan_heaviest_and_passes_match_worst", &[]),
    (
        "tier2_lift_simulation_queries_are_built_and_the_same_on_every_build",
        &[],
    ),
    (
        "tier2_near_misses_of_local_arrays_and_copies_are_refused",
        &[],
    ),
    (
        "tier2_near_misses_of_local_arrays_and_copies_are_refused_by_the_checker",
        &[],
    ),
    (
        "tier2_pisa_encoding_agrees_with_the_emulator_from_constant_machines",
        &[],
    ),
    (
        "tier2_pointer_iterator_slices_read_and_refuse_near_misses_by_name",
        &[],
    ),
    (
        "tier2_simulation_queries_are_built_and_the_same_on_every_build",
        &[],
    ),
    (
        "tier2_the_block_window_ends_steady_because_its_sources_run_one_wave_past_it",
        &[],
    ),
];

/// Each tier's limit on the sum of its tests' budgets.
pub const TIER_LIMITS: &[(u8, &[(Unit, u64)])] = &[
    (
        1,
        &[
            (Emu, 4_600_000),
            (Interp, 15_000_000),
            (Query, 730_000_000),
            (Parse, 4_900_000),
            (Compile, 110_000_000),
            (Lift, 220_000),
            (Core, 4_400_000),
            (Sweep, 28_000_000),
        ],
    ),
    (
        2,
        &[
            (Emu, 460_000_000),
            (Interp, 69_000_000),
            (Query, 830_000_000),
            (Egraph, 2_800_000),
            (Parse, 13_000_000),
            (Compile, 200_000_000),
            (Lift, 53_000),
            (Deflate, 1_400_000),
            (Extern, 2_200_000),
            (Core, 30_000_000),
            (Route, 110_000_000),
        ],
    ),
];
