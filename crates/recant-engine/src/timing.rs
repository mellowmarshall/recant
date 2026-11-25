//! Timing in ticks of the 8-phase S2LAL power clock.
//!
//! A tick is one clock phase; one logic level of S2LAL adds one tick of
//! latency (Frank, arXiv:2009.00448 §III.C, as implemented in
//! `crates/recant-spice/src/s2lal.rs`), and a cycle is 8 ticks. A PE issues
//! at most one operation per cycle, at the cycle's first tick, and every
//! level accepts a new operand each cycle, so a deep unit is a pipeline:
//! its latency is its depth in levels, its issue interval one cycle.
//!
//! Every latency here except [`TICKS_PER_CYCLE`] is an ESTIMATE of the
//! logic depth (levels) of the unit, not a measurement: only single cells
//! are measured so far (#88). The model checks every schedule against
//! these numbers, so a change here shows up as a timing fault in a mapped
//! kernel, not as a silent change of results.

use crate::op::Class;

/// Ticks per power-clock cycle (8-phase S2LAL, #2 §4.3), from the clock
/// definition of the measured cells.
pub const TICKS_PER_CYCLE: u64 = recant_spice::clocks::TICKS as u64;

/// Supply of the #88 S2LAL cell measurements (LVT, report on #15, PR
/// #121), volts: the parked-configuration retention estimate's cycle.
pub const VDD_V: f64 = 0.7;

/// Ramp time of the #88 cell measurements, seconds: with [`VDD_V`] the
/// cycle the parked-configuration retention estimate counts in.
pub const RAMP_S: f64 = 1000e-12;

/// Ticks a word needs to cross one mesh link to a neighbour's input
/// latch: one buffer level on a short wire. ESTIMATE.
pub const HOP_TICKS: u64 = 1;

/// Ticks a word needs to cross the CMOS ↔ adiabatic boundary at an edge
/// port (the converter stage). ESTIMATE.
pub const PORT_TICKS: u64 = 2;

/// Logic depth of each operation class in ticks (its result is valid this
/// many ticks after issue). ESTIMATES: one level for a gate or a buffer
/// (the measured cells are one level each, #88), a parallel-prefix adder
/// for the carry classes, and a multiplier tree plus the adder for the
/// multiply classes.
pub fn latency(class: Class) -> u64 {
    match class {
        Class::Nop => 0,
        Class::Xor | Class::Wire | Class::Cswap | Class::Move => 1,
        Class::Logic => 2,
        Class::Adder => 7,
        Class::Mul | Class::MulHigh => 24,
    }
}

/// The first tick of cycle `cycle`.
pub fn tick(cycle: u64) -> u64 {
    cycle * TICKS_PER_CYCLE
}
