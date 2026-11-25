//! The 2LAL logic stages (SE) of each operation class: the unit the
//! ledger prices ([`crate::prices::Prices::se`], one #20 prefix-slice
//! stage per cycle with its copies' share) and the tank trace loads.
//!
//! The counts are [I] (the engine's units are not designed): one stage
//! per bit per level, a word 32 bits; a class's latency
//! ([`crate::timing::latency`]) is the level count of its unit here. A carry-propagate adder is one
//! measured pass, `e_dp` of the stage-2 composition: W·L·stages = 32 ×
//! 7/4 × 9 = 504 SE ([`ADDER_SE`]; `prices` checks it against the
//! table), its 7 levels the 32-bit prefix tree's [SIM on I]. The
//! multipliers are their partial products, their reduction (5 SE per full
//! adder) and the final adder; `MULHX` adds its XOR level. A move is its
//! word's stages over the link hop or the port crossing, one word per
//! level ([`HOP_TICKS`], [`PORT_TICKS`], [I]).
//! Priced at the measured stage, every figure built on these counts is
//! [SIM on I].

use crate::counters::Crossing;
use crate::op::Class;
use crate::timing::{HOP_TICKS, PORT_TICKS};

/// Bits of a word.
pub const WORD: u64 = 32;

/// One 32-bit adder pass: W·L·stages of the #20 slice (module docs).
pub const ADDER_SE: u64 = 504;

/// A word moved into a link latch: its stage and the hop's.
pub const LINK_SE: u64 = WORD * (1 + HOP_TICKS);

/// A word across an edge port's converter stage.
pub const PORT_SE: u64 = WORD * PORT_TICKS;

/// The SE of one issued operation of `class`; a move by its crossing
/// (`None`: a word taken from a link latch, counted where it was sent).
pub fn se(class: Class, crossing: Option<Crossing>) -> u64 {
    match class {
        Class::Nop => 0,
        Class::Xor => WORD,
        Class::Logic => 2 * WORD,
        Class::Wire => WORD,
        Class::Cswap => WORD,
        Class::Adder => ADDER_SE,
        Class::Mul => 528 + 528 * 5 + ADDER_SE,
        Class::MulHigh => 1024 + 1024 * 5 + ADDER_SE + WORD,
        Class::Move => match crossing {
            Some(Crossing::Link) => LINK_SE,
            Some(Crossing::PortIn | Crossing::PortOut) => PORT_SE,
            None => 0,
        },
    }
}

/// The SE of `class`'s unit in a PE that clocks every unit every cycle
/// (`assume pe-units`): one unit per class, one multiplier of `MULHX`'s
/// size for `MAC`, `MSUB` and `MULHX`, a move unit of the larger of a
/// link and a port word. `None`: no unit of its own.
pub fn unit_se(class: Class) -> Option<u64> {
    match class {
        Class::Nop | Class::Mul => None,
        Class::Xor | Class::Logic | Class::Wire | Class::Cswap | Class::Adder => {
            Some(se(class, None))
        }
        Class::MulHigh => Some(se(Class::MulHigh, None)),
        Class::Move => Some(LINK_SE.max(PORT_SE)),
    }
}

/// The SE one PE clocks per cycle with every unit clocked.
pub fn pe_cycle_se() -> u64 {
    Class::ALL.iter().filter_map(|&c| unit_se(c)).sum()
}
