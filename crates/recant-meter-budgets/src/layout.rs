//! Work budgets for `recant-layout` tests.

use super::Entry;
use recant_meter::Unit::*;

pub(super) const ENTRIES: &[Entry] = &[
    // Tier 2
    ("tier2_placed_and_routes_in_two_rows", &[(Route, 1_500_000)]),
    ("tier2_placed_or_routes_in_two_rows", &[(Route, 1_300_000)]),
    (
        "tier2_placed_latch_routes_in_four_rows",
        &[(Route, 33_000_000)],
    ),
    (
        "tier2_two_level_and_places_two_columns",
        &[(Route, 23_000_000)],
    ),
];
