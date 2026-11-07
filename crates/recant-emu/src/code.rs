//! Program memory decoded once (#282). A step fetches the instruction at
//! the PC by the canonical [`decode`] of its word; no instruction writes
//! program memory, so a run that keeps the words' decodings in a table
//! fetches the same instruction at every step. [`crate::step::run_code`]
//! runs from the table only when the machine's program memory is exactly
//! the words the table was made of.

use crate::encoding::decode;
use crate::isa::Instr;

/// Program words and their decodings, index for index.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Code {
    words: Vec<u32>,
    instrs: Vec<Instr>,
}

impl Code {
    /// The table of program memory `prog`.
    pub fn new(prog: &[u32]) -> Code {
        Code {
            words: prog.to_vec(),
            instrs: prog.iter().map(|w| decode(*w)).collect(),
        }
    }

    /// Is this the table of program memory `prog`, word for word?
    pub fn is_of(&self, prog: &[u32]) -> bool {
        self.words == prog
    }

    /// `decode` of the word at `pc`; `None` past the end.
    pub(crate) fn at(&self, pc: u32) -> Option<Instr> {
        self.instrs.get(pc as usize).copied()
    }
}
