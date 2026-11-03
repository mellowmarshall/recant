//! Why a function does not lift.

use std::fmt;

/// Why a function does not lift. Every refusal names the function and,
/// where there is one, the IR line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// The IR text has no `define` of the function.
    NoFunction(String),
    /// The text is not LLVM IR the parser can read.
    Syntax {
        /// The function.
        func: String,
        /// The line (1-based).
        line: usize,
        /// What is wrong.
        msg: String,
    },
    /// A construct outside the subset: an instruction, a type, a call, an
    /// operand.
    Unsupported {
        /// The function.
        func: String,
        /// The line (1-based).
        line: usize,
        /// The construct, e.g. ``instruction `load` `` or ``type `i64` ``.
        construct: String,
    },
    /// Control flow the structuring does not take (a loop of more than one
    /// block, a return inside a branch, too much duplication).
    Unstructured {
        /// The function.
        func: String,
        /// What is wrong.
        msg: String,
    },
    /// A loop whose body is not a sequence of reversible in-place updates.
    NotInPlace {
        /// The function.
        func: String,
        /// The line (1-based).
        line: usize,
        /// What is wrong.
        msg: String,
    },
    /// The lifted program failed recant-syntax's or R-MIR's check: a bug
    /// in the lifter.
    Internal(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::NoFunction(n) => write!(f, "no function `{n}` in the IR"),
            Error::Syntax { func, line, msg } => write!(f, "`{func}` line {line}: {msg}"),
            Error::Unsupported {
                func,
                line,
                construct,
            } => write!(
                f,
                "`{func}` line {line}: unsupported {construct}: the lifter takes scalar, memory-free integer code"
            ),
            Error::Unstructured { func, msg } => {
                write!(f, "`{func}`: unstructured control flow: {msg}")
            }
            Error::NotInPlace { func, line, msg } => write!(
                f,
                "`{func}` line {line}: loop is not a reversible in-place update: {msg}"
            ),
            Error::Internal(m) => write!(f, "internal lifter error: {m}"),
        }
    }
}

impl std::error::Error for Error {}
