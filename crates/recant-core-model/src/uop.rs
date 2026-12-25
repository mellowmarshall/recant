//! What travels down the pipeline: the fetched word ([`Fetched`], IF to
//! ID) and, from ID on, the decoded instruction with its latched operand
//! copies ([`Uop`]). The instruction word itself is carried to WB, which
//! un-decodes from it (#2 §6 invariant 4).

use std::fmt;
use std::ops::Deref;

use recant_emu::isa::{Instr, Reg};

/// A pipeline stage. `Ex(k)` is EX sub-cycle `k` (0-based), `Mem(k)` MEM
/// cycle `k`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// Fetch: IMEM read at the PC (backward: at PC − Δ).
    If,
    /// Decode, operand read, every trap check, branch resolution, PC update.
    Id,
    /// A gate-pipelined EX sub-cycle.
    Ex(u32),
    /// A cycle of the multi-tick MEM stage.
    Mem(u32),
    /// Writeback, source uncompute and instruction un-fetch.
    Wb,
}

/// The IF/ID latch: the instruction word and where it came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fetched {
    /// The barrel thread.
    pub thread: usize,
    /// The IMEM word.
    pub word: u32,
    /// The address it was fetched from.
    pub pc: u32,
}

/// The EX datapath class of an instruction, for the event counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Class {
    /// ADD, SUB, ADDI, NEG, SLTUX: the adder (prefix tree).
    Add,
    /// XOR, XORI, ANDX, ORX.
    Logic,
    /// SLLX, SRLX, ROTL, ROTR: the Fredkin shifter.
    Shift,
    /// MAC.
    Mul,
    /// SWAP, CSWAP, SWAPBR, BURN, IN_EXCH, EXCH, MXOR: a register move
    /// through EX (EXCH and MXOR also use MEM).
    Move,
    /// Branches, come-froms, parks and wakes, OUT_COMMIT: no EX operation
    /// (resolved or carried out in ID and WB).
    Control,
}

impl Class {
    /// Every class, in order.
    pub const ALL: [Class; 6] = [
        Class::Add,
        Class::Logic,
        Class::Shift,
        Class::Mul,
        Class::Move,
        Class::Control,
    ];

    /// The class of `i`.
    pub fn of(i: Instr) -> Class {
        match i {
            Instr::Add { .. }
            | Instr::Sub { .. }
            | Instr::Addi { .. }
            | Instr::Neg { .. }
            | Instr::Sltux { .. } => Class::Add,
            Instr::Xor { .. } | Instr::Xori { .. } | Instr::Andx { .. } | Instr::Orx { .. } => {
                Class::Logic
            }
            Instr::Sllx { .. } | Instr::Srlx { .. } | Instr::Rotl { .. } | Instr::Rotr { .. } => {
                Class::Shift
            }
            Instr::Mac { .. } => Class::Mul,
            Instr::Swap { .. }
            | Instr::Cswap { .. }
            | Instr::Swapbr { .. }
            | Instr::Burn { .. }
            | Instr::In { .. }
            | Instr::Exch { .. }
            | Instr::Mxor { .. } => Class::Move,
            _ => Class::Control,
        }
    }

    /// Its index in [`Class::ALL`].
    pub fn index(self) -> usize {
        self as usize
    }
}

/// Up to `N` registers stored inline without heap allocation.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct SmallRegs<const N: usize> {
    buf: [Reg; N],
    len: u8,
}

impl<const N: usize> SmallRegs<N> {
    /// An empty register list.
    pub const fn empty() -> Self {
        Self {
            buf: [Reg::ZERO; N],
            len: 0,
        }
    }

    /// A one-register list.
    pub const fn one(a: Reg) -> Self {
        const { assert!(N >= 1) };
        let mut buf = [Reg::ZERO; N];
        buf[0] = a;
        Self { buf, len: 1 }
    }

    /// A two-register list.
    pub const fn two(a: Reg, b: Reg) -> Self {
        const { assert!(N >= 2) };
        let mut buf = [Reg::ZERO; N];
        buf[0] = a;
        buf[1] = b;
        Self { buf, len: 2 }
    }
}

impl<const N: usize> Default for SmallRegs<N> {
    fn default() -> Self {
        Self::empty()
    }
}

impl<const N: usize> Deref for SmallRegs<N> {
    type Target = [Reg];

    fn deref(&self) -> &[Reg] {
        &self.buf[..usize::from(self.len)]
    }
}

impl<'a, const N: usize> IntoIterator for &'a SmallRegs<N> {
    type Item = &'a Reg;
    type IntoIter = std::slice::Iter<'a, Reg>;

    fn into_iter(self) -> Self::IntoIter {
        self.buf[..usize::from(self.len)].iter()
    }
}

impl<const N: usize> fmt::Debug for SmallRegs<N> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.buf[..usize::from(self.len)], f)
    }
}

/// Up to `N` 32-bit words stored inline without heap allocation.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct SmallWords<const N: usize> {
    buf: [u32; N],
    len: u8,
}

impl<const N: usize> SmallWords<N> {
    /// An empty word list.
    pub const fn empty() -> Self {
        Self {
            buf: [0; N],
            len: 0,
        }
    }

    /// A one-word list.
    pub const fn one(a: u32) -> Self {
        const { assert!(N >= 1) };
        let mut buf = [0; N];
        buf[0] = a;
        Self { buf, len: 1 }
    }

    /// A two-word list.
    pub const fn two(a: u32, b: u32) -> Self {
        const { assert!(N >= 2) };
        let mut buf = [0; N];
        buf[0] = a;
        buf[1] = b;
        Self { buf, len: 2 }
    }
}

impl<const N: usize> Default for SmallWords<N> {
    fn default() -> Self {
        Self::empty()
    }
}

impl<const N: usize> Deref for SmallWords<N> {
    type Target = [u32];

    fn deref(&self) -> &[u32] {
        &self.buf[..usize::from(self.len)]
    }
}

impl<'a, const N: usize> IntoIterator for &'a SmallWords<N> {
    type Item = &'a u32;
    type IntoIter = std::slice::Iter<'a, u32>;

    fn into_iter(self) -> Self::IntoIter {
        self.buf[..usize::from(self.len)].iter()
    }
}

impl<const N: usize> fmt::Debug for SmallWords<N> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.buf[..usize::from(self.len)], f)
    }
}

#[derive(Clone, PartialEq, Eq)]
enum ExOpsRepr {
    Inline([[Option<Class>; 2]; 4], u8),
    Spill(Vec<[Option<Class>; 2]>),
}

/// Active EX sub-cycles of a cycle snapshot, stored inline for up to 4 EX
/// sub-cycles without heap allocation.
#[derive(Clone, PartialEq, Eq)]
pub struct ExOps(ExOpsRepr);

impl ExOps {
    pub(crate) fn from_lanes(
        ex: usize,
        stages: &[Option<Uop>],
        lane2: &[Option<Uop>],
        dual: bool,
    ) -> ExOps {
        let at = |k: usize| {
            [
                stages[1 + k].as_ref().map(|u| Class::of(u.ctrl)),
                if dual {
                    lane2[1 + k].as_ref().map(|u| Class::of(u.ctrl))
                } else {
                    None
                },
            ]
        };
        if ex <= 4 {
            let mut ops = [[None; 2]; 4];
            for (k, slot) in ops.iter_mut().enumerate().take(ex) {
                *slot = at(k);
            }
            ExOps(ExOpsRepr::Inline(ops, ex as u8))
        } else {
            ExOps(ExOpsRepr::Spill((0..ex).map(at).collect()))
        }
    }

    /// The active EX sub-cycles as a slice (`[lane 0, lane 1]` per sub-cycle).
    pub fn as_slice(&self) -> &[[Option<Class>; 2]] {
        match &self.0 {
            ExOpsRepr::Inline(ops, len) => &ops[..usize::from(*len)],
            ExOpsRepr::Spill(ops) => ops,
        }
    }
}

impl Deref for ExOps {
    type Target = [[Option<Class>; 2]];

    fn deref(&self) -> &[[Option<Class>; 2]] {
        self.as_slice()
    }
}

impl<'a> IntoIterator for &'a ExOps {
    type Item = &'a [Option<Class>; 2];
    type IntoIter = std::slice::Iter<'a, [Option<Class>; 2]>;

    fn into_iter(self) -> Self::IntoIter {
        self.as_slice().iter()
    }
}

impl fmt::Debug for ExOps {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self.as_slice(), f)
    }
}

/// A decoded instruction in flight, from ID to WB.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Uop {
    /// The barrel thread.
    pub thread: usize,
    /// The instruction word, carried in the stage latches to WB.
    pub word: u32,
    /// The decoded control, latched at ID.
    pub ctrl: Instr,
    /// The step runs backward (the thread's DIR at fetch).
    pub back: bool,
    /// The address the word was fetched from.
    pub pc: u32,
    /// The operand registers, in the order of [`Instr::operands`].
    pub regs: [Reg; 3],
    /// The gate-coupled copies of their values, read at ID.
    pub vals: [u32; 3],
    /// How many of `regs` and `vals` hold an operand.
    pub nops: usize,
    /// The registers only read: their copies are uncomputed in WB.
    pub reads: SmallRegs<3>,
    /// The registers written in WB, with `results`.
    pub writes: SmallRegs<2>,
    /// The values written, made by EX or MEM, index for index.
    pub results: SmallWords<2>,
    /// A park-flag write in WB: register and new flag.
    pub park: Option<(Reg, u32)>,
    /// A word latched at ID: the old BR (SWAPBR) or the input (IN_EXCH).
    pub aux: u32,
    /// A word for the output log, appended in WB.
    pub out: Option<u32>,
    /// The data address of EXCH or MXOR, read at ID.
    pub addr: Option<usize>,
    /// A come-from step that was taken: BR before ID and the offset.
    pub come: Option<(u32, u32)>,
}

impl Uop {
    /// The latched value of operand register `r`.
    pub fn val(&self, r: Reg) -> u32 {
        (0..self.nops)
            .find(|&k| self.regs[k] == r)
            .map(|k| self.vals[k])
            .unwrap_or(0)
    }
}
