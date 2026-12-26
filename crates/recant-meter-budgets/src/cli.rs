//! Work budgets for `recant-cli` tests.

mod stdlib_apps;

use super::Entry;
use recant_meter::Unit::*;

const CORE: &[Entry] = &[
    // Tier 2
    (
        "tier2_pisa_worst_cases_cover_the_core_on_every_example_run",
        &[
            // 718_320 before #2132 made scoped/xcorr.rc import std/fft.rc
            // (736_504 spent × 1.25, rounded up; 521_994 before #2055 added
            // scoped/poly1305.rc and scoped/aead.rc, 326_899 before #2022
            // added scoped/ekf_q16.rc, 239_313 before #2000 added
            // scoped/sha2.rc and scoped/aes.rc, 183_765 before #1471)
            (Parse, 1_200_000),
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
            (LiftIr, 11_725_934),
            (Child, 2),
        ],
    ),
    (
        "tier2_lifted_array_kernels_profile_and_analyze_with_data_memory",
        &[
            (Emu, 15_000),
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
        &[(Parse, 2_077_500), (Child, 2)],
    ),
    (
        "tier2_doctor_checks_extracted_release_bundle_and_path_fallback",
        &[(Parse, 1_800), (Child, 4)],
    ),
    (
        "tier2_bindgen_go_and_ts_hosts",
        &[
            (Interp, 81_000),
            (Egraph, 34),
            (Parse, 170_000),
            (Compile, 110),
            (Child, 54),
        ],
    ),
];

const TOTAL: usize = CORE.len() + stdlib_apps::ENTRIES.len();

const ALL: [Entry; TOTAL] = {
    let mut out: [Entry; TOTAL] = [("", &[]); TOTAL];
    let mut i = 0;
    while i < CORE.len() {
        out[i] = CORE[i];
        i += 1;
    }
    let mut j = 0;
    while j < stdlib_apps::ENTRIES.len() {
        out[i + j] = stdlib_apps::ENTRIES[j];
        j += 1;
    }
    out
};

pub(super) const ENTRIES: &[Entry] = &ALL;
