//! Work budgets for `recant-workloads` tests.

use super::Entry;
use recant_meter::Unit::*;

pub(super) const ENTRIES: &[Entry] = &[
    // Tier 2
    (
        "tier2_gnu_gzip_decodes_deflater_output",
        &[(Deflate, 1_100_000), (Extern, 1_700_000)],
    ),
];
