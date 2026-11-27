//! Work budgets for `recant-spice` tests.

use super::Entry;
use recant_meter::Unit::*;

pub(super) const ENTRIES: &[Entry] = &[
    // Tier 2
    (
        "tier2_constant_load_holds_lock_and_balances",
        &[(Bank, 120_000)],
    ),
    (
        "tier2_every_error_wave_of_the_margins_and_the_evens_is_periodic_too",
        &[(Deck, 19_000_000), (DeckScan, 430_000)],
    ),
    (
        "tier2_front_decks_are_the_measured_ones",
        &[(Deck, 35_000_000), (DeckScan, 32_000_000)],
    ),
    (
        "tier2_the_block_window_ends_steady_because_its_sources_run_one_wave_past_it",
        &[(Deck, 21_000_000), (DeckScan, 780_000)],
    ),
    (
        "tier2_one_wave_more_ends_the_window_steady_at_10_mhz",
        &[(Deck, 20_000_000), (DeckScan, 1_300_000)],
    ),
    (
        "tier2_the_code_window_holds_two_driven_inputs_off_at_10_mhz",
        &[(Deck, 18_000_000), (DeckScan, 1_200_000)],
    ),
    // one Sweep per rail replay (#774 Gate 3 Step 0 / 1.5 closed-loop sweeps)
    (
        "tier2_gate3_step0_closed_loop_gate2_back_test",
        &[(Sweep, 1_600)],
    ),
    (
        "tier2_gate3_step0_closed_loop_gate3_falsifiable",
        &[(Sweep, 8_040)],
    ),
    ("tier2_gate3_step1_5_sensitivity_pins", &[(Sweep, 25_600)]),
    // one Sweep per rail replay of 1,536 cycles (#774 Gate 3b)
    (
        "tier2_gate3b_step0b_fix8_gate2_closed_loop_pins",
        &[(Sweep, 1_600)],
    ),
    ("tier2_gate3b_falsifiability_pins", &[(Sweep, 32_000)]),
    ("tier2_gate3b_falsifiability_v_l_pins", &[(Sweep, 32_000)]),
    ("tier2_gate3b_coupled_vs_dc_only_pins", &[(Sweep, 16_000)]),
];
