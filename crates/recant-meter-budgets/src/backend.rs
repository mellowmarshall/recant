//! Work budgets for `recant-backend` tests.

use super::Entry;
use recant_meter::Unit::*;

pub(super) const ENTRIES: &[Entry] = &[
    // Tier 2
    (
        "tier2_a_false_assertion_in_a_far_form_stops_on_the_condition_register",
        &[
            (Emu, 82_000),
            (Interp, 82_000),
            (Parse, 820_000),
            (Compile, 83_000),
        ],
    ),
    (
        "tier2_a_far_label_can_push_another_pair_out_of_reach",
        &[
            (Emu, 83_000),
            (Interp, 41_000),
            (Parse, 820_000),
            (Compile, 83_000),
        ],
    ),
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
        "tier2_the_link_offset_field_is_used_to_its_exact_limit",
        &[(Emu, 170_000), (Parse, 820_000), (Compile, 82_000)],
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
        "tier2_a_block_whose_own_label_becomes_far_is_emitted_again",
        &[(Parse, 1_400_000), (Compile, 210_000)],
    ),
    (
        "tier2_a_block_with_one_of_its_reads_changed_is_emitted_again",
        &[(Parse, 1_400_000), (Compile, 210_000)],
    ),
    (
        "tier2_a_pairs_ends_are_found_again_in_a_grown_block",
        &[(Parse, 1_900_000), (Compile, 330_000)],
    ),
    (
        "tier2_a_procedure_longer_than_the_link_field_is_too_far",
        &[(Parse, 820_000), (Compile, 82_000)],
    ),
    (
        "tier2_a_change_of_the_far_labels_is_recounted_locally",
        &[(Parse, 900_000), (Compile, 530_000)],
    ),
    (
        "tier2_a_change_with_far_labels_is_recounted_locally",
        &[(Parse, 910_000), (Compile, 290_000)],
    ),
    (
        "tier2_a_far_label_that_pushes_another_pair_out_is_counted_as_compiled",
        &[(Parse, 460_000), (Compile, 210_000)],
    ),
    (
        "tier2_a_recount_takes_the_far_cascade_to_its_fixpoint",
        &[(Parse, 460_000), (Compile, 330_000)],
    ),
    (
        "tier2_at_most_max_vars_compile",
        &[(Emu, 40), (Interp, 14), (Parse, 550_000), (Compile, 63)],
    ),
    (
        "tier2_far_labels_beside_a_stub_run_and_assert_as_r_mir",
        &[
            (Emu, 170_000),
            (Interp, 130_000),
            (Parse, 410_000),
            (Compile, 42_000),
        ],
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
    (
        "tier2_each_case_that_may_change_the_rest_takes_the_whole_compile",
        &[(Parse, 460_000), (Compile, 250_000)],
    ),
];
