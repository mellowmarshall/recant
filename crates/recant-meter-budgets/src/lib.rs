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
//! A value built once and shared (`recant_meter::Once`) is charged in full to
//! each test that reads it, so the tier sums count it once per reader:
//! more than the tier's real work, never less.

mod backend;
mod cli;
mod core_model;
mod layout;
mod lift;
mod mir;
mod onnx;
mod smt;
mod spice;
mod syntax;
mod workloads;

use recant_meter::{
    Budget,
    Unit::{self, *},
    Work,
};

/// One heavy test's budget entry: `(test_name, &[(unit, limit)])`.
pub type Entry = (&'static str, &'static [(Unit, u64)]);

/// Each crate's budget module entries, keyed by workspace crate directory name
/// (verified by `crates/recant-cli/tests/cli/budgets.rs` so per-module CI
/// selection in `scripts/ship/ci_select.py` never misses an owning crate).
/// Both `TOTAL` and `BUDGETS` are derived from this single table (§4).
pub const BY_CRATE: &[(&str, &[Entry])] = &[
    ("recant-backend", backend::ENTRIES),
    ("recant-cli", cli::ENTRIES),
    ("recant-core-model", core_model::ENTRIES),
    ("recant-layout", layout::ENTRIES),
    ("recant-lift", lift::ENTRIES),
    ("recant-mir", mir::ENTRIES),
    ("recant-onnx", onnx::ENTRIES),
    ("recant-smt", smt::ENTRIES),
    ("recant-spice", spice::ENTRIES),
    ("recant-syntax", syntax::ENTRIES),
    ("recant-workloads", workloads::ENTRIES),
];

const TOTAL: usize = {
    let mut n = 0;
    let mut p = 0;
    while p < BY_CRATE.len() {
        n += BY_CRATE[p].1.len();
        p += 1;
    }
    n
};

const ALL: [Entry; TOTAL] = {
    let mut out: [Entry; TOTAL] = [("", &[]); TOTAL];
    let mut n = 0;
    let mut p = 0;
    while p < BY_CRATE.len() {
        let entries = BY_CRATE[p].1;
        let mut i = 0;
        while i < entries.len() {
            out[n] = entries[i];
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
            (LiftIr, 860_000),
            (SmtIr, 380_000),
        ],
    ),
    (
        2,
        &[
            // #732 raised Emu, Parse, Compile, Lift, Core and LiftIr by its
            // register-resident ChaCha20 comparison's budget alone, and
            // #1056 by its research-only ARX-256 comparison's budget alone
            // #1025 S3 raised Emu, Interp, Lift, LiftIr and SmtIr by its
            // new and raised budgets alone (whole `aes128::encrypt_block`);
            // #1179 raised Emu, Interp, Lift, LiftIr and SmtIr by its
            // new budgets alone (whole `aes128::decrypt_block`)
            (Emu, 5_389_681_588),
            // #53 raised Interp by its differential η report's budget
            // alone (2_800_000)
            // #25 raised Emu, Interp, Query, Egraph, Compile, Lift, Core and
            // LiftIr by its lifted `--opt` energy test's budget alone
            // #2000 raised Parse, Compile and Core by its example-run sweep's
            // raise alone (scoped/sha2.rc and scoped/aes.rc), and #2020 Core
            // (scoped/recursive_params.rc and scoped/recursive_fns.rc)
            // #2005 raised Compile by that sweep's raise alone (the aes.rc
            // block run lines)
            // #2009 raised Emu, Interp, Query, Egraph, Parse, Compile and Child
            // by its `std/fft.rc` sweep's budget alone
            // #2022 raised Emu, Parse, Compile and Core by the raises of its
            // example-run sweep (scoped/ekf_q16.rc), its native C sweep
            // (Parse) and its AUV tick (one EKF step on the core) alone
            // #2046 and #2056 raised Emu, Interp, Parse, Compile and Child
            // by its `spec/apps/grid_phasor.rc` frames' budget alone
            // #2055 raised Parse, Compile and Core by the raises of its
            // example-run sweep and its native C sweep (Parse) alone
            // (scoped/poly1305.rc and scoped/aead.rc), and Emu, Interp,
            // Egraph, Parse, Compile and Child by its `std/poly1305.rc` and
            // `std/aead.rc` test's budget alone
            (Interp, 849_990_210),
            (Query, 3_020_800_000),
            (Egraph, 10_312_700),
            (Parse, 161_644_851),
            (Compile, 2_057_366_634),
            (Lift, 800_100),
            (Deflate, 1_400_000),
            (Extern, 2_200_000),
            (Core, 93_605_971),
            (Route, 110_000_000),
            (Sweep, 27_000_000),
            (LiftIr, 1_125_500_000),
            (SmtIr, 730_000_000),
            (Bank, 1_200_000),
            (Deck, 150_000_000),
            (DeckScan, 45_000_000),
            (Child, 1_590),
        ],
    ),
];

/// The declared budget of the test `name`.
pub fn declared(name: &str) -> Option<Work> {
    let (_, b) = BUDGETS.iter().find(|(n, _)| *n == name)?;
    let mut w = Work::default();
    for (u, n) in *b {
        w.0[*u as usize] = *n;
    }
    Some(w)
}

/// Start the budget of the test `name` (its function's name).
pub fn start(name: &'static str) -> Budget {
    let limit = declared(name)
        .unwrap_or_else(|| panic!("{name}: no budget in recant_meter_budgets::BUDGETS"));
    Budget::start_with(name, limit)
}

/// Start the budget of the enclosing test function, named by its path:
/// `let _budget = recant_meter_budgets::budget!();` as its first line.
#[macro_export]
macro_rules! budget {
    () => {{
        fn here() {}
        let path = ::std::any::type_name_of_val(&here);
        let path = path.strip_suffix("::here").expect("a function path");
        $crate::start(path.rsplit("::").next().expect("a name"))
    }};
}
