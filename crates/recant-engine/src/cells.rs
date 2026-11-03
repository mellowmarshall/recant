//! How a PE operation maps to S2LAL cells, and the per-cell numbers the
//! energy and tank estimates use.
//!
//! The per-cell numbers are MEASURED: the #88 S2LAL cell library results
//! (ngspice on the calibrated ASAP7 cards, LVT, 0.7 V, 1000 ps ramps,
//! buffer load; table "Clock-supply efficiency needed" of the report on
//! issue #15, PR #121). The cell counts per operation are ESTIMATES of a
//! datapath not yet designed: one quad-rail two-input gate per bit for a
//! one-level XOR, a parallel-prefix adder for the carry classes, array
//! multipliers for the multiply classes. A quad-rail word is 32 cells of
//! each kind.

use crate::op::{Class, Op};
use crate::timing::HOP_TICKS;

/// Supply of the measured cells, volts.
pub const VDD_V: f64 = 0.7;
/// Ramp time of the measured cells, seconds.
pub const RAMP_S: f64 = 1000e-12;

/// A measured S2LAL cell: energy the clocks deliver per operation (D) and
/// energy dissipated per operation (E), attojoules.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cell {
    /// Name in the #88 report.
    pub name: &'static str,
    /// Delivered by the clocks per operation (aJ).
    pub delivered_aj: f64,
    /// Dissipated per operation (aJ).
    pub dissipated_aj: f64,
}

/// The buffer (one level of wire re-buffering).
pub const BUFFER: Cell = Cell {
    name: "buffer",
    delivered_aj: 230.69,
    dissipated_aj: 6.76,
};
/// The quad-rail AND (the two-input gate).
pub const GATE: Cell = Cell {
    name: "and",
    delivered_aj: 328.19,
    dissipated_aj: 11.03,
};
/// The forward/reverse latch pair: one register bit for one cycle.
pub const LATCH: Cell = Cell {
    name: "latch",
    delivered_aj: 543.79,
    dissipated_aj: 18.02,
};
/// The Fredkin cell (CSWAP, one bit).
pub const CSWAP: Cell = Cell {
    name: "cswap",
    delivered_aj: 1336.42,
    dissipated_aj: 68.69,
};
/// The conventional CMOS inverter of the same devices, FO1, α = ¼, at the
/// same cycle time: the baseline of the #88 ratios (aJ per operation).
pub const CMOS_FO1_AJ: f64 = 37.11;

/// The capacitance a cell's clocks drive, C = 2·D / V² (farads): the clocks
/// deliver ½·C·V² per charged node. An ESTIMATE derived from the measured D.
pub fn clock_load_f(cell: Cell) -> f64 {
    2.0 * cell.delivered_aj * 1e-18 / (VDD_V * VDD_V)
}

/// Cells per operation: (buffers, gates, Fredkin cells). ESTIMATES.
pub fn cells(op: Op) -> (u32, u32, u32) {
    let word = 32;
    match op {
        Op::Swap { .. } => (2 * word, 0, 0),
        Op::Send { .. } | Op::Unsend { .. } => (word * (1 + HOP_TICKS as u32), 0, 0),
        // the word was charged where it was sent; its register write is
        // in the register refresh
        Op::Recv { .. } | Op::Unrecv { .. } => (0, 0, 0),
        _ => class_cells(op.class()),
    }
}

/// Cells of a class's representative operation (one word). ESTIMATES:
/// adder 13 gates per bit (propagate/generate, five prefix levels, sum);
/// low-half multiplier with accumulate 528 partial products + 528 full
/// adders of 5 gates + the adder; full multiplier 1024 + 1024 · 5 + the
/// adder + the XOR.
pub fn class_cells(class: Class) -> (u32, u32, u32) {
    let word = 32;
    match class {
        Class::Nop => (0, 0, 0),
        Class::Xor => (0, word, 0),
        Class::Logic => (0, 2 * word, 0),
        Class::Wire | Class::Move => (word, 0, 0),
        Class::Cswap => (0, 0, word),
        Class::Adder => (0, 13 * word, 0),
        Class::Mul => (0, 528 + 528 * 5 + 13 * word, 0),
        Class::MulHigh => (0, 1024 + 1024 * 5 + 13 * word + word, 0),
    }
}

/// The clock load of one operation (farads). ESTIMATE.
pub fn op_load_f(op: Op) -> f64 {
    let (b, g, c) = cells(op);
    f64::from(b) * clock_load_f(BUFFER)
        + f64::from(g) * clock_load_f(GATE)
        + f64::from(c) * clock_load_f(CSWAP)
}

/// The energy one operation dissipates (joules). ESTIMATE.
pub fn op_energy_j(op: Op) -> f64 {
    let (b, g, c) = cells(op);
    1e-18
        * (f64::from(b) * BUFFER.dissipated_aj
            + f64::from(g) * GATE.dissipated_aj
            + f64::from(c) * CSWAP.dissipated_aj)
}

/// The clock load of one live register for one cycle: 32 latch pairs
/// (farads). ESTIMATE.
pub fn register_load_f() -> f64 {
    32.0 * clock_load_f(LATCH)
}

/// Energy to move one word across the CMOS ↔ adiabatic boundary, joules:
/// 32 bits, each about 4 CMOS inverter operations (the converter's sense
/// latch and the FIFO cell) plus, inward, an adiabatic driver buffer.
/// ESTIMATE on the measured per-cell numbers, and a LOWER BOUND: it leaves
/// out the FIFO's storage, clocking and control, which Yin & Stan's
/// simulated array shows can dominate (#2 §3).
pub fn boundary_word_j(inward: bool) -> f64 {
    let cmos = 4.0 * CMOS_FO1_AJ;
    let adiabatic = if inward { BUFFER.dissipated_aj } else { 0.0 };
    32.0 * (cmos + adiabatic) * 1e-18
}
