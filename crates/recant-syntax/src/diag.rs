//! Diagnostics: a position, a stable code and a message.

use std::fmt;

/// A source position: 1-based line and column (columns count characters).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Pos {
    /// The line.
    pub line: u32,
    /// The column.
    pub col: u32,
}

impl fmt::Display for Pos {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.line, self.col)
    }
}

/// What went wrong. Syntax codes come from the recognizer; the others are
/// the static well-formedness rules of the core (`wf` in core.bend), each
/// with the core rule it stands for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Code {
    /// A character that starts no token.
    BadCharacter,
    /// A number that is malformed or does not fit in 32 bits.
    BadLiteral,
    /// The tokens do not match the grammar.
    Syntax,
    /// The program nests more grammar productions deep, or chains more
    /// operators, than `engine::MAX_DEPTH`.
    TooDeep,
    /// A name declared twice, or two procedures with one name.
    Duplicate,
    /// No procedure named `main`.
    NoMain,
    /// A variable that is not declared (R-BND: `vars_in`, `lt(x, n)`).
    Undeclared,
    /// An update whose expression reads its own variable (R-CHK: `occurs`).
    SelfUpdate,
    /// A swap of a variable with itself (R-SWAP: `x ^= x` fails R-CHK).
    SelfSwap,
    /// A call or uncall of a procedure that is not in the table (R-WF:
    /// `lt(p, np)`).
    UnknownProcedure,
}

impl Code {
    /// The code's stable name, as printed.
    pub const fn name(self) -> &'static str {
        match self {
            Code::BadCharacter => "bad-character",
            Code::BadLiteral => "bad-literal",
            Code::Syntax => "syntax",
            Code::TooDeep => "too-deep",
            Code::Duplicate => "duplicate",
            Code::NoMain => "no-main",
            Code::Undeclared => "undeclared",
            Code::SelfUpdate => "self-update",
            Code::SelfSwap => "self-swap",
            Code::UnknownProcedure => "unknown-procedure",
        }
    }
}

/// One diagnostic.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    /// Where.
    pub pos: Pos,
    /// What kind.
    pub code: Code,
    /// The explanation.
    pub message: String,
}

impl Diagnostic {
    pub(crate) fn new(pos: Pos, code: Code, message: impl Into<String>) -> Self {
        Diagnostic {
            pos,
            code,
            message: message.into(),
        }
    }
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}: {}", self.pos, self.code.name(), self.message)
    }
}
