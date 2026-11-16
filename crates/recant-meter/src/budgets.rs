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

mod backend;
mod cli;
mod core_model;
mod layout;
mod lift;
mod mir;
mod smt;
mod spice;
mod syntax;
mod workloads;

use crate::Unit::{self, *};

type Entry = (&'static str, &'static [(Unit, u64)]);

const TOTAL: usize = backend::ENTRIES.len()
    + cli::ENTRIES.len()
    + core_model::ENTRIES.len()
    + layout::ENTRIES.len()
    + lift::ENTRIES.len()
    + mir::ENTRIES.len()
    + smt::ENTRIES.len()
    + spice::ENTRIES.len()
    + syntax::ENTRIES.len()
    + workloads::ENTRIES.len();

const ALL: [Entry; TOTAL] = {
    let mut out: [Entry; TOTAL] = [("", &[]); TOTAL];
    let mut n = 0;
    let parts: [&[Entry]; 10] = [
        backend::ENTRIES,
        cli::ENTRIES,
        core_model::ENTRIES,
        layout::ENTRIES,
        lift::ENTRIES,
        mir::ENTRIES,
        smt::ENTRIES,
        spice::ENTRIES,
        syntax::ENTRIES,
        workloads::ENTRIES,
    ];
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
            (LiftIr, 48_000_000),
            (SmtIr, 21_000_000),
        ],
    ),
    (
        2,
        &[
            (Emu, 460_000_000),
            (Interp, 69_000_000),
            (Query, 1_900_000_000),
            (Egraph, 2_800_000),
            (Parse, 37_000_000),
            (Compile, 310_000_000),
            (Lift, 430_000),
            (Deflate, 1_400_000),
            (Extern, 2_200_000),
            (Core, 30_000_000),
            (Route, 110_000_000),
            (Sweep, 27_000_000),
            (LiftIr, 5_400_000_000),
            (SmtIr, 1_600_000_000),
            (Bank, 1_200_000),
            (Deck, 150_000_000),
            (DeckScan, 45_000_000),
            (Child, 460),
        ],
    ),
];
