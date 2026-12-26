#![doc = "Program memory decoded once and lazily compiled into compact forward/backward bytecode tables."]

use std::fmt;
use std::sync::Arc;

use crate::encoding::decode;
use crate::isa::{Instr, Operands, Reg};
use crate::machine::{Prog, Trap};
use crate::vm_compile::compile_fwd;
use crate::vm_compile_bwd::compile_bwd;
use crate::vm_ir::CompiledDir;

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

pub(crate) fn static_trap(instr: Instr) -> Option<Trap> {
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

pub(crate) fn entry(word: u32) -> Entry {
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

struct CodeInner {
    words: Arc<[u32]>,
    entries: recant_meter::Once<Box<[Entry]>>,
    fwd: recant_meter::Once<CompiledDir>,
    bwd: recant_meter::Once<CompiledDir>,
}

#[doc = "Program words and their lazily built decoded and compact-bytecode execution tables."]
#[derive(Clone)]
pub struct Code(Arc<CodeInner>);

impl PartialEq for Code {
    fn eq(&self, other: &Code) -> bool {
        Arc::ptr_eq(&self.0, &other.0) || self.0.words.as_ref() == other.0.words.as_ref()
    }
}

impl Eq for Code {}

impl fmt::Debug for Code {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Code")
            .field("words", &self.0.words.len())
            .finish()
    }
}

impl Code {
    #[doc = "The table of program memory `prog`."]
    pub fn new(prog: &[u32]) -> Code {
        Code::from_arc(Arc::from(prog))
    }

    pub(crate) fn from_prog(prog: &Prog) -> Code {
        Code::from_arc(prog.to_arc())
    }

    fn from_arc(words: Arc<[u32]>) -> Code {
        Code(Arc::new(CodeInner {
            words,
            entries: recant_meter::Once::default(),
            fwd: recant_meter::Once::default(),
            bwd: recant_meter::Once::default(),
        }))
    }

    #[doc = "Is this the table of program memory `prog`, word for word?"]
    pub fn is_of(&self, prog: &[u32]) -> bool {
        self.0.words.as_ref() == prog
    }

    pub(crate) fn is_of_prog(&self, prog: &Prog) -> bool {
        match prog.shared() {
            Some(arc) => Arc::ptr_eq(&self.0.words, arc) || self.0.words.as_ref() == arc.as_ref(),
            None => self.0.words.as_ref() == prog.as_slice(),
        }
    }

    pub(crate) fn words(&self) -> &[u32] {
        &self.0.words
    }

    pub(crate) fn at(&self, pc: u32) -> Option<(Instr, Operands)> {
        self.entries()
            .get(pc as usize)
            .map(|e| (e.instr, e.instr.operands()))
    }

    pub(crate) fn entries(&self) -> &[Entry] {
        self.0
            .entries
            .get_or_init(|| self.0.words.iter().map(|&w| entry(w)).collect())
    }

    pub(crate) fn fwd(&self) -> &CompiledDir {
        self.0.fwd.get_or_init(|| compile_fwd(&self.0.words))
    }

    pub(crate) fn bwd(&self) -> &CompiledDir {
        self.0.bwd.get_or_init(|| compile_bwd(&self.0.words))
    }
}

#[doc = "A program's [`Code`], built at its first [`Lazy::get`] and shared across runs."]
#[derive(Default)]
pub struct Lazy(recant_meter::Once<Code>);

impl Lazy {
    #[doc = "The table of `prog`, built on the first call."]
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

impl fmt::Debug for Lazy {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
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
        assert!(Arc::ptr_eq(&code.0.words, orig_arc));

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
