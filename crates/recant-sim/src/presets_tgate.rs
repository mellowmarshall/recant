// GENERATED from crates/recant-spice/tests/data/tgate_tau.tsv and crates/recant-spice/tests/data/wire_nets.tsv by crates/recant-spice (recant-tau); do not edit
//! The stage time constant of [`crate::presets::ASAP7`]: the device part
//! from the T-gate sweep (issue #94), the 1-fin TG of `DFFHQNx1` with its
//! extracted contacts, on the LVT TT cards with their own fitted shifts, at
//! 25 °C, driving one S2LAL buffer (3 one-fin gates) plus its own
//! output capacitance and the node's cell-internal extracted capacitance;
//! and the wire part (issue #17): the 2LAL buffer's output wire from
//! crates/recant-spice/tests/data/wire_nets.tsv (Baseline A's routed fan-out-1 nets,
//! OpenRCX SPEF, median and 90th percentile) times the 2LAL length scale
//! 1.0954 (`recant_spice::lal2_wire`), with the stage's gates at its far end.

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

/// The 2LAL stage's output wire on the median routed net: capacitance (F).
pub const WIRE_MEDIAN_F: f64 = 1.2460797727754027e-16;

/// The same wire's resistance (Ω).
pub const WIRE_MEDIAN_OHM: f64 = 99.45349019058104;

/// The 2LAL stage's output wire on the 90th-percentile routed net: capacitance (F).
pub const WIRE_P90_F: f64 = 6.425081369716651e-16;

/// The same wire's resistance (Ω).
pub const WIRE_P90_OHM: f64 = 225.10356440603064;

/// The wire part of τ_stage at the lowest on-resistance with the median wire (s):
/// the Elmore term the wire adds, `R_on C_w + R_w (C_w / 2 + C_gates)`.
pub const TAU_STAGE_WIRE_LOW_S: f64 = 6.975528271980596e-13;

/// The wire part of τ_stage at the highest on-resistance with the 90th-percentile wire (s).
pub const TAU_STAGE_WIRE_HIGH_S: f64 = 6.2535509133423e-12;
