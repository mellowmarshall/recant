use crate::Unit::{self, *};

pub(super) const ENTRIES: &[(&str, &[(Unit, u64)])] = &[
    (
        "tier2_every_division_by_a_constant_agrees_with_the_reference",
        &[(Sweep, 6_600_000)],
    ),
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
];
