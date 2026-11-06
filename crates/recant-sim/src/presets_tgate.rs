// GENERATED from crates/recant-spice/tests/data/tgate_tau.tsv by crates/recant-spice (recant-tau); do not edit
//! The device part of the stage time constant of [`crate::presets::ASAP7`]
//! from the T-gate sweep (issue #94): the 1-fin TG of `DFFHQNx1` with its
//! extracted contacts, on the LVT TT cards with their own fitted shifts, at
//! 25 °C, driving one S2LAL buffer (3 one-fin gates) plus its own
//! output capacitance and the node's cell-internal extracted capacitance.
//! NO wiring between stages (#17).

/// The supply the values were taken at (V).
pub const VDD_V: f64 = 0.7;

/// Lowest on-resistance over the signal swing (Ω).
pub const TG_R_ON_MIN_OHM: f64 = 5291.582;

/// Highest on-resistance over the signal swing (Ω).
pub const TG_R_ON_MAX_OHM: f64 = 9507.809;

/// The fan-out gates of one stage (F).
pub const STAGE_GATES_F: f64 = 3.21589e-16;

/// The TG's own capacitance on its output node, largest over the swing (F).
pub const TG_DEVICE_F: f64 = 4.353582e-17;

/// The output node's extracted capacitance inside the cell (F).
pub const CELL_NET_F: f64 = 4.412629e-16;

/// The load of one stage, without wiring between stages (F).
pub const STAGE_LOAD_F: f64 = STAGE_GATES_F + TG_DEVICE_F + CELL_NET_F;

/// Device τ_stage at the lowest on-resistance (s).
pub const TAU_STAGE_LOW_S: f64 = TG_R_ON_MIN_OHM * STAGE_LOAD_F;

/// Device τ_stage at the highest on-resistance (s).
pub const TAU_STAGE_HIGH_S: f64 = TG_R_ON_MAX_OHM * STAGE_LOAD_F;
