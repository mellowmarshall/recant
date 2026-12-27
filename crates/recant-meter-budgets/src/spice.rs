//! Work budgets for `recant-spice` tests.

use super::Entry;
use recant_meter::Unit::*;

pub(super) const ENTRIES: &[Entry] = &[
    // Tier 2
    (
        "tier2_constant_load_holds_lock_and_balances",
        &[(Bank, 120_000)],
    ),
    // one Sweep per rail replay of 1,536 cycles (#774 Gate 3b)
    (
        "tier2_gate3b_step0b_fix8_gate2_closed_loop_pins",
        &[(Sweep, 1_600)],
    ),
];
