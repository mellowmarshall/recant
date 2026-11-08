//! Value lifetimes and charge states, for the charge checker (#11).
//!
//! Every link passes all live values, so a value lives inside one block:
//! from its definition (the block's head or an instruction) to the one
//! place that consumes it (an instruction or the block's tail). Between the
//! two it is [`Charge::Live`]; after its consumer it is [`Charge::Clean`]:
//! its word moved into the consumer's result and its own wire holds zero.
//! These are the two states of a value's wire. A park flag (park,
//! null-zero, #315) is a property of the word a value holds, carried by
//! the interpreter's store (`interp::Cell`), not a charge state here;
//! `crate::park` checks the flags statically (slice 1 of #11).

/// A place in a block.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Pos {
    /// The head link.
    Head,
    /// The i-th instruction.
    Instr(usize),
    /// The tail link.
    Tail,
}

/// Where a value is defined and where it is consumed (its last use).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lifetime {
    /// The block (an index into the procedure's blocks).
    pub block: usize,
    /// The definition.
    pub def: Pos,
    /// The consumer.
    pub last_use: Pos,
}

/// The charge state of a value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Charge {
    /// Defined and not yet consumed: the value holds its word.
    Live,
    /// Consumed: the word moved on and the value is zero.
    Clean,
}

impl Lifetime {
    /// The value's charge state just after `at` in block `block`; `None`
    /// before its definition or in another block, where it does not exist.
    pub fn charge(&self, block: usize, at: Pos) -> Option<Charge> {
        if block != self.block || at < self.def {
            None
        } else if at < self.last_use {
            Some(Charge::Live)
        } else {
            Some(Charge::Clean)
        }
    }
}
