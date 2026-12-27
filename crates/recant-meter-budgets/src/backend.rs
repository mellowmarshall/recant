//! Work budgets for `recant-backend` tests.

use super::Entry;
use recant_meter::Unit::*;

pub(super) const ENTRIES: &[Entry] = &[
    // Tier 2
    (
        "tier2_generated_programs_agree_with_r_mir",
        &[
            (Emu, 260_000),
            (Interp, 34_000),
            (Parse, 300_000),
            // 510_000 before #769's `a ^ b` conditions (252_677 spent)
            (Compile, 320_000),
        ],
    ),
    (
        "tier2_a_wrong_far_branch_offset_is_caught",
        &[
            (Emu, 14_000_000),
            (Interp, 330_000),
            (Parse, 2_100_000),
            (Compile, 210_000),
        ],
    ),
    (
        "tier2_each_conditional_pair_is_near_at_its_limit_and_far_past_it",
        &[
            (Emu, 1_200_000),
            (Interp, 580_000),
            (Parse, 3_300_000),
            (Compile, 330_000),
        ],
    ),
    (
        "tier2_a_block_count_is_its_texts_extent",
        &[(Parse, 470_000)],
    ),
    (
        "tier2_at_most_max_vars_compile",
        &[(Emu, 40), (Interp, 14), (Parse, 550_000), (Compile, 63)],
    ),
    (
        "tier2_generated_programs_with_spilled_variables_agree_with_r_mir",
        &[
            (Emu, 56_000),
            (Interp, 15_000),
            (Parse, 140_000),
            // 140_000 before #770's deferred `until a == b` returns
            // (68_734 spent × 1.25)
            (Compile, 85_918),
        ],
    ),
];
