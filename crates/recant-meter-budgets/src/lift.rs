//! Work budgets for `recant-lift` tests.

use super::Entry;
use recant_meter::Unit::*;

pub(super) const ENTRIES: &[Entry] = &[
    // Tier 1
    (
        "every_shift_as_one_expression_agrees_with_the_reference",
        &[(Sweep, 25_000)],
    ),
    (
        "every_algorithm_lifts_or_is_refused_as_the_table_states",
        &[(Compile, 380_000), (Lift, 3_500), (LiftIr, 89_000)],
    ),
    (
        "scmp_and_ctpop_agree_on_the_three_engines_on_edge_words",
        &[
            (Emu, 3_000),
            (Interp, 580),
            (Compile, 380_000),
            (Lift, 3_800),
            (LiftIr, 89_000),
        ],
    ),
    (
        "gcd_agrees_on_the_three_engines_on_edge_pairs",
        &[
            (Emu, 130_000),
            (Interp, 12_000),
            (Compile, 380_000),
            (Lift, 3_500),
            (LiftIr, 89_000),
        ],
    ),
    (
        "a_shift_loop_inside_an_unrolled_loop_matches_native",
        &[
            (Emu, 140_000),
            (Interp, 24_000),
            (Compile, 2_000),
            (Lift, 100),
            (LiftIr, 32_000),
        ],
    ),
    (
        "vectors_on_the_three_engines",
        &[
            (Emu, 900_000),
            (Interp, 150_000),
            (Compile, 380_000),
            (Lift, 3_800),
            (LiftIr, 89_000),
        ],
    ),
    (
        "fft_quarter_cos_q15_lifts_and_matches_native_forward_and_backward",
        &[
            (Emu, 200),
            (Interp, 60),
            (Compile, 9),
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
            (Emu, 130_000_000),
            (Interp, 17_000_000),
            (Compile, 380_000),
            (Lift, 3_800),
            (LiftIr, 89_000),
        ],
    ),
    (
        "tier2_nested_loops_match_native",
        &[
            (Emu, 51_000),
            (Interp, 93_000),
            (Compile, 7_900),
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
            (Emu, 260_000),
            (Interp, 55_000),
            (Compile, 300_000),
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
            (Emu, 12_500),
            (Interp, 12_500),
            (Compile, 290),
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
            (Emu, 93_000),
            (Interp, 16_000),
            (Compile, 5_000),
            (Lift, 460),
            (LiftIr, 160_000),
        ],
    ),
    (
        "tier2_aes128_round_runs_fips_197_appendix_b_and_c1_on_both_engines",
        &[
            (Emu, 57_000_000),
            (Interp, 6_200_000),
            (Compile, 1_900_000),
            (Lift, 5_600),
            (LiftIr, 10_000_000),
        ],
    ),
    (
        "tier2_aes128_expand_key_runs_fips_197_appendix_a1_and_c1_on_both_engines",
        &[
            (Emu, 35_000_000),
            (Interp, 3_800_000),
            (Compile, 500_000),
            (Lift, 7_000),
            (LiftIr, 10_000_000),
        ],
    ),
    (
        "tier2_aes128_encrypt_block_runs_fips_197_and_boundaries_on_both_engines",
        &[
            (Emu, 120_000_000),
            (Interp, 13_000_000),
            (Compile, 470_000),
            (Lift, 9_300),
            (LiftIr, 10_000_000),
        ],
    ),
    (
        "tier2_aes128_encrypt_near_misses_are_refused_by_name",
        &[(LiftIr, 50_000_000)],
    ),
    (
        "tier2_aes128_encrypt_ir_mutants_lift_to_programs_c1_catches",
        &[(Interp, 9_800_000), (Lift, 28_000), (LiftIr, 30_000_000)],
    ),
    (
        "tier2_aes128_decrypt_block_runs_fips_197_roundtrip_and_boundaries_on_both_engines",
        &[
            (Emu, 120_000_000),
            (Interp, 26_000_000),
            (Compile, 840_000),
            (Lift, 27_000),
            (LiftIr, 20_000_000),
        ],
    ),
    (
        "tier2_aes128_decrypt_near_misses_are_refused_by_name",
        &[(LiftIr, 70_000_000)],
    ),
    (
        "tier2_aes128_decrypt_ir_mutants_lift_to_programs_c1_catches",
        &[(Interp, 13_000_000), (Lift, 70_000), (LiftIr, 40_000_000)],
    ),
];
