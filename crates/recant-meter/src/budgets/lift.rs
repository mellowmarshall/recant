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
        &[(Compile, 620_000), (Lift, 3_500), (LiftIr, 89_000)],
    ),
    (
        "scmp_and_ctpop_agree_on_the_three_engines_on_edge_words",
        &[
            (Emu, 5_000),
            (Interp, 580),
            (Compile, 620_000),
            (Lift, 3_800),
            (LiftIr, 89_000),
        ],
    ),
    (
        "gcd_agrees_on_the_three_engines_on_edge_pairs",
        &[
            (Emu, 210_000),
            (Interp, 12_000),
            (Compile, 620_000),
            (Lift, 3_500),
            (LiftIr, 89_000),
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
            (Emu, 1_400_000),
            (Interp, 150_000),
            (Compile, 620_000),
            (Lift, 3_800),
            (LiftIr, 89_000),
        ],
    ),
    (
        "fft_quarter_cos_q15_lifts_and_matches_native_forward_and_backward",
        &[
            (Emu, 1_300),
            (Interp, 280),
            (Compile, 68),
            (Lift, 5),
            (LiftIr, 130_000),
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
            (LiftIr, 89_000),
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
        &[(Lift, 34), (LiftIr, 9_000_000)],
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
        &[(LiftIr, 82_000_000)],
    ),
    (
        "tier2_near_misses_of_local_arrays_and_copies_are_refused",
        &[(LiftIr, 120_000_000)],
    ),
    (
        "tier2_the_default_target_lifts_per_crate",
        &[(Lift, 24_000), (LiftIr, 13_000_000)],
    ),
    (
        "tier2_the_host_lifts_per_crate",
        &[(Lift, 26_000), (LiftIr, 14_000_000)],
    ),
    (
        "tier2_pid_round_sat_and_fft_quarter_cos_q15_full_sweep",
        &[
            (Emu, 28_000),
            (Interp, 55_000),
            (Compile, 650),
            (Lift, 50),
            (LiftIr, 1_200_000),
        ],
    ),
    (
        "tier2_xcorr_fft_len_full_sweep",
        &[
            (Emu, 320_000),
            (Interp, 38_000),
            (Compile, 1_000),
            (Lift, 30),
            (LiftIr, 2_200_000),
        ],
    ),
    (
        "tier2_pid_step_full_sweep",
        &[
            (Emu, 150_000),
            (Interp, 31_000),
            (Compile, 7_200),
            (Lift, 460),
            (LiftIr, 160_000),
        ],
    ),
];
