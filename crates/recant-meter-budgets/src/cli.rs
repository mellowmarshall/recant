//! Work budgets for `recant-cli` tests.

use super::Entry;
use recant_meter::Unit::*;

pub(super) const ENTRIES: &[Entry] = &[
    // Tier 2
    (
        "tier2_pisa_worst_cases_cover_the_core_on_every_example_run",
        &[
            // 718_320 before #2132 made scoped/xcorr.rc import std/fft.rc
            // (736_504 spent × 1.25, rounded up; 521_994 before #2055 added
            // scoped/poly1305.rc and scoped/aead.rc, 326_899 before #2022
            // added scoped/ekf_q16.rc, 239_313 before #2000 added
            // scoped/sha2.rc and scoped/aes.rc, 183_765 before #1471)
            (Parse, 930_000),
            // 805_420 before #2055 (2_004_282 spent × 1.25; 499_432 before
            // #2022, 295_883 before #2005 added the aes.rc block run lines,
            // 86_563 before #2000)
            (Compile, 2_505_353),
            // 14_210_883 before #2055 (23_433_884 spent × 1.25; 13_111_575
            // before #2022, 8_111_559 before #2020 added
            // scoped/recursive_params.rc and scoped/recursive_fns.rc,
            // 5_638_381 before #2000, 4_409_745 before #976)
            (Core, 29_292_355),
        ],
    ),
    (
        "tier2_pisa_worst_cases_cover_the_core_on_every_lifted_program",
        &[
            (Compile, 650_000),
            (Lift, 37_000),
            (Core, 21_000_000),
            (LiftIr, 490_000),
        ],
    ),
    (
        "tier2_worst_cases_cover_seeded_runs_of_every_lifted_program",
        &[(Interp, 580_000), (Lift, 37_000), (LiftIr, 490_000)],
    ),
    (
        "tier2_a_program_that_does_not_compile",
        &[(Interp, 3), (Parse, 2_000_000), (Child, 7)],
    ),
    (
        "tier2_bank_holds_lock_over_the_gcd_trace_only_with_ballast",
        &[
            (Emu, 3_900),
            (Interp, 360),
            (Compile, 31_000),
            (Lift, 1_200),
            (LiftIr, 170_000),
            (Bank, 820_000),
        ],
    ),
    (
        "tier2_gcd_joint_plan_heaviest_and_passes_match_worst",
        &[(Lift, 37_000), (LiftIr, 490_000)],
    ),
    (
        "tier2_usage_errors_say_one_line",
        &[(Parse, 1_200), (Child, 30)],
    ),
    (
        "tier2_json_schema_every_example",
        &[
            // 2_800 before #770's deferred `until a == b` returns (1_250
            // spent × 1.25)
            (Emu, 1_563),
            (Interp, 550),
            (Parse, 30_000),
            // 1_900 before #770 (848 spent × 1.25)
            (Compile, 1_060),
            (Child, 19),
        ],
    ),
    (
        "tier2_every_run_line_holds_with_opt_on_both_engines_forward_and_backward",
        &[
            // 11_000 before #770's deferred `until a == b` returns (4_292
            // spent × 1.25)
            (Emu, 5_365),
            (Interp, 680_000),
            (Egraph, 2_600),
            (Parse, 260_000),
            // 28_000 before #770 (13_059 spent × 1.25)
            (Compile, 16_324),
            (Child, 310),
        ],
    ),
    (
        "tier2_beachhead_scorecard_covers_all_12_workloads_without_fabricated_cmos",
        &[
            // 362_305 before #1025 S3's whole `aes128::encrypt_block`
            // (24_120_940 spent × 1.25: its 11.9M PISA-T steps, run in the
            // Markdown and the JSON pass); 240_000 before #962 S5's whole
            // `poly1305::mac` at cap 34 (289_844 spent × 1.25); 190_000
            // before #781's 32 `pid::PidQ15::step` whole-entry calls
            (Emu, 30_151_175),
            // 71_378 before #1025 S3 (2_663_548 spent × 1.25); 56_000
            // before #962 S5 (57_102 spent × 1.25); 36_000 before #781
            (Interp, 3_329_435),
            // 644_830 before #2039's whole `fir::filter_into` at 16 × 64
            // (644_792 spent × 1.25); 412_418 before #1025 S3 (515_864
            // spent × 1.25); 200_000 before #962 S5 (329_934 spent ×
            // 1.25); 280_000 before #781 compiles each whole entry once for
            // all its calls
            (Compile, 805_990),
            // 56_000 before #2039 (54_834 spent × 1.25); 37_595 before
            // #1025 S3 (44_800 spent × 1.25); 27_000 before #962 S5 (30_076
            // spent × 1.25)
            (Lift, 68_543),
            (LiftIr, 20_000_000),
            (Child, 4),
        ],
    ),
    (
        "tier2_auv_tick_runs_lifted_pid_on_the_core_against_native_and_baseline_a",
        // 32 `PidQ15::step` calls on the core model, each in lockstep
        // there and back, traced forward and run back, and from #2022 the
        // first EKF step of `std/ekf_q16.rc` the same way, counted (spent ×
        // 1.25)
        &[
            // 91_600 before #2022 (3_197_830 spent × 1.25)
            (Emu, 3_997_288),
            // none before #2022 (99_557 spent × 1.25)
            (Parse, 124_447),
            // 1_431 before #2022 (349_941 spent × 1.25)
            (Compile, 437_426),
            (Lift, 230),
            // 916_000 before #2022 (31_978_300 spent × 1.25)
            (Core, 39_972_875),
            (LiftIr, 9_280_459),
            (Child, 2),
        ],
    ),
    (
        "tier2_lifted_array_kernels_profile_and_analyze_with_data_memory",
        &[
            (Emu, 23_000),
            (Interp, 12_000),
            (Compile, 6_800),
            (Lift, 900),
            (LiftIr, 23_000_000),
            (Child, 15),
        ],
    ),
    (
        "tier2_diff_eta_report_covers_every_algorithm_of_both_suites",
        &[
            // #53: 101 algorithms of the differential suites, 4,748 golden
            // calls (spent × 1.25, two significant digits up)
            (Emu, 27_000_000),
            (Interp, 2_800_000),
            (Compile, 510_000),
            (Lift, 6_600),
            (LiftIr, 1_100_000),
        ],
    ),
    (
        "tier2_opt_lowers_calibrated_energy_on_every_lifted_kernel_it_rewrites",
        &[
            // #25: `--opt` on the 21 lifted kernels of opt_corpus.rs, both
            // modules on every run (spent × 1.25, two significant digits up)
            (Emu, 610_000),
            (Interp, 6_200_000),
            (Query, 17_000_000),
            (Egraph, 500_000),
            (Compile, 1_500_000),
            (Lift, 2_500),
            (Core, 760_000),
            (LiftIr, 5_500_000),
        ],
    ),
    (
        "tier2_native_c_keeps_many_memory_pairs_off_the_stack",
        &[(Interp, 150_000), (Parse, 19_000), (Child, 3)],
    ),
    (
        "tier2_native_c_matches_every_run_line_of_spec_lang",
        // Parse 605_977 before #2055 added scoped/poly1305.rc and
        // scoped/aead.rc (641_842 spent × 1.25; 390_000 before #2022 added
        // scoped/ekf_q16.rc)
        &[(Parse, 802_303), (Child, 140)],
    ),
    (
        "tier2_native_bench_corpus_stays_near_c",
        &[(Interp, 190_000), (Parse, 670_000), (Child, 13)],
    ),
    (
        "tier2_stage1_c_matches_every_run_line_and_compiles_its_own_source",
        &[(Parse, 93_000_000), (Child, 160)],
    ),
    (
        "tier2_stdlib_fft_q15_matches_recant_workloads_for_every_length_with_and_without_opt",
        &[
            (Emu, 270_000_000),
            (Interp, 25_000_000),
            (Query, 21_000_000),
            (Egraph, 110_000),
            (Parse, 810_000),
            (Compile, 240_000_000),
            (Child, 38),
        ],
    ),
    (
        "tier2_stdlib_fft_ifft_q15_matches_recant_workloads_for_every_length_with_and_without_opt",
        &[
            (Emu, 210_000_000),
            (Interp, 21_000_000),
            (Query, 20_000_000),
            (Egraph, 110_000),
            (Parse, 960_000),
            (Compile, 230_000_000),
            (Child, 38),
        ],
    ),
    (
        "tier2_stdlib_cordic_matches_recant_workloads_on_random_inputs_with_and_without_opt",
        &[
            (Emu, 63_000_000),
            (Interp, 5_900_000),
            (Query, 47_000_000),
            (Egraph, 52_000),
            (Parse, 73_000),
            (Compile, 21_000_000),
            (Child, 4),
        ],
    ),
    (
        "tier2_app_grid_phasor_matches_recant_workloads_on_both_engines_with_and_without_opt",
        &[
            // #2046, #2056: eight frames of `spec/apps/grid_phasor.rc` on
            // both engines, one of them also with `--opt`, and an
            // `aead_open` receiver on two of them (spent × 1.25, two
            // significant digits up)
            (Emu, 15_000_000),
            (Interp, 1_500_000),
            (Parse, 2_000_000),
            (Compile, 2_600_000),
            (Child, 15),
        ],
    ),
    (
        "tier2_stdlib_ekf_run_lines_pass_with_opt_on_both_engines",
        &[
            (Emu, 4_000_000),
            (Interp, 18_000_000),
            (Egraph, 560_000),
            (Parse, 130_000),
            (Compile, 530_000_000),
            (Child, 2),
        ],
    ),
    (
        "tier2_stdlib_ekf_work_forms_match_and_return_to_zero_on_both_engines",
        &[
            (Emu, 60_000_000),
            (Interp, 7_300_000),
            (Parse, 610_000),
            (Compile, 2_600_000),
            (Child, 5),
        ],
    ),
    (
        "tier2_stdlib_poly1305_and_aead_match_recant_workloads_on_both_engines_with_and_without_opt",
        &[
            // #2055: the run lines of `std/poly1305.rc` and `std/aead.rc` on
            // both engines with and without `--opt`, random vectors, the
            // stops on both engines, lint and docs (spent × 1.25, two
            // significant digits up). Compile and Egraph are the `--opt` run
            // of `aead.rc`.
            (Emu, 67_000_000),
            (Interp, 11_000_000),
            (Egraph, 3_100_000),
            (Parse, 3_900_000),
            (Compile, 540_000_000),
            (Child, 45),
        ],
    ),
    (
        "tier2_stdlib_xcorr_matches_recant_workloads_with_and_without_opt",
        &[
            (Emu, 87_000_000),
            (Interp, 12_000_000),
            (Query, 5_300_000),
            (Egraph, 1_600),
            (Parse, 930_000),
            (Compile, 700_000),
            (Child, 23),
        ],
    ),
    (
        "tier2_stdlib_xcorr_via_fft_matches_recant_workloads_with_and_without_opt",
        &[
            (Emu, 300_000_000),
            (Interp, 28_000_000),
            (Query, 9_700_000),
            (Egraph, 570_000),
            (Parse, 630_000),
            (Compile, 130_000_000),
            (Child, 15),
        ],
    ),
    (
        "tier2_stdlib_wavelet_long_signals_match_recant_workloads_with_and_without_opt",
        &[
            (Emu, 51_000_000),
            (Interp, 4_900_000),
            (Query, 5_900_000),
            (Egraph, 21_000),
            (Parse, 380_000),
            (Compile, 660_000),
            (Child, 53),
        ],
    ),
    (
        "tier2_stdlib_x25519_matches_recant_workloads_on_both_engines_with_and_without_opt",
        &[
            (Emu, 650_000_000),
            (Interp, 290_000_000),
            (Query, 180_000_000),
            (Egraph, 58_000),
            (Parse, 610_000),
            (Compile, 12_000_000),
            (Child, 14),
        ],
    ),
    (
        "tier2_stdlib_huffman_19_and_30_symbols_match_recant_workloads_with_and_without_opt",
        &[
            (Emu, 240_000_000),
            (Interp, 23_000_000),
            (Query, 35_000_000),
            (Egraph, 8_400),
            (Parse, 580_000),
            (Compile, 3_300_000),
            (Child, 40),
        ],
    ),
    (
        "tier2_stdlib_huffman_literal_alphabet_matches_recant_workloads",
        &[
            (Emu, 460_000_000),
            (Interp, 50_000_000),
            (Parse, 36_000),
            (Compile, 110_000),
            (Child, 3),
        ],
    ),
    (
        "tier2_stdlib_lz77_64_byte_blocks_match_recant_workloads_with_and_without_opt",
        &[
            (Emu, 590_000_000),
            (Interp, 53_000_000),
            (Query, 39_000_000),
            (Egraph, 13_000),
            (Parse, 410_000),
            (Compile, 3_400_000),
            (Child, 30),
        ],
    ),
    (
        "tier2_stdlib_lz77_large_blocks_match_recant_workloads",
        &[
            (Emu, 810_000_000),
            (Interp, 67_000_000),
            (Parse, 170_000),
            (Compile, 690_000),
            (Child, 13),
        ],
    ),
    (
        "tier2_stdlib_fir_q15_matches_recant_workloads_with_and_without_opt",
        &[
            (Emu, 84_000_000),
            (Interp, 9_700_000),
            (Query, 2_800_000),
            (Egraph, 1_100_000),
            (Parse, 97_000),
            (Compile, 490_000),
            (Child, 15),
        ],
    ),
    (
        "tier2_app_leak_locator_matches_recant_workloads_on_both_engines_with_and_without_opt",
        &[
            (Emu, 22_000_000),
            (Interp, 2_500_000),
            (Parse, 2_100_000),
            (Compile, 2_100_000),
            (Child, 14),
        ],
    ),
    (
        "tier2_stdlib_beamform_matches_recant_workloads_with_and_without_opt",
        &[
            (Emu, 220_000_000),
            (Interp, 24_000_000),
            (Query, 6_200_000),
            (Egraph, 2_600),
            (Parse, 130_000),
            (Compile, 730_000),
            (Child, 15),
        ],
    ),
    (
        "tier2_app_beamformer_matches_recant_workloads_on_both_engines_with_and_without_opt",
        &[
            (Emu, 24_000_000),
            (Interp, 2_400_000),
            (Parse, 2_000_000),
            (Compile, 2_500_000),
            (Child, 17),
        ],
    ),
    (
        "tier2_stdlib_spike_matches_recant_workloads_with_and_without_opt",
        &[
            (Emu, 48_000_000),
            (Interp, 5_300_000),
            (Query, 7_700_000),
            (Egraph, 2_100),
            (Parse, 100_000),
            (Compile, 700_000),
            (Child, 8),
        ],
    ),
    (
        "tier2_app_spike_sorter_matches_recant_workloads_on_both_engines_with_and_without_opt",
        &[
            (Emu, 21_000_000),
            (Interp, 2_100_000),
            (Parse, 2_700_000),
            (Compile, 3_400_000),
            (Child, 20),
        ],
    ),
    (
        "tier2_stdlib_hmac_matches_recant_workloads_on_both_engines",
        &[
            (Emu, 49_000_000),
            (Interp, 6_600_000),
            (Parse, 750_000),
            (Compile, 6_000_000),
            (Child, 29),
        ],
    ),
    (
        "tier2_app_authenticator_matches_recant_workloads_on_both_engines_with_and_without_opt",
        &[
            (Emu, 18_000_000),
            (Interp, 2_400_000),
            (Parse, 410_000),
            (Compile, 1_700_000),
            (Child, 14),
        ],
    ),
    (
        "tier2_app_auv_nav_tick_matches_recant_workloads_on_both_engines",
        &[
            (Emu, 6_800_000),
            (Interp, 820_000),
            (Parse, 1_100_000),
            (Compile, 1_900_000),
            (Child, 9),
        ],
    ),
    (
        "tier2_app_auv_nav_tick_matches_recant_workloads_with_opt",
        &[
            (Emu, 980_000),
            (Interp, 120_000),
            (Parse, 150_000),
            (Compile, 260_000),
            (Child, 2),
        ],
    ),
    (
        "tier2_app_auv_nav_tick_is_canonical_documented_and_erases_only_the_replaced_state",
        &[(Parse, 1_500_000), (Child, 13)],
    ),
    (
        "tier2_app_auv_nav_tick_stops_on_a_short_input_or_a_stale_input_word",
        &[
            (Emu, 1_700),
            (Interp, 210),
            (Parse, 430_000),
            (Compile, 780_000),
            (Child, 4),
        ],
    ),
    (
        "tier2_app_vibration_monitor_constants_docs_and_erasure",
        &[(Parse, 240_000), (Child, 5)],
    ),
    (
        "tier2_app_vibration_monitor_every_layer_matches_cnn_trace",
        &[
            (Emu, 140_000_000),
            (Interp, 12_000_000),
            (Query, 26_000_000),
            (Egraph, 4_000),
            (Parse, 2_400_000),
            (Compile, 4_900_000),
            (Child, 55),
        ],
    ),
    (
        "tier2_app_vibration_monitor_front_end_and_io_match",
        &[
            (Emu, 2_100_000),
            (Interp, 250_000),
            (Parse, 430_000),
            (Compile, 27_000),
            (Child, 10),
        ],
    ),
    (
        "tier2_stdlib_qconv_matches_recant_workloads_on_every_geometry",
        &[
            (Emu, 17_000_000),
            (Interp, 2_200_000),
            (Egraph, 1_300_000),
            (Parse, 250_000),
            (Compile, 580_000),
            (Child, 15),
        ],
    ),
    (
        "tier2_stdlib_qconv_stops_on_every_contract_in_both_directions",
        &[
            (Emu, 870_000),
            (Interp, 120_000),
            (Parse, 320_000),
            (Compile, 310_000),
            (Child, 32),
        ],
    ),
    (
        "tier2_stdlib_qgemm_matches_recant_workloads_with_and_without_opt",
        &[
            (Emu, 120_000_000),
            (Interp, 7_300_000),
            (Query, 9_200_000),
            (Egraph, 46_000),
            (Parse, 1_100_000),
            (Compile, 3_100_000),
            (Child, 49),
        ],
    ),
    (
        "tier2_stdlib_qgemm_stops_on_every_contract_in_both_directions",
        &[
            (Emu, 4_400_000),
            (Interp, 240_000),
            (Parse, 2_400_000),
            (Compile, 1_100_000),
            (Child, 150),
        ],
    ),
];
