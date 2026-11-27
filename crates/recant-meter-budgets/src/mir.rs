//! Work budgets for `recant-mir` tests.

use super::Entry;
use recant_meter::Unit::*;

pub(super) const ENTRIES: &[Entry] = &[
    // Tier 2
    (
        "tier2_accepted_generated_programs_never_stop_parked",
        &[(Interp, 66_000), (Parse, 2_200_000)],
    ),
    ("tier2_unsettled_summaries_are_refused", &[(Parse, 560_000)]),
];
