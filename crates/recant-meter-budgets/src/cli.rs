//! Work budgets for `recant-cli` tests.

use super::Entry;
use recant_meter::Unit::*;

pub(super) const ENTRIES: &[Entry] = &[
    // Tier 2
    (
        "tier2_pisa_worst_cases_cover_the_core_on_every_example_run",
        &[
            // 61_513 before #918 added 4 Stdlib v0 batch 2 scoped examples
            // (66_220 spent × 1.25; 51_492 without them)
            (Parse, 82_775),
            // 59_668 before #918 (68_069 spent × 1.25; 47_146 without them)
            (Compile, 85_087),
            // 3_500_000 before #918 (3_506_510 spent × 1.25; 3_241_454 without them)
            (Core, 4_383_138),
        ],
    ),
    (
        "tier2_pisa_worst_cases_cover_the_core_on_every_lifted_program",
        &[
            (Compile, 420_000),
            (Lift, 5_200),
            (Core, 13_000_000),
            (LiftIr, 490_000),
        ],
    ),
    (
        "tier2_worst_cases_cover_seeded_runs_of_every_lifted_program",
        &[(Interp, 410_000), (Lift, 5_200), (LiftIr, 490_000)],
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
        &[(Lift, 5_800), (LiftIr, 490_000)],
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
            // 190_000 before #781's 32 `pid::PidQ15::step` whole-entry
            // calls (188_614 spent × 1.25)
            (Emu, 240_000),
            // 36_000 before #781 (44_756 spent × 1.25)
            (Interp, 56_000),
            // 280_000 before #781 compiles each whole entry once for all
            // its calls (153_038 spent × 1.25)
            (Compile, 200_000),
            (Lift, 27_000),
            (LiftIr, 20_000_000),
            (Child, 4),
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
];
