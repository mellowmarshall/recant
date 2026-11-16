//! Work budgets for `recant-smt` tests.

use super::Entry;
use crate::Unit::*;

pub(super) const ENTRIES: &[Entry] = &[
    // Tier 1
    (
        "isqrt_newton_states_its_levels_and_its_facts_are_built",
        &[
            (Query, 270_000),
            (Compile, 620_000),
            (Lift, 4_200),
            (LiftIr, 5_300_000),
            (SmtIr, 5_300_000),
        ],
    ),
    (
        "gcd_euclid_states_its_levels_and_its_facts_are_built",
        &[
            (Query, 130_000),
            (Compile, 620_000),
            (Lift, 4_200),
            (LiftIr, 5_300_000),
            (SmtIr, 5_300_000),
        ],
    ),
    (
        "the_newton_loop_is_unrolled_five_times_and_its_bound_is_in_pieces",
        &[
            (Query, 1_100_000),
            (Compile, 620_000),
            (Lift, 3_900),
            (LiftIr, 5_300_000),
            (SmtIr, 5_300_000),
        ],
    ),
    (
        "the_bound_reads_each_shift_loop_as_its_summary",
        &[
            (Query, 210_000),
            (Lift, 4_300),
            (LiftIr, 510_000),
            (SmtIr, 440_000),
        ],
    ),
    // Tier 2
    (
        "tier2_every_lifted_loop_passes_the_structural_check",
        &[
            (Query, 49_000_000),
            (Compile, 620_000),
            (Lift, 11_000),
            (LiftIr, 77_000_000),
            (SmtIr, 7_400_000),
        ],
    ),
    (
        "tier2_near_misses_of_reads_and_back_edges_are_refused",
        &[
            (Query, 9_100_000),
            (Compile, 620_000),
            (Lift, 11_000),
            (LiftIr, 77_000_000),
            (SmtIr, 7_400_000),
        ],
    ),
    (
        "tier2_near_misses_of_freshness_joins_and_stops_are_refused",
        &[
            (Query, 1_500_000),
            (Compile, 620_000),
            (Lift, 11_000),
            (LiftIr, 77_000_000),
            (SmtIr, 7_400_000),
        ],
    ),
    (
        "tier2_near_misses_of_guarded_rotations_are_refused",
        &[
            (Query, 1_200_000),
            (Compile, 620_000),
            (Lift, 8_400),
            (LiftIr, 77_000_000),
            (SmtIr, 7_400_000),
        ],
    ),
    (
        "tier2_near_misses_of_nested_loops_are_refused",
        &[
            (Query, 1_100_000),
            (Compile, 620_000),
            (Lift, 11_000),
            (LiftIr, 77_000_000),
            (SmtIr, 7_400_000),
        ],
    ),
    (
        "tier2_near_misses_of_in_place_loops_are_refused",
        &[
            (Query, 77_000),
            (Compile, 620_000),
            (Lift, 11_000),
            (LiftIr, 77_000_000),
            (SmtIr, 7_400_000),
        ],
    ),
    (
        "tier2_near_misses_of_the_stated_relation_are_refused",
        &[
            (Query, 8_500_000),
            (Compile, 620_000),
            (Lift, 11_000),
            (LiftIr, 77_000_000),
            (SmtIr, 7_400_000),
        ],
    ),
    (
        "tier2_near_misses_of_unrolled_loops_are_refused",
        &[
            (Query, 3_200_000),
            (Compile, 620_000),
            (Lift, 11_000),
            (LiftIr, 77_000_000),
            (SmtIr, 7_400_000),
        ],
    ),
    (
        "tier2_a_rule_with_the_wrong_precondition_is_refused",
        &[
            (Compile, 620_000),
            (Lift, 5_000),
            (LiftIr, 77_000_000),
            (SmtIr, 19_000_000),
        ],
    ),
    (
        "tier2_every_loop_free_lifted_function_passes_the_structural_check",
        &[
            (Query, 7_400_000),
            (Compile, 620_000),
            (Lift, 5_000),
            (LiftIr, 77_000_000),
            (SmtIr, 19_000_000),
        ],
    ),
    (
        "tier2_near_misses_of_the_lift_are_refused",
        &[
            (Query, 17_000_000),
            (Compile, 4_900_000),
            (Lift, 40_000),
            (LiftIr, 610_000_000),
            (SmtIr, 150_000_000),
        ],
    ),
    (
        "tier2_suite_certificate_queries_are_built_and_the_same_on_every_build",
        &[
            (Query, 440_000_000),
            (Compile, 620_000),
            (Lift, 3_800),
            (LiftIr, 5_300_000),
            (SmtIr, 5_300_000),
        ],
    ),
    (
        "tier2_the_pass_on_every_real_program",
        &[
            (Interp, 5_500_000),
            (Parse, 15_000),
            (Compile, 11_000_000),
            (Lift, 2_000),
            (LiftIr, 71_000_000),
        ],
    ),
    (
        "tier2_wrong_or_costlier_operands_are_refused",
        &[
            (Interp, 5_700_000),
            (Parse, 15_000),
            (Compile, 53_000_000),
            (Lift, 2_000),
            (LiftIr, 71_000_000),
        ],
    ),
    (
        "tier2_every_line_mutant_is_refused_by_both_gates_or_read_alike",
        &[(Lift, 26_000), (LiftIr, 330_000_000), (SmtIr, 290_000_000)],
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
        "tier2_the_cost_by_procedure_is_the_whole_compiles_on_the_real_programs",
        &[
            (Interp, 5_600_000),
            (Egraph, 420_000),
            (Parse, 15_000),
            (Compile, 82_000_000),
            (Lift, 2_000),
            (LiftIr, 71_000_000),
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
            (LiftIr, 220_000_000),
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
            (LiftIr, 71_000_000),
        ],
    ),
    (
        "tier2_the_largest_programs_backend_back_queries_are_the_same_on_every_build",
        &[
            (Query, 390_000_000),
            (Compile, 620_000),
            (Lift, 3_800),
            (LiftIr, 5_300_000),
            (SmtIr, 5_300_000),
        ],
    ),
    (
        "tier2_the_largest_programs_backend_queries_are_the_same_on_every_build",
        &[
            (Query, 360_000_000),
            (Compile, 620_000),
            (Lift, 3_800),
            (LiftIr, 5_300_000),
            (SmtIr, 5_300_000),
        ],
    ),
    (
        "tier2_far_forms_match_and_compose",
        &[(Parse, 990_000), (Compile, 130_000)],
    ),
    (
        "tier2_near_misses_of_the_far_flows_are_refused",
        &[
            (Parse, 1_000_000),
            (Compile, 160_000),
            (Lift, 2_000),
            (LiftIr, 71_000_000),
        ],
    ),
    (
        "tier2_a_link_that_moves_out_is_refused",
        &[
            (Interp, 2_100),
            (Lift, 8_100),
            (LiftIr, 290_000_000),
            (SmtIr, 1_700_000),
        ],
    ),
    (
        "tier2_a_module_that_is_not_well_formed_is_refused",
        &[(Lift, 8_100), (LiftIr, 290_000_000), (SmtIr, 1_700_000)],
    ),
    (
        "tier2_every_program_slice_1_accepts_is_compiled_and_encoded",
        &[
            (Query, 9_000_000),
            (Parse, 15_000),
            (Compile, 55_000),
            (Lift, 2_100),
            (LiftIr, 71_000_000),
        ],
    ),
    (
        "tier2_every_real_line_changed_by_a_token_is_refused_by_the_checker",
        &[(SmtIr, 250_000_000)],
    ),
    (
        "tier2_lift_simulation_queries_are_built_and_the_same_on_every_build",
        &[
            (Query, 6_100_000),
            (Lift, 2_100),
            (LiftIr, 71_000_000),
            (SmtIr, 30_000_000),
        ],
    ),
    (
        "tier2_near_misses_of_local_arrays_and_copies_are_refused_by_the_checker",
        &[(SmtIr, 360_000_000)],
    ),
    (
        "tier2_pisa_encoding_agrees_with_the_emulator_from_constant_machines",
        &[
            (Emu, 6_900_000),
            (Query, 2_600_000),
            (Parse, 15_000),
            (Compile, 61_000),
            (Lift, 2_100),
            (LiftIr, 71_000_000),
        ],
    ),
    (
        "tier2_pointer_iterator_slices_read_and_refuse_near_misses_by_name",
        &[
            (Query, 180_000_000),
            (Lift, 3_300),
            (LiftIr, 2_200_000),
            (SmtIr, 2_200_000),
        ],
    ),
    (
        "tier2_simulation_queries_are_built_and_the_same_on_every_build",
        &[
            (Query, 41_000_000),
            (Parse, 44_000),
            (Compile, 61_000),
            (Lift, 6_100),
            (LiftIr, 220_000_000),
        ],
    ),
    (
        "tier2_lift_queries_are_the_same_on_every_build",
        &[
            (Query, 5_500_000),
            (Lift, 2_000),
            (LiftIr, 71_000_000),
            (SmtIr, 15_000_000),
        ],
    ),
    // the replays of the audit tier and of #551's solver tests against
    // certs.lock, with no solver (#556)
    (
        "tier2_audit_whole_function_backend_replays",
        &[
            (Query, 15_000_000),
            (Parse, 15_000),
            (Compile, 61_000),
            (Lift, 2_100),
            (LiftIr, 71_000_000),
        ],
    ),
    (
        "tier2_audit_suite_whole_function_backend_replays",
        &[
            (Query, 950_000),
            (Compile, 600_000),
            (Lift, 4_200),
            (LiftIr, 5_300_000),
            (SmtIr, 5_300_000),
        ],
    ),
    (
        "tier2_audit_whole_function_lift_replays",
        &[
            (Query, 11_000_000),
            (Compile, 600_000),
            (Lift, 6_200),
            (LiftIr, 77_000_000),
            (SmtIr, 20_000_000),
        ],
    ),
    (
        "tier2_audit_lift_sim_cross_check_replays",
        &[
            (Query, 270_000_000),
            (Compile, 600_000),
            (Lift, 11_000),
            (LiftIr, 77_000_000),
            (SmtIr, 21_000_000),
        ],
    ),
    (
        "tier2_audit_gaps_whole_run_backend_replays",
        &[
            (Query, 3_300_000),
            (Compile, 29_000),
            (Lift, 4_400),
            (LiftIr, 510_000),
            (SmtIr, 440_000),
        ],
    ),
    (
        "tier2_lift_sim_tops_in_place_loops_replay",
        &[
            (Query, 22_000_000),
            (Lift, 5_000),
            (LiftIr, 600_000),
            (SmtIr, 530_000),
        ],
    ),
    (
        "tier2_lift_sim_tops_gcd_near_miss_replays",
        &[
            (Query, 21_000_000),
            (Lift, 580),
            (LiftIr, 89_000),
            (SmtIr, 89_000),
        ],
    ),
    (
        "tier2_lift_sim_tops_shift_near_miss_replays",
        &[
            (Query, 110_000),
            (Lift, 4_400),
            (LiftIr, 510_000),
            (SmtIr, 440_000),
        ],
    ),
];
