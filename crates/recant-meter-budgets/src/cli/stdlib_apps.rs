//! Work budgets for `recant-cli` stdlib and application tests.

use super::super::Entry;
use recant_meter::Unit::*;

pub(super) const ENTRIES: &[Entry] = &[
    (
        "tier2_stdlib_fft_q15_matches_recant_workloads_for_every_length_with_and_without_opt",
        &[
            (Emu, 270_000_000),
            (Interp, 25_000_000),
            (Query, 3_700_000),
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
            (Query, 3_700_000),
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
            (Query, 8_500_000),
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
            (Interp, 2_600_000),
            (Query, 25_000_000),
            (Egraph, 1_200_000),
            (Parse, 2_000_000),
            (Compile, 520_000_000),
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
            (Query, 2_400_000),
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
            (Query, 1_900_000),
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
            (Query, 19_000_000),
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
            (Query, 8_500_000),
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
            (Query, 8_900_000),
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
        "tier2_longest_match",
        &[
            (Emu, 490_000_000),
            (Interp, 39_000_000),
            (Parse, 130_000),
            (Compile, 2_000_000),
            (Deflate, 1_200),
            (Child, 3),
        ],
    ),
    (
        "tier2_text_and_random",
        &[
            (Emu, 140_000_000),
            (Interp, 14_000_000),
            (Parse, 260_000),
            (Compile, 3_900_000),
            (Deflate, 320),
            (Child, 5),
        ],
    ),
    (
        "tier2_larger_dynamic",
        &[
            (Emu, 70_000_000),
            (Interp, 7_200_000),
            (Parse, 130_000),
            (Compile, 2_000_000),
            (Deflate, 640),
            (Child, 3),
        ],
    ),
    (
        "tier2_stdlib_fir_q15_matches_recant_workloads_with_and_without_opt",
        &[
            (Emu, 84_000_000),
            (Interp, 9_700_000),
            (Query, 1_600_000),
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
            (Interp, 3_700_000),
            (Query, 27_000_000),
            (Egraph, 1_700_000),
            (Parse, 2_100_000),
            (Compile, 450_000_000),
            (Child, 14),
        ],
    ),
    (
        "tier2_stdlib_beamform_matches_recant_workloads_with_and_without_opt",
        &[
            (Emu, 220_000_000),
            (Interp, 24_000_000),
            (Query, 2_400_000),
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
            (Interp, 3_600_000),
            (Query, 25_000_000),
            (Egraph, 1_300_000),
            (Parse, 2_000_000),
            (Compile, 460_000_000),
            (Child, 17),
        ],
    ),
    (
        "tier2_stdlib_spike_matches_recant_workloads_with_and_without_opt",
        &[
            (Emu, 48_000_000),
            (Interp, 5_300_000),
            (Query, 2_200_000),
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
            (Interp, 3_400_000),
            (Query, 28_000_000),
            (Egraph, 1_300_000),
            (Parse, 2_700_000),
            (Compile, 560_000_000),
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
            (Query, 2_400_000),
            (Egraph, 2_100),
            (Parse, 410_000),
            (Compile, 120_000_000),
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
            (Interp, 70_000_000),
            (Query, 170_000_000),
            (Egraph, 3_300_000),
            (Parse, 150_000),
            (Compile, 1_800_000_000),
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
            (Query, 1_300_000),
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
            (Query, 4_900_000),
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
