use crate::Unit::{self, *};

pub(super) const ENTRIES: &[(&str, &[(Unit, u64)])] = &[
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
    (
        "tier2_a_block_count_is_its_texts_extent",
        &[(Parse, 470_000)],
    ),
    (
        "tier2_a_block_whose_own_label_becomes_far_is_emitted_again",
        &[(Parse, 1_400_000), (Compile, 210_000)],
    ),
    (
        "tier2_a_block_with_one_of_its_reads_changed_is_emitted_again",
        &[(Parse, 1_400_000), (Compile, 210_000)],
    ),
    (
        "tier2_a_link_that_moves_out_is_refused",
        &[(Interp, 2_100), (Lift, 8_100)],
    ),
    (
        "tier2_a_module_that_is_not_well_formed_is_refused",
        &[(Lift, 8_100)],
    ),
    (
        "tier2_a_pairs_ends_are_found_again_in_a_grown_block",
        &[(Parse, 1_900_000), (Compile, 330_000)],
    ),
    (
        "tier2_a_procedure_longer_than_the_link_field_is_too_far",
        &[(Parse, 820_000), (Compile, 82_000)],
    ),
    ("tier2_a_program_that_does_not_compile", &[]),
    (
        "tier2_a_second_instruction_after_an_attachment_is_refused",
        &[(Lift, 34)],
    ),
    (
        "tier2_accepted_generated_programs_never_stop_parked",
        &[(Interp, 66_000), (Parse, 2_200_000)],
    ),
    (
        "tier2_all_copies_of_adler32_update_and_checksum_lift_and_run",
        &[
            (Emu, 8_000_000),
            (Interp, 510_000),
            (Compile, 8_900_000),
            (Lift, 3_100),
        ],
    ),
    (
        "tier2_bank_holds_lock_over_the_gcd_trace_only_with_ballast",
        &[
            (Emu, 3_900),
            (Interp, 360),
            (Compile, 51_000),
            (Lift, 1_200),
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
            (Query, 9_000_000),
            (Parse, 15_000),
            (Compile, 55_000),
            (Lift, 2_100),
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
        &[(Parse, 20_000), (Lift, 5_800)],
    ),
    (
        "tier2_lift_simulation_queries_are_built_and_the_same_on_every_build",
        &[(Query, 6_100_000), (Lift, 2_100)],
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
            (Emu, 6_900_000),
            (Query, 2_600_000),
            (Parse, 15_000),
            (Compile, 61_000),
            (Lift, 2_100),
        ],
    ),
    (
        "tier2_pointer_iterator_slices_read_and_refuse_near_misses_by_name",
        &[(Query, 130_000_000), (Lift, 3_300)],
    ),
    (
        "tier2_simulation_queries_are_built_and_the_same_on_every_build",
        &[
            (Query, 41_000_000),
            (Parse, 44_000),
            (Compile, 61_000),
            (Lift, 6_100),
        ],
    ),
    (
        "tier2_the_block_window_ends_steady_because_its_sources_run_one_wave_past_it",
        &[],
    ),
    (
        "tier2_a_change_of_the_far_labels_is_recounted_locally",
        &[(Parse, 900_000), (Compile, 530_000)],
    ),
    (
        "tier2_a_change_with_far_labels_is_recounted_locally",
        &[(Parse, 910_000), (Compile, 290_000)],
    ),
    (
        "tier2_a_far_label_that_pushes_another_pair_out_is_counted_as_compiled",
        &[(Parse, 460_000), (Compile, 210_000)],
    ),
    (
        "tier2_a_recount_takes_the_far_cascade_to_its_fixpoint",
        &[(Parse, 460_000), (Compile, 330_000)],
    ),
    (
        "tier2_at_most_max_vars_compile",
        &[(Emu, 45), (Interp, 7), (Parse, 550_000), (Compile, 23)],
    ),
    (
        "tier2_far_labels_beside_a_stub_run_and_assert_as_r_mir",
        &[
            (Emu, 170_000),
            (Interp, 130_000),
            (Parse, 410_000),
            (Compile, 42_000),
        ],
    ),
    (
        "tier2_generated_programs_with_spilled_variables_agree_with_r_mir",
        &[
            (Emu, 88_000),
            (Interp, 15_000),
            (Parse, 140_000),
            (Compile, 140_000),
        ],
    ),
    ("tier2_one_wave_more_ends_the_window_steady_at_10_mhz", &[]),
    (
        "tier2_the_code_window_holds_two_driven_inputs_off_at_10_mhz",
        &[],
    ),
    ("tier2_unsettled_summaries_are_refused", &[(Parse, 560_000)]),
    (
        "tier2_each_case_that_may_change_the_rest_takes_the_whole_compile",
        &[(Parse, 460_000), (Compile, 250_000)],
    ),
    ("tier2_usage_errors_say_one_line", &[]),
    (
        "tier2_the_default_target_lifts_per_crate",
        &[(Lift, 24_000)],
    ),
    ("tier2_the_host_lifts_per_crate", &[(Lift, 26_000)]),
    (
        "tier2_json_schema_every_example",
        &[(Emu, 1_400), (Interp, 280), (Parse, 15_000), (Compile, 920)],
    ),
    (
        "tier2_every_run_line_holds_with_opt_on_both_engines_forward_and_backward",
        &[],
    ),
    (
        "tier2_lift_queries_are_the_same_on_every_build",
        &[(Query, 5_500_000), (Lift, 2_000)],
    ),
];
