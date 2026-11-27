//! Work budgets for `recant-layout` tests.

use super::Entry;
use recant_meter::Unit::*;

pub(super) const ENTRIES: &[Entry] = &[
    // Tier 2
    (
        "tier2_placed_and_routes_in_two_rows",
        &[(Route, 11_000_000)],
    ),
    ("tier2_placed_or_routes_in_two_rows", &[(Route, 7_300_000)]),
    (
        "tier2_placed_latch_routes_in_four_rows",
        &[(Route, 68_000_000)],
    ),
];
