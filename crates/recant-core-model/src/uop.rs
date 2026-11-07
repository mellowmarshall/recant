//! What travels down the pipeline: the fetched word ([`Fetched`], IF to
//! ID) and, from ID on, the decoded instruction with its latched operand
//! copies ([`Uop`]). The instruction word itself is carried to WB, which
//! un-decodes from it (#2 §6 invariant 4).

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

/// A decoded instruction in flight, from ID to WB.
#[derive(Clone, Debug, PartialEq, Eq)]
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
    pub reads: Vec<Reg>,
    /// The registers written in WB, with `results`.
    pub writes: Vec<Reg>,
    /// The values written, made by EX or MEM, index for index.
    pub results: Vec<u32>,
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
