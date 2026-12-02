//! Work budgets for `recant-core-model` tests.

use super::Entry;
use recant_meter::Unit::*;

pub(super) const ENTRIES: &[Entry] = &[
    // Tier 1
    (
        "its_certificates_build",
        &[(Query, 53_000_000), (Parse, 6_900), (Compile, 110)],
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
    (
        "tier2_crc32_optimized_on_core_against_baseline_a",
        &[
            (Emu, 32_000),
            (Interp, 750_000),
            (Egraph, 1_000),
            (Compile, 16_000),
            (Lift, 210),
            (Core, 130_000),
            (LiftIr, 1_300_000),
        ],
    ),
    (
        "tier2_chacha20_on_core_against_baseline_a",
        &[
            (Emu, 26_000),
            (Parse, 4_400),
            (Compile, 7_500),
            (Lift, 1_100),
            (Core, 65_000),
            (LiftIr, 9_800_000),
        ],
    ),
    (
        "tier2_research_only_arx256_against_chacha20_and_baseline_a",
        &[
            (Emu, 32_000),
            (Parse, 24_000),
            (Compile, 24_000),
            (Lift, 5_900),
            (Core, 72_000),
            (LiftIr, 45_000_000),
        ],
    ),
    (
        "tier2_register_resident_chacha20_against_lifted_block_and_baseline_a",
        &[
            (Emu, 27_000),
            (Parse, 18_000),
            (Compile, 24_000),
            (Lift, 5_900),
            (Core, 66_000),
            (LiftIr, 45_000_000),
        ],
    ),
    (
        "tier2_dual_issue_energy_against_baseline_a",
        &[
            (Emu, 95_000),
            (Interp, 720_000),
            (Egraph, 520),
            (Parse, 12_000),
            (Compile, 12_000),
            (Lift, 1_600),
            (Core, 250_000),
            (LiftIr, 15_000_000),
        ],
    ),
    (
        "tier2_crc32_table_block_on_core_against_baseline_a",
        &[
            (Emu, 2_400),
            (Compile, 400),
            (Lift, 52),
            (Core, 10_000),
            (LiftIr, 1_400_000),
        ],
    ),
    (
        "tier2_crc32_table_on_core_against_baseline_a",
        &[(Emu, 8_100), (Parse, 2_300), (Compile, 110), (Core, 33_000)],
    ),
    (
        "tier2_crc32_table_rom_on_core_against_baseline_a",
        &[
            (Emu, 17_000),
            (Parse, 2_300),
            (Compile, 110),
            (Core, 66_000),
        ],
    ),
    (
        "tier2_crc32_workload_energy_against_baseline_a",
        &[
            (Emu, 130_000),
            (Compile, 620),
            (Lift, 70),
            (Core, 430_000),
            (LiftIr, 410_000),
        ],
    ),
];
