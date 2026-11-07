//! Program memory decoded once (#282). A step fetches the instruction at
//! the PC by the canonical [`decode`] of its word; no instruction writes
//! program memory, so a run that keeps the words' decodings in a table
//! fetches the same instruction at every step. [`crate::step::run_code`]
//! runs from the table only when the machine's program memory is exactly
//! the words the table was made of. An assembled program builds its table
//! at its first run ([`Lazy`]): the optimizer assembles many programs it
//! never runs, and a table built at each of those slowed it (#282).

use crate::encoding::decode;
use crate::isa::{Instr, Operands};

/// Program words and their decodings with their operands
/// ([`Instr::operands`]), index for index.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Code {
    words: Vec<u32>,
    instrs: Vec<(Instr, Operands)>,
}

impl Code {
    /// The table of program memory `prog`.
    pub fn new(prog: &[u32]) -> Code {
        Code {
            words: prog.to_vec(),
            instrs: prog
                .iter()
                .map(|w| {
                    let i = decode(*w);
                    (i, i.operands())
                })
                .collect(),
        }
    }

    /// Is this the table of program memory `prog`, word for word?
    pub fn is_of(&self, prog: &[u32]) -> bool {
        self.words == prog
    }

    /// `decode` of the word at `pc`, with its operands; `None` past the
    /// end.
    pub(crate) fn at(&self, pc: u32) -> Option<(Instr, Operands)> {
        self.instrs.get(pc as usize).copied()
    }
}

/// A program's [`Code`], built at its first [`Lazy::get`] and shared by
/// every run after it, on any thread. A copy starts without one and builds
/// its own, so a copy whose words are then changed never reads the
/// original's table.
#[derive(Default)]
pub struct Lazy(recant_meter::Once<Code>);

impl Lazy {
    /// The table of `prog`, built on the first call. A caller passes the
    /// same words each time; [`crate::step::run_code`] checks them anyway.
    pub fn get(&self, prog: &[u32]) -> &Code {
        self.0.get_or_init(|| Code::new(prog))
    }
}

impl Clone for Lazy {
    fn clone(&self) -> Lazy {
        Lazy::default()
    }
}

impl std::fmt::Debug for Lazy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Lazy")
    }
}
