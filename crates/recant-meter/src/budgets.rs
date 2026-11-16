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

use crate::Unit;

/// Each heavy test's budget, by test function name.
pub const BUDGETS: &[(&str, &[(Unit, u64)])] = &[
    // Tier 1
    (
        "its_certificates_build",
        &[
            (Unit::Query, 53_000_000),
            (Unit::Parse, 6_900),
            (Unit::Compile, 110),
        ],
    ),
    (
        "every_shift_as_one_expression_agrees_with_the_reference",
        &[(Unit::Sweep, 25_000)],
    ),
    (
        "every_division_by_a_constant_agrees_with_the_reference",
        &[(Unit::Sweep, 6_600_000)],
    ),
    (
        "every_algorithm_lifts_or_is_refused_as_the_table_states",
        &[(Unit::Compile, 620_000), (Unit::Lift, 3_500)],
    ),
    (
        "scmp_and_ctpop_agree_on_the_three_engines_on_edge_words",
        &[
            (Unit::Emu, 25_000),
            (Unit::Interp, 580),
            (Unit::Compile, 620_000),
            (Unit::Lift, 3_800),
        ],
    ),
    (
        "gcd_agrees_on_the_three_engines_on_edge_pairs",
        &[
            (Unit::Emu, 210_000),
            (Unit::Interp, 12_000),
            (Unit::Compile, 620_000),
            (Unit::Lift, 3_500),
        ],
    ),
    (
        "isqrt_newton_states_its_levels_and_its_facts_are_built",
        &[
            (Unit::Query, 270_000),
            (Unit::Compile, 620_000),
            (Unit::Lift, 4_200),
        ],
    ),
    (
        "gcd_euclid_states_its_levels_and_its_facts_are_built",
        &[
            (Unit::Query, 130_000),
            (Unit::Compile, 620_000),
            (Unit::Lift, 4_200),
        ],
    ),
    (
        "the_newton_loop_is_unrolled_five_times_and_its_bound_is_in_pieces",
        &[
            (Unit::Query, 1_100_000),
            (Unit::Compile, 620_000),
            (Unit::Lift, 3_900),
        ],
    ),
    (
        "a_shift_loop_inside_an_unrolled_loop_matches_native",
        &[
            (Unit::Emu, 240_000),
            (Unit::Interp, 24_000),
            (Unit::Compile, 3_200),
            (Unit::Lift, 100),
        ],
    ),
    (
        "the_bound_reads_each_shift_loop_as_its_summary",
        &[(Unit::Query, 210_000), (Unit::Lift, 4_300)],
    ),
    (
        "vectors_on_the_three_engines",
        &[
            (Unit::Emu, 2_400_000),
            (Unit::Interp, 150_000),
            (Unit::Compile, 620_000),
            (Unit::Lift, 3_800),
        ],
    ),
    // Tier 2
    (
        "tier2_pisa_worst_cases_cover_the_core_on_every_example_run",
        &[
            (Unit::Parse, 27_000),
            (Unit::Compile, 3_100),
            (Unit::Core, 3_500_000),
        ],
    ),
    (
        "tier2_every_restoring_division_agrees_with_the_reference_and_undoes",
        &[(Unit::Sweep, 15_000_000)],
    ),
    (
        "tier2_every_lifted_loop_passes_the_structural_check",
        &[
            (Unit::Query, 49_000_000),
            (Unit::Compile, 620_000),
            (Unit::Lift, 11_000),
        ],
    ),
    (
        "tier2_near_misses_of_reads_and_back_edges_are_refused",
        &[
            (Unit::Query, 9_100_000),
            (Unit::Compile, 620_000),
            (Unit::Lift, 11_000),
        ],
    ),
    (
        "tier2_near_misses_of_freshness_joins_and_stops_are_refused",
        &[
            (Unit::Query, 1_500_000),
            (Unit::Compile, 620_000),
            (Unit::Lift, 11_000),
        ],
    ),
    (
        "tier2_near_misses_of_guarded_rotations_are_refused",
        &[
            (Unit::Query, 1_200_000),
            (Unit::Compile, 620_000),
            (Unit::Lift, 8_400),
        ],
    ),
    (
        "tier2_near_misses_of_nested_loops_are_refused",
        &[
            (Unit::Query, 1_100_000),
            (Unit::Compile, 620_000),
            (Unit::Lift, 11_000),
        ],
    ),
    (
        "tier2_near_misses_of_in_place_loops_are_refused",
        &[
            (Unit::Query, 77_000),
            (Unit::Compile, 620_000),
            (Unit::Lift, 11_000),
        ],
    ),
    (
        "tier2_near_misses_of_the_stated_relation_are_refused",
        &[
            (Unit::Query, 8_500_000),
            (Unit::Compile, 620_000),
            (Unit::Lift, 11_000),
        ],
    ),
    (
        "tier2_near_misses_of_unrolled_loops_are_refused",
        &[
            (Unit::Query, 3_200_000),
            (Unit::Compile, 620_000),
            (Unit::Lift, 11_000),
        ],
    ),
    (
        "tier2_a_rule_with_the_wrong_precondition_is_refused",
        &[(Unit::Compile, 620_000), (Unit::Lift, 5_000)],
    ),
    (
        "tier2_every_loop_free_lifted_function_passes_the_structural_check",
        &[
            (Unit::Query, 7_400_000),
            (Unit::Compile, 620_000),
            (Unit::Lift, 5_000),
        ],
    ),
    (
        "tier2_near_misses_of_the_lift_are_refused",
        &[
            (Unit::Query, 17_000_000),
            (Unit::Compile, 4_900_000),
            (Unit::Lift, 40_000),
        ],
    ),
    (
        "tier2_a_false_assertion_in_a_far_form_stops_on_the_condition_register",
        &[
            (Unit::Emu, 82_000),
            (Unit::Interp, 82_000),
            (Unit::Parse, 820_000),
            (Unit::Compile, 83_000),
        ],
    ),
    (
        "tier2_a_far_label_can_push_another_pair_out_of_reach",
        &[
            (Unit::Emu, 83_000),
            (Unit::Interp, 41_000),
            (Unit::Parse, 820_000),
            (Unit::Compile, 83_000),
        ],
    ),
    (
        "tier2_generated_programs_agree_with_r_mir",
        &[
            (Unit::Emu, 410_000),
            (Unit::Interp, 34_000),
            (Unit::Parse, 300_000),
            (Unit::Compile, 510_000),
        ],
    ),
    ("tier2_long_flat_body", &[(Unit::Parse, 1_100_000)]),
    (
        "tier2_suite_certificate_queries_are_built_and_the_same_on_every_build",
        &[
            (Unit::Query, 440_000_000),
            (Unit::Compile, 620_000),
            (Unit::Lift, 3_800),
        ],
    ),
    (
        "tier2_the_link_offset_field_is_used_to_its_exact_limit",
        &[
            (Unit::Emu, 170_000),
            (Unit::Parse, 820_000),
            (Unit::Compile, 82_000),
        ],
    ),
    (
        "tier2_the_pass_on_every_real_program",
        &[
            (Unit::Interp, 5_500_000),
            (Unit::Parse, 15_000),
            (Unit::Compile, 11_000_000),
            (Unit::Lift, 2_000),
        ],
    ),
    (
        "tier2_wrong_or_costlier_operands_are_refused",
        &[
            (Unit::Interp, 5_700_000),
            (Unit::Parse, 15_000),
            (Unit::Compile, 53_000_000),
            (Unit::Lift, 2_000),
        ],
    ),
    (
        "tier2_every_line_mutant_is_refused_by_both_gates_or_read_alike",
        &[(Unit::Lift, 26_000)],
    ),
    (
        "tier2_long_calls_and_a_real_far_jump_run_and_match",
        &[
            (Unit::Emu, 300_000),
            (Unit::Interp, 150_000),
            (Unit::Parse, 670_000),
            (Unit::Compile, 96_000),
        ],
    ),
    (
        "tier2_near_misses_of_long_calls_are_refused",
        &[(Unit::Parse, 260_000), (Unit::Compile, 51_000)],
    ),
    (
        "tier2_a_wrong_far_branch_offset_is_caught",
        &[
            (Unit::Emu, 14_000_000),
            (Unit::Interp, 330_000),
            (Unit::Parse, 2_100_000),
            (Unit::Compile, 210_000),
        ],
    ),
    (
        "tier2_each_conditional_pair_is_near_at_its_limit_and_far_past_it",
        &[
            (Unit::Emu, 1_200_000),
            (Unit::Interp, 580_000),
            (Unit::Parse, 3_300_000),
            (Unit::Compile, 330_000),
        ],
    ),
    (
        "tier2_every_accepted_algorithm_agrees_on_the_sweep",
        &[
            (Unit::Emu, 200_000_000),
            (Unit::Interp, 17_000_000),
            (Unit::Compile, 620_000),
            (Unit::Lift, 3_800),
        ],
    ),
    (
        "tier2_gnu_gzip_decodes_deflater_output",
        &[(Unit::Deflate, 1_100_000), (Unit::Extern, 1_700_000)],
    ),
    ("tier2_mutated_examples", &[(Unit::Parse, 1_300_000)]),
    (
        "tier2_the_cost_by_procedure_is_the_whole_compiles_on_the_real_programs",
        &[
            (Unit::Interp, 5_600_000),
            (Unit::Egraph, 420_000),
            (Unit::Parse, 15_000),
            (Unit::Compile, 82_000_000),
            (Unit::Lift, 2_000),
        ],
    ),
    (
        "tier2_optimized_programs_run_as_the_originals",
        &[
            (Unit::Emu, 150_000_000),
            (Unit::Interp, 12_000_000),
            (Unit::Egraph, 840_000),
            (Unit::Parse, 44_000),
            (Unit::Compile, 34_000_000),
            (Unit::Lift, 6_000),
        ],
    ),
    (
        "tier2_the_egraph_pass_on_every_real_program",
        &[
            (Unit::Interp, 12_000_000),
            (Unit::Egraph, 970_000),
            (Unit::Parse, 15_000),
            (Unit::Compile, 35_000_000),
            (Unit::Lift, 2_000),
        ],
    ),
    (
        "tier2_the_largest_programs_backend_back_queries_are_the_same_on_every_build",
        &[
            (Unit::Query, 390_000_000),
            (Unit::Compile, 620_000),
            (Unit::Lift, 3_800),
        ],
    ),
    (
        "tier2_the_largest_programs_backend_queries_are_the_same_on_every_build",
        &[
            (Unit::Query, 360_000_000),
            (Unit::Compile, 620_000),
            (Unit::Lift, 3_800),
        ],
    ),
    (
        "tier2_far_forms_match_and_compose",
        &[(Unit::Parse, 990_000), (Unit::Compile, 130_000)],
    ),
    (
        "tier2_near_misses_of_the_far_flows_are_refused",
        &[
            (Unit::Parse, 1_000_000),
            (Unit::Compile, 160_000),
            (Unit::Lift, 2_000),
        ],
    ),
    (
        "tier2_nested_loops_match_native",
        &[
            (Unit::Emu, 88_000),
            (Unit::Interp, 93_000),
            (Unit::Compile, 14_000),
            (Unit::Lift, 450),
        ],
    ),
    (
        "tier2_unrolled_loops_match_native",
        &[(Unit::Interp, 340_000), (Unit::Lift, 3_800)],
    ),
    (
        "tier2_lifted_kernels_run_equal_there_and_back",
        &[
            (Unit::Emu, 520_000),
            (Unit::Compile, 30_000),
            (Unit::Lift, 610),
            (Unit::Core, 710_000),
        ],
    ),
    (
        "tier2_crc32_optimized_on_core_against_baseline_a",
        &[
            (Unit::Emu, 95_000),
            (Unit::Interp, 3_200_000),
            (Unit::Egraph, 260),
            (Unit::Compile, 89_000),
            (Unit::Lift, 210),
            (Unit::Core, 400_000),
        ],
    ),
    (
        "tier2_chacha20_on_core_against_baseline_a",
        &[
            (Unit::Emu, 140_000),
            (Unit::Parse, 4_400),
            (Unit::Compile, 20_000),
            (Unit::Lift, 1_100),
            (Unit::Core, 340_000),
        ],
    ),
    (
        "tier2_dual_issue_energy_against_baseline_a",
        &[
            (Unit::Emu, 310_000),
            (Unit::Interp, 2_800_000),
            (Unit::Egraph, 130),
            (Unit::Parse, 12_000),
            (Unit::Compile, 50_000),
            (Unit::Lift, 1_600),
            (Unit::Core, 770_000),
        ],
    ),
    (
        "tier2_crc32_table_block_on_core_against_baseline_a",
        &[
            (Unit::Emu, 6_100),
            (Unit::Compile, 1_200),
            (Unit::Lift, 52),
            (Unit::Core, 26_000),
        ],
    ),
    (
        "tier2_crc32_table_on_core_against_baseline_a",
        &[
            (Unit::Emu, 8_100),
            (Unit::Parse, 2_300),
            (Unit::Compile, 110),
            (Unit::Core, 33_000),
        ],
    ),
    (
        "tier2_crc32_table_rom_on_core_against_baseline_a",
        &[
            (Unit::Emu, 17_000),
            (Unit::Parse, 2_300),
            (Unit::Compile, 110),
            (Unit::Core, 66_000),
        ],
    ),
    (
        "tier2_crc32_workload_energy_against_baseline_a",
        &[
            (Unit::Emu, 310_000),
            (Unit::Compile, 1_500),
            (Unit::Lift, 70),
            (Unit::Core, 1_100_000),
        ],
    ),
    (
        "tier2_placed_and_routes_in_two_rows",
        &[(Unit::Route, 11_000_000)],
    ),
    (
        "tier2_placed_or_routes_in_two_rows",
        &[(Unit::Route, 7_300_000)],
    ),
    (
        "tier2_placed_latch_routes_in_four_rows",
        &[(Unit::Route, 68_000_000)],
    ),
    (
        "tier2_pisa_worst_cases_cover_the_core_on_every_lifted_program",
        &[
            (Unit::Compile, 640_000),
            (Unit::Lift, 5_200),
            (Unit::Core, 20_000_000),
        ],
    ),
    (
        "tier2_worst_cases_cover_seeded_runs_of_every_lifted_program",
        &[(Unit::Interp, 410_000), (Unit::Lift, 5_200)],
    ),
    (
        "tier2_a_block_count_is_its_texts_extent",
        &[(Unit::Parse, 470_000)],
    ),
    (
        "tier2_a_block_whose_own_label_becomes_far_is_emitted_again",
        &[(Unit::Parse, 1_400_000), (Unit::Compile, 210_000)],
    ),
    (
        "tier2_a_block_with_one_of_its_reads_changed_is_emitted_again",
        &[(Unit::Parse, 1_400_000), (Unit::Compile, 210_000)],
    ),
    (
        "tier2_a_link_that_moves_out_is_refused",
        &[(Unit::Interp, 2_100), (Unit::Lift, 8_100)],
    ),
    (
        "tier2_a_module_that_is_not_well_formed_is_refused",
        &[(Unit::Lift, 8_100)],
    ),
    (
        "tier2_a_pairs_ends_are_found_again_in_a_grown_block",
        &[(Unit::Parse, 1_900_000), (Unit::Compile, 330_000)],
    ),
    (
        "tier2_a_procedure_longer_than_the_link_field_is_too_far",
        &[(Unit::Parse, 820_000), (Unit::Compile, 82_000)],
    ),
    ("tier2_a_program_that_does_not_compile", &[]),
    (
        "tier2_a_second_instruction_after_an_attachment_is_refused",
        &[(Unit::Lift, 34)],
    ),
    (
        "tier2_accepted_generated_programs_never_stop_parked",
        &[(Unit::Interp, 66_000), (Unit::Parse, 2_200_000)],
    ),
    (
        "tier2_all_copies_of_adler32_update_and_checksum_lift_and_run",
        &[
            (Unit::Emu, 8_000_000),
            (Unit::Interp, 510_000),
            (Unit::Compile, 8_900_000),
            (Unit::Lift, 3_100),
        ],
    ),
    (
        "tier2_bank_holds_lock_over_the_gcd_trace_only_with_ballast",
        &[
            (Unit::Emu, 3_900),
            (Unit::Interp, 360),
            (Unit::Compile, 51_000),
            (Unit::Lift, 1_200),
        ],
    ),
    ("tier2_constant_load_holds_lock_and_balances", &[]),
    (
        "tier2_every_error_wave_of_the_margins_and_the_evens_is_periodic_too",
        &[],
    ),
    (
        "tier2_every_program_slice_1_accepts_is_compiled_and_encoded",
        &[
            (Unit::Query, 9_000_000),
            (Unit::Parse, 15_000),
            (Unit::Compile, 55_000),
            (Unit::Lift, 2_100),
        ],
    ),
    ("tier2_every_real_line_changed_by_a_token_is_refused", &[]),
    (
        "tier2_every_real_line_changed_by_a_token_is_refused_by_the_checker",
        &[],
    ),
    ("tier2_front_decks_are_the_measured_ones", &[]),
    (
        "tier2_gcd_joint_plan_heaviest_and_passes_match_worst",
        &[(Unit::Parse, 20_000), (Unit::Lift, 5_800)],
    ),
    (
        "tier2_lift_simulation_queries_are_built_and_the_same_on_every_build",
        &[(Unit::Query, 6_100_000), (Unit::Lift, 2_100)],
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
        &[
            (Unit::Emu, 6_900_000),
            (Unit::Query, 2_600_000),
            (Unit::Parse, 15_000),
            (Unit::Compile, 61_000),
            (Unit::Lift, 2_100),
        ],
    ),
    (
        "tier2_pointer_iterator_slices_read_and_refuse_near_misses_by_name",
        &[(Unit::Query, 130_000_000), (Unit::Lift, 3_300)],
    ),
    (
        "tier2_simulation_queries_are_built_and_the_same_on_every_build",
        &[
            (Unit::Query, 41_000_000),
            (Unit::Parse, 44_000),
            (Unit::Compile, 61_000),
            (Unit::Lift, 6_100),
        ],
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
            (Unit::Emu, 4_600_000),
            (Unit::Interp, 15_000_000),
            (Unit::Query, 730_000_000),
            (Unit::Parse, 4_900_000),
            (Unit::Compile, 110_000_000),
            (Unit::Lift, 220_000),
            (Unit::Core, 4_400_000),
            (Unit::Sweep, 28_000_000),
        ],
    ),
    (
        2,
        &[
            (Unit::Emu, 460_000_000),
            (Unit::Interp, 69_000_000),
            (Unit::Query, 1_900_000_000),
            (Unit::Egraph, 2_800_000),
            (Unit::Parse, 28_000_000),
            (Unit::Compile, 310_000_000),
            (Unit::Lift, 320_000),
            (Unit::Deflate, 1_400_000),
            (Unit::Extern, 2_200_000),
            (Unit::Core, 30_000_000),
            (Unit::Route, 110_000_000),
            (Unit::Sweep, 19_000_000),
        ],
    ),
];
