//! Work budgets for `recant-core-model` tests.

use super::Entry;
use recant_meter::Unit::*;

pub(super) const ENTRIES: &[Entry] = &[
    // Tier 1
    (
        "its_certificates_build",
        &[(Query, 26_500_000), (Parse, 4_600), (Compile, 110)],
    ),
    // Tier 2
    (
        "tier2_lifted_kernels_run_equal_there_and_back",
        &[
            // 220_000 before #769's `a ^ b` conditions (106_312 spent)
            (Emu, 135_000),
            (Compile, 5_000),
            (Lift, 470),
            // 400_000 before #770's deferred `until a == b` returns
            // (186_672 spent × 1.25)
            (Core, 233_340),
            (LiftIr, 410_000),
        ],
    ),
];
