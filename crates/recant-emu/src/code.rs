//! Program memory decoded once (#282). A step fetches the instruction at
//! the PC by the canonical [`decode`] of its word; no instruction writes
//! program memory, so a run that keeps the words' decodings in a table
//! fetches the same instruction at every step. [`crate::step::run_code`]
//! runs from the table only when the machine's program memory is exactly
//! the words the table was made of. An assembled program builds its table
//! at its first run ([`Lazy`]): the optimizer assembles many programs it
//! never runs, and a table built at each of those slowed it (#282).

use std::sync::Arc;

use crate::encoding::decode;
use crate::isa::{Instr, Operands, Reg};
use crate::machine::{Prog, Trap};

pub(crate) const WAKES_FWD: u8 = 1 << 0;
pub(crate) const WAKES_BWD: u8 = 1 << 1;
pub(crate) const PLAIN_BR0: u8 = 1 << 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Entry {
    pub(crate) instr: Instr,
    pub(crate) op_mask: u32,
    pub(crate) static_trap: Option<Trap>,
    pub(crate) flags: u8,
}

fn op_mask(ops: Operands) -> u32 {
    let mut mask = 0u32;
    for r in ops {
        mask |= 1u32 << r.index();
    }
    mask
}

fn static_trap(instr: Instr) -> Option<Trap> {
    match instr {
        Instr::Add { d, s } | Instr::Sub { d, s } | Instr::Xor { d, s } => {
            if d == Reg::ZERO {
                Some(Trap::TZero)
            } else if d == s {
                Some(Trap::TAlias)
            } else {
                None
            }
        }
        Instr::Neg { d }
        | Instr::Addi { d, .. }
        | Instr::Xori { d, .. }
        | Instr::Rotl { d, .. }
        | Instr::Rotr { d, .. }
        | Instr::Swapbr { d }
        | Instr::Park { d }
        | Instr::Wake { d }
        | Instr::Parkz { d }
        | Instr::Wakez { d } => (d == Reg::ZERO).then_some(Trap::TZero),
        Instr::Andx { d, a, b }
        | Instr::Orx { d, a, b }
        | Instr::Mac { d, a, b }
        | Instr::Sltux { d, a, b } => {
            if d == Reg::ZERO {
                Some(Trap::TZero)
            } else if d == a || d == b {
                Some(Trap::TAlias)
            } else {
                None
            }
        }
        Instr::Sllx { d, a, .. }
        | Instr::Srlx { d, a, .. }
        | Instr::Exch { d, a }
        | Instr::Mxor { d, a } => {
            if d == Reg::ZERO {
                Some(Trap::TZero)
            } else if d == a {
                Some(Trap::TAlias)
            } else {
                None
            }
        }
        Instr::Swap { a, b } => {
            if a == Reg::ZERO {
                Some(Trap::TZero)
            } else if a == b {
                Some(Trap::TAlias)
            } else if b == Reg::ZERO {
                Some(Trap::TZero)
            } else {
                None
            }
        }
        Instr::Cswap { c, a, b } => {
            if a == Reg::ZERO {
                Some(Trap::TZero)
            } else if a == b || c == a || c == b {
                Some(Trap::TAlias)
            } else if b == Reg::ZERO {
                Some(Trap::TZero)
            } else {
                None
            }
        }
        Instr::Halt
        | Instr::Illegal
        | Instr::Bnz { .. }
        | Instr::Cbnz { .. }
        | Instr::Bgtz { .. }
        | Instr::Cbgtz { .. }
        | Instr::Bra { .. }
        | Instr::Cbra { .. }
        | Instr::Burn { .. }
        | Instr::In { .. }
        | Instr::Out { .. } => None,
    }
}

fn is_plain(instr: Instr) -> bool {
    !matches!(
        instr,
        Instr::Halt
            | Instr::Illegal
            | Instr::Bnz { .. }
            | Instr::Cbnz { .. }
            | Instr::Bgtz { .. }
            | Instr::Cbgtz { .. }
            | Instr::Bra { .. }
            | Instr::Cbra { .. }
            | Instr::Swapbr { .. }
            | Instr::Burn { .. }
            | Instr::In { .. }
            | Instr::Out { .. }
    )
}

fn entry(word: u32) -> Entry {
    let instr = decode(word);
    let mut flags = 0u8;
    if instr.wakes() {
        flags |= WAKES_FWD;
    }
    if instr.bwakes() {
        flags |= WAKES_BWD;
    }
    if is_plain(instr) {
        flags |= PLAIN_BR0;
    }
    Entry {
        instr,
        op_mask: op_mask(instr.operands()),
        static_trap: static_trap(instr),
        flags,
    }
}

/// Program words and their decodings with their operands
/// ([`Instr::operands`]), index for index.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Code {
    words: Arc<[u32]>,
    entries: Box<[Entry]>,
}

impl Code {
    /// The table of program memory `prog`.
    pub fn new(prog: &[u32]) -> Code {
        Code::from_arc(Arc::from(prog))
    }

    pub(crate) fn from_prog(prog: &Prog) -> Code {
        Code::from_arc(prog.to_arc())
    }

    fn from_arc(words: Arc<[u32]>) -> Code {
        let entries = words.iter().map(|&w| entry(w)).collect();
        Code { words, entries }
    }

    /// Is this the table of program memory `prog`, word for word?
    pub fn is_of(&self, prog: &[u32]) -> bool {
        self.words.as_ref() == prog
    }

    pub(crate) fn is_of_prog(&self, prog: &Prog) -> bool {
        match prog.shared() {
            Some(arc) => Arc::ptr_eq(&self.words, arc) || self.words.as_ref() == arc.as_ref(),
            None => self.words.as_ref() == prog.as_slice(),
        }
    }

    /// `decode` of the word at `pc`, with its operands; `None` past the
    /// end.
    pub(crate) fn at(&self, pc: u32) -> Option<(Instr, Operands)> {
        self.entries
            .get(pc as usize)
            .map(|e| (e.instr, e.instr.operands()))
    }

    pub(crate) fn entries(&self) -> &[Entry] {
        &self.entries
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

    pub(crate) fn get_prog(&self, prog: &Prog) -> &Code {
        self.0.get_or_init(|| Code::from_prog(prog))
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::asm::assemble;
    use crate::encoding::encode;

    #[test]
    fn shared_prog_uses_arc_ptr_eq_and_detaches_on_mutation() {
        let p = assemble("  ADDI r1, 5\n  HALT\n").expect("assembles");
        let code = p.code();
        let cloned = p.machine.clone();
        assert!(code.is_of_prog(&cloned.prog));
        let orig_arc = p.machine.prog.shared().expect("shared");
        let clone_arc = cloned.prog.shared().expect("shared");
        assert!(Arc::ptr_eq(orig_arc, clone_arc));
        assert!(Arc::ptr_eq(&code.words, orig_arc));

        let mut mutated = cloned;
        let d = Reg::from_bits(1);
        mutated.prog[0] = encode(Instr::Addi { d, imm: 7 });
        assert!(mutated.prog.shared().is_none());
        assert!(!code.is_of_prog(&mutated.prog));
        assert_ne!(mutated.prog, p.machine.prog);

        let mut trunc = p.machine.clone();
        let len = trunc.prog.len();
        trunc.prog.truncate(len);
        let same = trunc.prog.shared().expect("noop truncate stays shared");
        assert!(Arc::ptr_eq(orig_arc, same));
        trunc.prog.truncate(len + 4);
        let over = trunc.prog.shared().expect("overlen truncate stays shared");
        assert!(Arc::ptr_eq(orig_arc, over));
        trunc.prog.truncate(len - 1);
        assert!(trunc.prog.shared().is_none());
        assert_eq!(trunc.prog.len(), len - 1);
        assert!(!code.is_of_prog(&trunc.prog));
        assert_eq!(p.machine.prog.len(), len);
    }
}
