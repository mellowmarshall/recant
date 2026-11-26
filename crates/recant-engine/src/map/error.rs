//! Why the mapper refuses a program.

use std::fmt;

/// An R-MIR form that the mapper does not map.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unsupported {
    /// A call of a procedure that is already on the call stack.
    Recursion,
    /// `EXCH` or `MXOR`: the PE has no data memory.
    Memory,
    /// `park`, `wake`, `burn` or `unburn`: register park flags are static
    /// configuration, not instructions.
    Park,
    /// A call or uncall inside an `if` arm: a guarded arm runs on every
    /// iteration, and a callee's code is not guarded.
    GuardedCall,
}

/// Why a program does not map.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MapError {
    /// A procedure reached from `main` is not straight-line code, structured
    /// `if`s and counted fixed-bound loops (an unbounded loop, or another
    /// block layout).
    Control {
        /// The procedure.
        proc: String,
    },
    /// An `if` join assertion, `local`/`for` zero check, or counted loop
    /// entry assertion is not statically proved: the mapper does not map it.
    Assert {
        /// The procedure.
        proc: String,
    },
    /// A value is read that is not live (not yet defined, or already
    /// consumed), or an `end` or a call argument list does not hold store
    /// variable `i` in register `r(i + 1)`.
    Order {
        /// The procedure.
        proc: String,
    },
    /// A form the mapper does not map.
    Unsupported(Unsupported),
    /// The variables, constants and peak temporaries need more than the
    /// 31 writable registers of a PE (on a cluster: of one of its PEs).
    Registers {
        /// Store variables.
        vars: usize,
        /// Distinct non-zero literals.
        consts: usize,
        /// Peak temporary depth.
        temps: usize,
    },
    /// The code is longer than [`super::MAX_OPS`] slots: the selector
    /// stops at the first operation and the walk at the first instruction
    /// or call that passes it, and `close` checks the padded iteration.
    TooLong {
        /// At least this many slots (the code so far, or the padded
        /// iteration).
        ops: usize,
    },
    /// The lanes, records or received variables are not a shape the
    /// mapper places.
    Shape(String),
}

impl fmt::Display for MapError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MapError::Control { proc } => {
                write!(
                    f,
                    "{proc}: not straight-line code, structured ifs and counted loops"
                )
            }
            MapError::Assert { proc } => {
                write!(f, "{proc}: an assertion not statically proved")
            }
            MapError::Order { proc } => write!(f, "{proc}: a value not live or out of store order"),
            MapError::Unsupported(u) => write!(f, "unsupported: {u:?}"),
            MapError::Registers {
                vars,
                consts,
                temps,
            } => write!(
                f,
                "{vars} variables + {consts} constants + {temps} temporaries exceed 31 registers"
            ),
            MapError::TooLong { ops } => {
                write!(
                    f,
                    "iteration of at least {ops} slots (max {})",
                    super::MAX_OPS
                )
            }
            MapError::Shape(m) => write!(f, "shape: {m}"),
        }
    }
}

impl std::error::Error for MapError {}
