//! The stack of a procedure proved for every call depth (#144), as the
//! PISA-T encoding ([`crate::pisa`]) holds it in a machine
//! ([`crate::pisa::Mach::stack`]).

use crate::pisa_word::Val;
use std::collections::BTreeMap;

/// The stack of a procedure proved for every call depth: the stack
/// pointer `reg` holds the offset from a free base (a `(_ BitVec 32)`
/// term), and the data words at base + k are `words[k]` (the rest 0). The
/// absolute data words stay in [`crate::pisa::Mach::mem`], up to `frame`, which lies
/// below the base.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stack {
    /// The stack pointer register.
    pub reg: u32,
    /// The base.
    pub base: String,
    /// The highest absolute data address the code may use.
    pub frame: u32,
    /// The words at base + k that may differ from 0, by k.
    pub words: BTreeMap<u32, Val>,
}
