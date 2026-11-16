//! The work budgets of the heavy tests and the work limits of the tiers
//! (scripts/ship/tiers.md, #173), each stated once, here. The units are
//! [`Unit`]s, counted by the engines themselves: the same on every host.
//!
//! **Calibration (2026-11-05).** A budget is its test's spend times 1.25,
//! rounded up to two significant digits: room for 25% more work, while
//! twice the work fails. A test fails when it spends more than its budget
//! in any unit, or less than half of it (so a meter that stops counting
//! fails too); a unit it does not list has the budget 0. A tier's limit is
//! the sum of its tests' budgets times 1.25, rounded up the same way; a
//! unit a tier does not list has the limit 0. A test's tier is not written
//! here: the tier check reads it from the test's ignore reason
//! (`crates/recant-cli/tests/cli/budgets.rs`).
//!
//! The Tier 1 tests budgeted (the heavy ones) are those that took 2.5 s
//! or more on the reference host, with their work in the test's process
//! (not `usage::a_program_that_does_not_compile`, whose work is in the
//! `recant` binary). To raise a budget or a limit is to say why, in the PR.
//!
//! A value built once and shared (`crate::Once`) is charged in full to
//! each test that reads it, so the tier sums count it once per reader:
//! more than the tier's real work, never less.

mod tier2_a;
mod tier2_b;

use crate::Unit::{self, *};

type Entry = (&'static str, &'static [(Unit, u64)]);

const TIER1: &[Entry] = &[
    (
        "its_certificates_build",
        &[(Query, 53_000_000), (Parse, 6_900), (Compile, 110)],
    ),
    (
        "every_shift_as_one_expression_agrees_with_the_reference",
        &[(Sweep, 25_000)],
    ),
    (
        "every_algorithm_lifts_or_is_refused_as_the_table_states",
        &[(Compile, 620_000), (Lift, 3_500)],
    ),
    (
        "scmp_and_ctpop_agree_on_the_three_engines_on_edge_words",
        &[
            (Emu, 25_000),
            (Interp, 580),
            (Compile, 620_000),
            (Lift, 3_800),
        ],
    ),
    (
        "gcd_agrees_on_the_three_engines_on_edge_pairs",
        &[
            (Emu, 210_000),
            (Interp, 12_000),
            (Compile, 620_000),
            (Lift, 3_500),
        ],
    ),
    (
        "isqrt_newton_states_its_levels_and_its_facts_are_built",
        &[(Query, 270_000), (Compile, 620_000), (Lift, 4_200)],
    ),
    (
        "gcd_euclid_states_its_levels_and_its_facts_are_built",
        &[(Query, 130_000), (Compile, 620_000), (Lift, 4_200)],
    ),
    (
        "the_newton_loop_is_unrolled_five_times_and_its_bound_is_in_pieces",
        &[(Query, 1_100_000), (Compile, 620_000), (Lift, 3_900)],
    ),
    (
        "a_shift_loop_inside_an_unrolled_loop_matches_native",
        &[
            (Emu, 240_000),
            (Interp, 24_000),
            (Compile, 3_200),
            (Lift, 100),
        ],
    ),
    (
        "the_bound_reads_each_shift_loop_as_its_summary",
        &[(Query, 210_000), (Lift, 4_300)],
    ),
    (
        "vectors_on_the_three_engines",
        &[
            (Emu, 2_400_000),
            (Interp, 150_000),
            (Compile, 620_000),
            (Lift, 3_800),
        ],
    ),
];

const TOTAL: usize = TIER1.len() + tier2_a::ENTRIES.len() + tier2_b::ENTRIES.len();

const ALL: [Entry; TOTAL] = {
    let mut out: [Entry; TOTAL] = [("", &[]); TOTAL];
    let mut n = 0;
    let parts: [&[Entry]; 3] = [TIER1, tier2_a::ENTRIES, tier2_b::ENTRIES];
    let mut p = 0;
    while p < parts.len() {
        let mut i = 0;
        while i < parts[p].len() {
            out[n] = parts[p][i];
            n += 1;
            i += 1;
        }
        p += 1;
    }
    out
};

/// Each heavy test's budget, by test function name.
pub const BUDGETS: &[(&str, &[(Unit, u64)])] = &ALL;

/// Each tier's limit on the sum of its tests' budgets.
pub const TIER_LIMITS: &[(u8, &[(Unit, u64)])] = &[
    (
        1,
        &[
            (Emu, 3_600_000),
            (Interp, 240_000),
            (Query, 69_000_000),
            (Parse, 8_700),
            (Compile, 5_500_000),
            (Lift, 40_000),
            (Sweep, 32_000),
        ],
    ),
    (
        2,
        &[
            (Emu, 460_000_000),
            (Interp, 69_000_000),
            (Query, 1_900_000_000),
            (Egraph, 2_800_000),
            (Parse, 28_000_000),
            (Compile, 310_000_000),
            (Lift, 320_000),
            (Deflate, 1_400_000),
            (Extern, 2_200_000),
            (Core, 30_000_000),
            (Route, 110_000_000),
            (Sweep, 27_000_000),
        ],
    ),
];
