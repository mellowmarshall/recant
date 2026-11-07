// GENERATED from crates/recant-spice/tests/data/tgate_tau.tsv and crates/recant-spice/tests/data/wire_nets.tsv and crates/recant-spice/tests/data/cmos_caps.tsv by crates/recant-spice (recant-tau); do not edit
//! The stage time constant of [`crate::presets::ASAP7`]: the device part
//! from the T-gate sweep (issue #94), the 1-fin TG of `DFFHQNx1` with its
//! extracted contacts, on the LVT TT cards with their own fitted shifts, at
//! 25 °C, driving one S2LAL buffer (3 one-fin gates) plus its own
//! output capacitance and the node's cell-internal extracted capacitance;
//! and the interconnect terms (issue #17, `recant_spice::wire_preset`): the
//! 2LAL buffer's output wire from Baseline A's routed fan-out-1 nets (OpenRCX
//! SPEF, median and 90th percentile) times the 2LAL length scale
//! 1.3093–1.4142 (`recant_spice::lal2_wire`), and the total k_C against the
//! CMOS cells measured on their PEX netlists.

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
pub const WIRE_MEDIAN_F: f64 = 1.489350193934062e-16;

/// The same wire's resistance (Ω).
pub const WIRE_MEDIAN_OHM: f64 = 118.86965677393994;

/// The 2LAL stage's output wire on the 90th-percentile routed net: capacitance (F).
pub const WIRE_P90_F: f64 = 8.294744380980044e-16;

/// The same wire's resistance (Ω).
pub const WIRE_P90_OHM: f64 = 290.6074520388285;

/// The wire part of τ_stage at the lowest on-resistance with the median wire (s):
/// the Elmore term the wire adds, `R_on C_w + R_w (C_w / 2 + C_gates)`.
pub const TAU_STAGE_WIRE_LOW_S: f64 = 8.351809691625309e-13;

/// The wire part of τ_stage at the highest on-resistance with the 90th-percentile wire (s).
pub const TAU_STAGE_WIRE_HIGH_S: f64 = 8.100466414205364e-12;

/// The lowest total k_C (2LAL over CMOS data-path capacitance per logical bit:
/// gates, device, in-cell and wire) over the buffer and the AND, median and
/// 90th-percentile nets (`recant_spice::wire_preset`).
pub const K_C_TOTAL_LOW: f64 = 1.78517782566556;

/// The highest total k_C over the same.
pub const K_C_TOTAL_HIGH: f64 = 2.5114596813637937;
