//! The PISA-T machine state (`type Mach` of `spec/isa/isa.bend`) and the
//! reasons a machine stops (`type Why`).

use std::collections::VecDeque;
use std::fmt;
use std::ops::{Deref, DerefMut};
use std::sync::Arc;

use crate::isa::Reg;

/// The direction of execution (`dir`: `False` = forward, `True` = backward).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Dir {
    /// DIR = 0.
    Forward,
    /// DIR = 1.
    Backward,
}

impl Dir {
    /// The other direction.
    pub fn flip(self) -> Dir {
        match self {
            Dir::Forward => Dir::Backward,
            Dir::Backward => Dir::Forward,
        }
    }
}

/// Why a step stopped (`type Why`). The names are the spec's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Trap {
    /// `HALT`, in either direction.
    THalt,
    /// The PC is past the end of program memory.
    TPc,
    /// The word at the PC is not the canonical encoding of an instruction.
    TDecode,
    /// Two operands that must differ name the same register.
    TAlias,
    /// A write target is r0.
    TZero,
    /// A named register is past the end of the register file or park flags.
    TReg,
    /// A named register is parked (or, for a wake, not in the park state
    /// the wake needs: flag 1 for `WAKE`, 2 for `WAKEZ`).
    TPark,
    /// A data address is past the end of data memory.
    TMem,
    /// BR is wrong for the instruction: not 0, or not the come-from offset.
    TCome,
    /// A register that must be 0 is not.
    TNull,
    /// `IN_EXCH` with an empty input stream.
    TIn,
    /// A backward step onto a horizon.
    THorizon,
}

impl Trap {
    /// Every trap, in the order of `type Why`.
    pub const ALL: [Trap; 12] = [
        Trap::THalt,
        Trap::TPc,
        Trap::TDecode,
        Trap::TAlias,
        Trap::TZero,
        Trap::TReg,
        Trap::TPark,
        Trap::TMem,
        Trap::TCome,
        Trap::TNull,
        Trap::TIn,
        Trap::THorizon,
    ];

    /// The trap with the spec name `name` (for example `"TCome"`).
    pub fn from_name(name: &str) -> Option<Trap> {
        Trap::ALL.into_iter().find(|t| t.to_string() == name)
    }
}

impl fmt::Display for Trap {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self, f)
    }
}

/// Park flag of a live register.
pub const LIVE: u32 = 0;
/// Park flag of a register parked at the peak by `PARK` (woken by `WAKE`).
pub const PEAK: u32 = 1;
/// Park flag of a register parked as NullZero by `PARKZ` (woken by `WAKEZ`).
pub const NULL_ZERO: u32 = 2;

#[derive(Clone)]
enum ProgInner {
    Shared(Arc<[u32]>),
    Owned(Vec<u32>),
}

#[doc = "Copy-on-write program memory backed by `Arc<[u32]>`."]
#[derive(Clone)]
pub struct Prog(ProgInner);

impl Prog {
    #[doc = "Program memory from an owned vector of instruction words."]
    pub fn from_vec(words: Vec<u32>) -> Prog {
        Prog(ProgInner::Shared(Arc::from(words)))
    }

    #[doc = "Program memory backed directly by a shared word slice."]
    pub fn from_arc(words: Arc<[u32]>) -> Prog {
        Prog(ProgInner::Shared(words))
    }

    #[doc = "The program words as a slice."]
    pub fn as_slice(&self) -> &[u32] {
        match &self.0 {
            ProgInner::Shared(words) => words,
            ProgInner::Owned(words) => words,
        }
    }

    #[doc = "Insert a program word at `index`, detaching from shared storage."]
    pub fn insert(&mut self, index: usize, word: u32) {
        self.make_owned().insert(index, word);
    }

    #[doc = "Remove and return the program word at `index`, detaching from shared storage."]
    pub fn remove(&mut self, index: usize) -> u32 {
        self.make_owned().remove(index)
    }

    #[doc = "Shorten program memory to at most `len` words, detaching from shared storage."]
    pub fn truncate(&mut self, len: usize) {
        if len < self.len() {
            self.make_owned().truncate(len);
        }
    }

    #[doc = "Append a program word, detaching from shared storage."]
    pub fn push(&mut self, word: u32) {
        self.make_owned().push(word);
    }

    #[doc = "Remove and return the last program word, detaching from shared storage."]
    pub fn pop(&mut self) -> Option<u32> {
        if self.is_empty() {
            return None;
        }
        self.make_owned().pop()
    }

    #[doc = "Remove all program words, detaching from shared storage if non-empty."]
    pub fn clear(&mut self) {
        self.truncate(0);
    }

    pub(crate) fn shared(&self) -> Option<&Arc<[u32]>> {
        match &self.0 {
            ProgInner::Shared(words) => Some(words),
            ProgInner::Owned(_) => None,
        }
    }

    pub(crate) fn to_arc(&self) -> Arc<[u32]> {
        match &self.0 {
            ProgInner::Shared(words) => Arc::clone(words),
            ProgInner::Owned(words) => Arc::from(words.as_slice()),
        }
    }

    fn make_owned(&mut self) -> &mut Vec<u32> {
        if let ProgInner::Shared(words) = &self.0 {
            let owned = words.to_vec();
            self.0 = ProgInner::Owned(owned);
        }
        match &mut self.0 {
            ProgInner::Owned(words) => words,
            ProgInner::Shared(_) => unreachable!(),
        }
    }
}

impl Deref for Prog {
    type Target = [u32];

    fn deref(&self) -> &[u32] {
        self.as_slice()
    }
}

impl DerefMut for Prog {
    fn deref_mut(&mut self) -> &mut [u32] {
        self.make_owned().as_mut_slice()
    }
}

impl<'a> IntoIterator for &'a Prog {
    type Item = &'a u32;
    type IntoIter = std::slice::Iter<'a, u32>;

    fn into_iter(self) -> Self::IntoIter {
        self.as_slice().iter()
    }
}

impl<'a> IntoIterator for &'a mut Prog {
    type Item = &'a mut u32;
    type IntoIter = std::slice::IterMut<'a, u32>;

    fn into_iter(self) -> Self::IntoIter {
        self.make_owned().iter_mut()
    }
}

impl PartialEq for Prog {
    fn eq(&self, other: &Prog) -> bool {
        match (&self.0, &other.0) {
            (ProgInner::Shared(a), ProgInner::Shared(b)) if Arc::ptr_eq(a, b) => true,
            _ => self.as_slice() == other.as_slice(),
        }
    }
}

impl Eq for Prog {}

impl PartialEq<[u32]> for Prog {
    fn eq(&self, other: &[u32]) -> bool {
        self.as_slice() == other
    }
}

impl PartialEq<Prog> for [u32] {
    fn eq(&self, other: &Prog) -> bool {
        self == other.as_slice()
    }
}

impl PartialEq<&[u32]> for Prog {
    fn eq(&self, other: &&[u32]) -> bool {
        self.as_slice() == *other
    }
}

impl PartialEq<Prog> for &[u32] {
    fn eq(&self, other: &Prog) -> bool {
        *self == other.as_slice()
    }
}

impl PartialEq<Vec<u32>> for Prog {
    fn eq(&self, other: &Vec<u32>) -> bool {
        self.as_slice() == other.as_slice()
    }
}

impl PartialEq<Prog> for Vec<u32> {
    fn eq(&self, other: &Prog) -> bool {
        self.as_slice() == other.as_slice()
    }
}

impl<const N: usize> PartialEq<[u32; N]> for Prog {
    fn eq(&self, other: &[u32; N]) -> bool {
        self.as_slice() == other.as_slice()
    }
}

impl<const N: usize> PartialEq<Prog> for [u32; N] {
    fn eq(&self, other: &Prog) -> bool {
        self.as_slice() == other.as_slice()
    }
}

impl fmt::Debug for Prog {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self.as_slice(), f)
    }
}

impl AsRef<[u32]> for Prog {
    fn as_ref(&self) -> &[u32] {
        self.as_slice()
    }
}

impl From<Vec<u32>> for Prog {
    fn from(words: Vec<u32>) -> Prog {
        Prog::from_vec(words)
    }
}

impl From<Arc<[u32]>> for Prog {
    fn from(words: Arc<[u32]>) -> Prog {
        Prog::from_arc(words)
    }
}

/// The machine state. Field for field the spec's `Mach`, except that the
/// output log is kept in emission order (the spec conses each new word onto
/// the front of its list).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Machine {
    /// Program counter (an instruction index).
    pub pc: u32,
    /// Branch register, two's complement.
    pub br: u32,
    /// Direction.
    pub dir: Dir,
    /// Register file. Index 0 is stored but r0 always reads 0.
    pub regs: Vec<u32>,
    /// Park flags, one word per register: [`LIVE`], [`PEAK`] (`PARK`) or
    /// [`NULL_ZERO`] (`PARKZ`); any other value fails every check.
    pub park: Vec<u32>,
    /// Data memory.
    pub mem: Vec<u32>,
    /// Program memory: encoded instruction words.
    pub prog: Prog,
    /// Input stream; `IN_EXCH` takes from the front.
    pub input: VecDeque<u32>,
    /// Output log, oldest first.
    pub output: Vec<u32>,
}

impl Machine {
    /// A machine at PC 0, BR 0, forward, with `nregs` zero registers and
    /// park flags, `mem_words` zero data words and program `prog`.
    pub fn new(prog: Vec<u32>, nregs: usize, mem_words: usize) -> Machine {
        Machine {
            pc: 0,
            br: 0,
            dir: Dir::Forward,
            regs: vec![0; nregs],
            park: vec![0; nregs],
            mem: vec![0; mem_words],
            prog: Prog::from_vec(prog),
            input: VecDeque::new(),
            output: Vec::new(),
        }
    }

    /// `reg`: the value of register `r`; r0 and registers past the end of
    /// the file read 0.
    pub fn reg(&self, r: Reg) -> u32 {
        match r.index() {
            0 => 0,
            i => self.regs.get(i).copied().unwrap_or(0),
        }
    }

    /// `setreg`: write register `r`; a write past the end changes nothing
    /// (the spec's `set`).
    pub fn set_reg(&mut self, r: Reg, v: u32) {
        if let Some(x) = self.regs.get_mut(r.index()) {
            *x = v;
        }
    }

    /// The park flag of `r`; past the end reads 0 (the spec's `get`).
    pub fn park_flag(&self, r: Reg) -> u32 {
        self.park.get(r.index()).copied().unwrap_or(0)
    }

    /// `setpk`: set the park flag of `r` to `v`; past the end changes
    /// nothing (the spec's `set`).
    pub fn set_park(&mut self, r: Reg, v: u32) {
        if let Some(x) = self.park.get_mut(r.index()) {
            *x = v;
        }
    }

    /// `rexists`: `r` is inside both the register file and the park flags.
    pub fn exists(&self, r: Reg) -> bool {
        r.index() < self.regs.len() && r.index() < self.park.len()
    }

    /// `parked`: the flag is exactly `v` ([`PEAK`] or [`NULL_ZERO`]).
    pub fn parked(&self, r: Reg, v: u32) -> bool {
        self.park_flag(r) == v
    }

    /// `unparked`: the flag is exactly [`LIVE`].
    pub fn unparked(&self, r: Reg) -> bool {
        self.park_flag(r) == LIVE
    }

    /// `addr_ok`: the address in register `a` is inside data memory.
    pub fn addr_ok(&self, a: Reg) -> bool {
        (self.reg(a) as usize) < self.mem.len()
    }

    /// The same machine running in direction `dir`.
    pub fn with_dir(&self, dir: Dir) -> Machine {
        Machine {
            dir,
            ..self.clone()
        }
    }
}

/// The result of a step or a run (`type Res`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Res {
    /// The machine is running.
    Run(Machine),
    /// The machine stopped; the machine is as it was before the stopping step.
    Stop(Trap, Machine),
}

impl Res {
    /// The machine, running or stopped.
    pub fn machine(&self) -> &Machine {
        match self {
            Res::Run(m) | Res::Stop(_, m) => m,
        }
    }

    /// The trap if the machine stopped.
    pub fn trap(&self) -> Option<Trap> {
        match self {
            Res::Run(_) => None,
            Res::Stop(t, _) => Some(*t),
        }
    }
}
