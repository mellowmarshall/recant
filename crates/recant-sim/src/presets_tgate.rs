// GENERATED from crates/recant-spice/tests/data/tgate_tau.tsv by crates/recant-spice (recant-tau); do not edit
//! The τ_stage of [`crate::presets::ASAP7`] from the T-gate sweep (issue #94):
//! the 1-fin TG of `DFFHQNx1` with its extracted contacts, on the LVT TT cards
//! with their own fitted shifts, at 25 °C and Vdd 0.7 V, driving one S2LAL
//! buffer (3 one-fin gates, no wire capacitance).

/// Lowest on-resistance over the signal swing (Ω).
pub const TG_R_ON_MIN_OHM: f64 = 5291.582;

/// Highest on-resistance over the signal swing (Ω).
pub const TG_R_ON_MAX_OHM: f64 = 9507.809;

/// The load of one stage (F).
pub const STAGE_LOAD_F: f64 = 3.21589e-16;

/// τ_stage at the lowest on-resistance (s).
pub const TAU_STAGE_LOW_S: f64 = TG_R_ON_MIN_OHM * STAGE_LOAD_F;

/// τ_stage at the highest on-resistance (s).
pub const TAU_STAGE_HIGH_S: f64 = TG_R_ON_MAX_OHM * STAGE_LOAD_F;
