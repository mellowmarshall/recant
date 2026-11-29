//! Work budgets for `recant-onnx` tests.

use super::Entry;
use recant_meter::Unit::*;

pub(super) const ENTRIES: &[Entry] = &[
    // Tier 2
    (
        "tier2_every_digits_row_matches_ort_on_rmir",
        &[(Interp, 7_300_000), (Parse, 400_000)],
    ),
    (
        "tier2_run_lines_pass_on_rmir_and_pisa_t",
        &[
            (Emu, 1_300_000),
            (Interp, 220_000),
            (Parse, 1_100_000),
            (Compile, 200_000),
        ],
    ),
    (
        "tier2_cnn2d_matches_ort_on_every_row",
        &[(Interp, 3_200_000), (Parse, 1_300_000)],
    ),
    (
        "tier2_every_cnn1d_row_matches_ort_on_rmir",
        &[(Interp, 5_900_000), (Parse, 610_000)],
    ),
];
