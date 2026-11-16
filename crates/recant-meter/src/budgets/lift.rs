//! Work budgets for `recant-lift` tests.

use super::Entry;
use crate::Unit::*;

pub(super) const ENTRIES: &[Entry] = &[
    // Tier 1
    (
        "every_shift_as_one_expression_agrees_with_the_reference",
        &[(Sweep, 25_000)],
    ),
    (
        "every_algorithm_lifts_or_is_refused_as_the_table_states",
        &[(Compile, 620_000), (Lift, 3_500), (LiftIr, 5_300_000)],
    ),
    (
        "scmp_and_ctpop_agree_on_the_three_engines_on_edge_words",
        &[
            (Emu, 25_000),
            (Interp, 580),
            (Compile, 620_000),
            (Lift, 3_800),
            (LiftIr, 5_300_000),
        ],
    ),
    (
        "gcd_agrees_on_the_three_engines_on_edge_pairs",
        &[
            (Emu, 210_000),
            (Interp, 12_000),
            (Compile, 620_000),
            (Lift, 3_500),
            (LiftIr, 5_300_000),
        ],
    ),
    (
        "a_shift_loop_inside_an_unrolled_loop_matches_native",
        &[
            (Emu, 240_000),
            (Interp, 24_000),
            (Compile, 3_200),
            (Lift, 100),
            (LiftIr, 32_000),
        ],
    ),
    (
        "vectors_on_the_three_engines",
        &[
            (Emu, 2_400_000),
            (Interp, 150_000),
            (Compile, 620_000),
            (Lift, 3_800),
            (LiftIr, 5_300_000),
        ],
    ),
    // Tier 2
    (
        "tier2_every_division_by_a_constant_agrees_with_the_reference",
        &[(Sweep, 6_600_000)],
    ),
    (
        "tier2_every_restoring_division_agrees_with_the_reference_and_undoes",
        &[(Sweep, 15_000_000)],
    ),
    (
        "tier2_every_accepted_algorithm_agrees_on_the_sweep",
        &[
            (Emu, 200_000_000),
            (Interp, 17_000_000),
            (Compile, 620_000),
            (Lift, 3_800),
            (LiftIr, 5_300_000),
        ],
    ),
    (
        "tier2_nested_loops_match_native",
        &[
            (Emu, 88_000),
            (Interp, 93_000),
            (Compile, 14_000),
            (Lift, 450),
            (LiftIr, 32_000),
        ],
    ),
    (
        "tier2_unrolled_loops_match_native",
        &[(Interp, 340_000), (Lift, 3_800), (LiftIr, 260_000)],
    ),
    (
        "tier2_a_second_instruction_after_an_attachment_is_refused",
        &[(Lift, 34), (LiftIr, 18_000_000)],
    ),
    (
        "tier2_all_copies_of_adler32_update_and_checksum_lift_and_run",
        &[
            (Emu, 8_000_000),
            (Interp, 510_000),
            (Compile, 8_900_000),
            (Lift, 3_100),
            (LiftIr, 900_000),
        ],
    ),
    (
        "tier2_every_real_line_changed_by_a_token_is_refused",
        &[(LiftIr, 250_000_000)],
    ),
    (
        "tier2_near_misses_of_local_arrays_and_copies_are_refused",
        &[(LiftIr, 360_000_000)],
    ),
    (
        "tier2_the_default_target_lifts_per_crate",
        &[(Lift, 24_000), (LiftIr, 34_000_000)],
    ),
    (
        "tier2_the_host_lifts_per_crate",
        &[(Lift, 26_000), (LiftIr, 38_000_000)],
    ),
];
