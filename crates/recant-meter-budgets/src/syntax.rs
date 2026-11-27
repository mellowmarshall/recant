//! Work budgets for `recant-syntax` tests.

use super::Entry;
use recant_meter::Unit::*;

pub(super) const ENTRIES: &[Entry] = &[
    // Tier 2
    ("tier2_long_flat_body", &[(Parse, 1_100_000)]),
    ("tier2_mutated_examples", &[(Parse, 1_300_000)]),
];
