//! Work budgets for `recant-cli` tests.

use super::Entry;
use crate::Unit::*;

pub(super) const ENTRIES: &[Entry] = &[
    // Tier 2
    (
        "tier2_pisa_worst_cases_cover_the_core_on_every_example_run",
        &[(Parse, 27_000), (Compile, 3_100), (Core, 3_500_000)],
    ),
    (
        "tier2_pisa_worst_cases_cover_the_core_on_every_lifted_program",
        &[(Compile, 640_000), (Lift, 5_200), (Core, 20_000_000)],
    ),
    (
        "tier2_worst_cases_cover_seeded_runs_of_every_lifted_program",
        &[(Interp, 410_000), (Lift, 5_200)],
    ),
    ("tier2_a_program_that_does_not_compile", &[]),
    (
        "tier2_bank_holds_lock_over_the_gcd_trace_only_with_ballast",
        &[
            (Emu, 3_900),
            (Interp, 360),
            (Compile, 51_000),
            (Lift, 1_200),
        ],
    ),
    (
        "tier2_gcd_joint_plan_heaviest_and_passes_match_worst",
        &[(Parse, 20_000), (Lift, 5_800)],
    ),
    ("tier2_usage_errors_say_one_line", &[]),
    (
        "tier2_json_schema_every_example",
        &[(Emu, 1_400), (Interp, 280), (Parse, 15_000), (Compile, 920)],
    ),
    (
        "tier2_every_run_line_holds_with_opt_on_both_engines_forward_and_backward",
        &[],
    ),
];
