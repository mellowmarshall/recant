//! Work budgets for `recant-smt` tests.

use super::Entry;
use recant_meter::Unit::*;

pub(super) const ENTRIES: &[Entry] = &[
    // Tier 1
    (
        "crc32_checksum_rv32im_at_cap_43_runs_like_native_and_refuses_near_misses",
        &[
            (Emu, 19_000),
            (Interp, 12_000),
            (Compile, 140),
            (Lift, 166),
            (LiftIr, 24_000),
            (SmtIr, 24_000),
        ],
    ),
    (
        "isqrt_newton_states_its_levels_and_its_facts_are_built",
        &[
            (Query, 270_000),
            (Compile, 380_000),
            (Lift, 4_200),
            (LiftIr, 89_000),
            (SmtIr, 89_000),
        ],
    ),
    (
        "gcd_euclid_states_its_levels_and_its_facts_are_built",
        &[
            (Query, 130_000),
            (Compile, 380_000),
            (Lift, 4_200),
            (LiftIr, 89_000),
            (SmtIr, 89_000),
        ],
    ),
    (
        "the_newton_loop_is_unrolled_five_times_and_its_bound_is_in_pieces",
        &[
            (Query, 1_100_000),
            (Compile, 380_000),
            (Lift, 3_900),
            (LiftIr, 89_000),
            (SmtIr, 89_000),
        ],
    ),
    (
        "the_bound_reads_each_shift_loop_as_its_summary",
        &[
            (Query, 210_000),
            (Lift, 4_300),
            (LiftIr, 32_000),
            (SmtIr, 32_000),
        ],
    ),
    // Tier 2
    (
        "tier2_near_misses_of_sha256_compress_are_refused_by_both_readers",
        &[(LiftIr, 1_700_000), (SmtIr, 1_700_000)],
    ),
    (
        "tier2_pid_step_builds_all_certificates_deterministically",
        &[
            (Query, 18_000_000),
            (Compile, 9_300),
            (Lift, 920),
            (LiftIr, 320_000),
            (SmtIr, 320_000),
        ],
    ),
    (
        "tier2_every_lifted_loop_passes_the_structural_check",
        &[
            (Query, 49_000_000),
            (Compile, 380_000),
            (Lift, 11_000),
            (LiftIr, 540_000),
            (SmtIr, 540_000),
        ],
    ),
    (
        "tier2_near_misses_of_reads_and_back_edges_are_refused",
        &[
            (Query, 9_200_000),
            (Compile, 380_000),
            (Lift, 11_000),
            (LiftIr, 540_000),
            (SmtIr, 540_000),
        ],
    ),
    (
        "tier2_near_misses_of_freshness_joins_and_stops_are_refused",
        &[
            (Query, 1_500_000),
            (Compile, 380_000),
            (Lift, 11_000),
            (LiftIr, 540_000),
            (SmtIr, 540_000),
        ],
    ),
    (
        "tier2_near_misses_of_guarded_rotations_are_refused",
        &[
            (Query, 1_200_000),
            (Compile, 380_000),
            (Lift, 8_400),
            (LiftIr, 540_000),
            (SmtIr, 540_000),
        ],
    ),
    (
        "tier2_near_misses_of_nested_loops_are_refused",
        &[
            (Query, 1_100_000),
            (Compile, 380_000),
            (Lift, 11_000),
            (LiftIr, 540_000),
            (SmtIr, 540_000),
        ],
    ),
    (
        "tier2_near_misses_of_in_place_loops_are_refused",
        &[
            (Query, 77_000),
            (Compile, 380_000),
            (Lift, 11_000),
            (LiftIr, 540_000),
            (SmtIr, 540_000),
        ],
    ),
    (
        "tier2_near_misses_of_the_stated_relation_are_refused",
        &[
            (Query, 8_500_000),
            (Compile, 380_000),
            (Lift, 11_000),
            (LiftIr, 540_000),
            (SmtIr, 540_000),
        ],
    ),
    (
        "tier2_near_misses_of_unrolled_loops_are_refused",
        &[
            (Query, 3_200_000),
            (Compile, 380_000),
            (Lift, 11_000),
            (LiftIr, 540_000),
            (SmtIr, 540_000),
        ],
    ),
    (
        "tier2_a_rule_with_the_wrong_precondition_is_refused",
        &[
            (Compile, 380_000),
            (Lift, 5_000),
            (LiftIr, 510_000),
            (SmtIr, 510_000),
        ],
    ),
    (
        "tier2_every_loop_free_lifted_function_passes_the_structural_check",
        &[
            (Query, 7_400_000),
            (Compile, 380_000),
            (Lift, 5_000),
            (LiftIr, 510_000),
            (SmtIr, 510_000),
        ],
    ),
    (
        "tier2_near_misses_of_the_lift_are_refused",
        &[
            (Query, 17_000_000),
            (Compile, 3_100_000),
            (Lift, 40_000),
            (LiftIr, 4_100_000),
            (SmtIr, 4_100_000),
        ],
    ),
    (
        "tier2_suite_certificate_queries_are_built_and_the_same_on_every_build",
        &[
            (Query, 440_000_000),
            (Compile, 380_000),
            (Lift, 3_800),
            (LiftIr, 89_000),
            (SmtIr, 89_000),
        ],
    ),
    (
        "tier2_the_pass_on_every_real_program",
        &[
            (Interp, 3_800_000),
            (Parse, 15_000),
            (Compile, 2_500_000),
            (Lift, 2_000),
            (LiftIr, 420_000),
        ],
    ),
    (
        "tier2_wrong_or_costlier_operands_are_refused",
        &[
            (Interp, 5_700_000),
            (Parse, 15_000),
            // 21_000_000 before updates::admit checked agrees() before costing (#904; 6_720_669 spent × 1.25)
            (Compile, 8_500_000),
            (Lift, 2_000),
            (LiftIr, 420_000),
        ],
    ),
    (
        "tier2_every_line_mutant_is_refused_by_both_gates_or_read_alike",
        &[(Lift, 25_000), (LiftIr, 93_000_000), (SmtIr, 93_000_000)],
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
        "tier2_real_kernels_compile_under_their_contract_check_and_run_alike",
        &[
            (Emu, 750_000),
            (Compile, 180_000),
            (Lift, 9_100),
            (LiftIr, 2_700_000),
        ],
    ),
    (
        "tier2_the_cost_by_procedure_is_the_whole_compiles_on_the_real_programs",
        &[
            (Interp, 4_000_000),
            (Egraph, 420_000),
            (Parse, 15_000),
            (Compile, 19_000_000),
            (Lift, 2_000),
            (LiftIr, 420_000),
        ],
    ),
    (
        "tier2_optimized_programs_run_as_the_originals",
        &[
            (Emu, 150_000_000),
            (Interp, 8_500_000),
            (Egraph, 840_000),
            (Parse, 16_000),
            (Compile, 7_700_000),
            (Lift, 2_200),
            (LiftIr, 460_000),
        ],
    ),
    (
        "tier2_the_egraph_pass_on_every_real_program",
        &[
            (Interp, 8_000_000),
            (Egraph, 1_300_000),
            (Parse, 15_000),
            (Compile, 9_600_000),
            (Lift, 2_000),
            (LiftIr, 420_000),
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
            (LiftIr, 420_000),
        ],
    ),
    (
        "tier2_a_link_that_moves_out_is_refused",
        &[
            (Interp, 2_100),
            (Lift, 8_100),
            (LiftIr, 1_700_000),
            (SmtIr, 1_700_000),
        ],
    ),
    (
        "tier2_a_module_that_is_not_well_formed_is_refused",
        &[(Lift, 8_100), (LiftIr, 1_700_000), (SmtIr, 1_700_000)],
    ),
    (
        "tier2_every_program_slice_1_accepts_is_compiled_and_encoded",
        &[
            (Query, 9_000_000),
            (Parse, 15_000),
            (Compile, 18_000),
            (Lift, 2_100),
            (LiftIr, 420_000),
        ],
    ),
    (
        "tier2_every_real_line_changed_by_a_token_is_refused_by_the_checker",
        &[(SmtIr, 82_000_000)],
    ),
    (
        "tier2_lift_simulation_queries_are_built_and_the_same_on_every_build",
        &[
            (Query, 6_100_000),
            (Lift, 2_100),
            (LiftIr, 420_000),
            (SmtIr, 840_000),
        ],
    ),
    (
        "tier2_near_misses_of_local_arrays_and_copies_are_refused_by_the_checker",
        &[(SmtIr, 120_000_000)],
    ),
    (
        "tier2_pisa_encoding_agrees_with_the_emulator_from_constant_machines",
        &[
            (Emu, 6_900_000),
            (Query, 2_600_000),
            (Parse, 15_000),
            (Compile, 22_000),
            (Lift, 2_100),
            (LiftIr, 420_000),
        ],
    ),
    (
        "tier2_pointer_iterator_slices_read_and_refuse_near_misses_by_name",
        &[
            (Query, 62_000_000),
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
            (Compile, 22_000),
            (Lift, 6_100),
            (LiftIr, 1_300_000),
        ],
    ),
    (
        "tier2_lift_queries_are_the_same_on_every_build",
        &[
            (Query, 5_500_000),
            (Lift, 2_000),
            (LiftIr, 420_000),
            (SmtIr, 420_000),
        ],
    ),
    // the reproductions of certs.lock with no solver (#564): the 5 bodies
    // of the audit tier, and #551's 3 solver tests, each on a replay that
    // records, compared with the lock's rows of those tests
    (
        "tier2_audit_reproduces_certs_lock",
        &[
            (Query, 440_000_000),
            (Parse, 15_000),
            (Compile, 1_200_000),
            (Lift, 28_000),
            (LiftIr, 1_600_000),
            (SmtIr, 24_000_000),
        ],
    ),
    (
        "tier2_lift_sim_tops_reproduces_certs_lock",
        &[
            (Query, 100_000_000),
            (Lift, 9_900),
            (LiftIr, 240_000),
            (SmtIr, 240_000),
        ],
    ),
    (
        "tier2_pid_round_sat_and_fft_quarter_cos_build_all_certificates",
        &[
            (Query, 5_400_000),
            (Compile, 850),
            (Lift, 180),
            (LiftIr, 2_500_000),
            (SmtIr, 2_500_000),
        ],
    ),
    (
        "tier2_xcorr_fft_len_builds_all_certificates",
        &[
            (Query, 2_700_000),
            (Compile, 2_000),
            (Lift, 60),
            (LiftIr, 4_500_000),
            (SmtIr, 4_500_000),
        ],
    ),
    (
        "tier2_beachhead_12_builds_all_certificates",
        &[
            (Query, 7_500_000),
            (Compile, 2_600),
            (Lift, 630),
            (LiftIr, 24_000_000),
            (SmtIr, 24_000_000),
        ],
    ),
    (
        "tier2_aes128_encrypt_near_misses_and_mutants_in_both_readers",
        &[(LiftIr, 110_000_000), (SmtIr, 110_000_000)],
    ),
    (
        "tier2_aes128_encrypt_certificates_and_lifted_mutants",
        &[
            (Query, 67_000_000),
            (Lift, 15_000),
            (LiftIr, 20_000_000),
            (SmtIr, 20_000_000),
        ],
    ),
    (
        "tier2_aes128_decrypt_near_misses_and_mutants_in_both_readers",
        &[(LiftIr, 150_000_000), (SmtIr, 150_000_000)],
    ),
    (
        "tier2_aes128_decrypt_certificates_and_lifted_mutants",
        &[
            (Query, 130_000_000),
            (Lift, 28_000),
            (LiftIr, 30_000_000),
            (SmtIr, 30_000_000),
        ],
    ),
    (
        "tier2_lift_wavelet_readers_agree_on_real_workloads_ir",
        &[(LiftIr, 930_000), (SmtIr, 930_000)],
    ),
];
