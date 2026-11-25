//! Timing in ticks of the 8-phase 2LAL power clock.
//!
//! A tick is one clock phase, and one level is one tick, as
//! `recant_spice::lal2_chain` defines it: a signal of level `k` is the
//! output of a stage on `φ_k` and rises in tick `k`. A cycle is 8 ticks.
//! A PE issues at most one operation per cycle, at the cycle's first
//! tick, and every level accepts a new operand each cycle, so a deep unit
//! is a pipeline: its latency is the level count of its unit
//! (`stages.rs`), its issue interval one cycle.
//!
//! Provenance of each latency: the gate, buffer and adder classes are
//! [SIM on I] (the levels of the simulated #20 2LAL stages, composed into
//! units that are not designed); the multipliers, the move, the hop and
//! the port are [I] (no deck simulates them). The model checks every
//! schedule against these numbers, so a change here shows up as a timing
//! fault in a mapped kernel, not as a silent change of results.

use crate::op::Class;

/// Ticks per power-clock cycle (8-phase 2LAL, #2 §4.3), from the clock
/// definition of the #20 decks.
pub const TICKS_PER_CYCLE: u64 = recant_spice::clocks::TICKS as u64;

/// Supply of the #88 S2LAL cell measurements (LVT, report on #15, PR
/// #121), volts: the parked-configuration retention estimate's cycle.
pub const VDD_V: f64 = 0.7;

/// Ramp time of the #88 cell measurements, seconds: with [`VDD_V`] the
/// cycle the parked-configuration retention estimate counts in.
pub const RAMP_S: f64 = 1000e-12;

/// Ticks a word needs to cross one mesh link to a neighbour's input
/// latch: one buffer level on a short wire. [I]
pub const HOP_TICKS: u64 = 1;

/// Ticks a word needs to cross the CMOS ↔ adiabatic boundary at an edge
/// port (the converter stage): two levels. [I]
pub const PORT_TICKS: u64 = 2;

/// Levels of the multipliers' partial-product reduction tree: 8 levels
/// of carry-save adders, each a full adder of 2 levels. [I]
pub const CSA_LEVELS: u64 = 8;

/// Level count of each operation class in ticks (its result is valid this
/// many ticks after issue):
///
/// - `Xor`, `Wire`, `Cswap`: one level, `Logic` two [SIM on I];
/// - `Adder`: the levels of a 32-bit prefix tree
///   (`recant_energy::calibrate::WORD_LEVELS`) [SIM on I];
/// - `Mul`: one partial-product level, [`CSA_LEVELS`] carry-save levels of
///   2 levels each and the adder [I];
/// - `MulHigh`: `Mul` and its XOR level (`stages.rs`) [I];
/// - `Move`: the move's own level [I] ([`HOP_TICKS`], [`PORT_TICKS`] after).
pub fn latency(class: Class) -> u64 {
    match class {
        Class::Nop => 0,
        Class::Xor | Class::Wire | Class::Cswap | Class::Move => 1,
        Class::Logic => 2,
        Class::Adder => recant_energy::calibrate::WORD_LEVELS as u64,
        Class::Mul => 1 + 2 * CSA_LEVELS + latency(Class::Adder),
        Class::MulHigh => latency(Class::Mul) + 1,
    }
}

/// The first tick of cycle `cycle`.
pub fn tick(cycle: u64) -> u64 {
    cycle * TICKS_PER_CYCLE
}
