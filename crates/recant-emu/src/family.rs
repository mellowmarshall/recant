//! Instruction families: the groups `--stats` and the debugger's `stats`
//! command count executed instructions by.

use crate::isa::Instr;

/// An instruction family. The order is the order of [`FAMILIES`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Family {
    /// Add, subtract, XOR, negate, AND/OR, MAC and compare.
    Alu,
    /// Shifts and rotates.
    Shift,
    /// Branches, come-froms and `SWAPBR`.
    Branch,
    /// `EXCH` and `MXOR`.
    Memory,
    /// `SWAP` and `CSWAP`.
    Swap,
    /// `PARK`, `WAKE`, `PARKZ` and `WAKEZ`.
    Park,
    /// `IN` and `OUT`.
    Io,
    /// `BURN`.
    Burn,
    /// `HALT` and illegal words.
    Control,
}

/// Every family, in output order.
pub const FAMILIES: [Family; 9] = [
    Family::Alu,
    Family::Shift,
    Family::Branch,
    Family::Memory,
    Family::Swap,
    Family::Park,
    Family::Io,
    Family::Burn,
    Family::Control,
];

impl Family {
    /// The family's name in statistics output.
    pub fn name(self) -> &'static str {
        match self {
            Family::Alu => "alu",
            Family::Shift => "shift",
            Family::Branch => "branch",
            Family::Memory => "memory",
            Family::Swap => "swap",
            Family::Park => "park",
            Family::Io => "io",
            Family::Burn => "burn",
            Family::Control => "control",
        }
    }

    /// The family of `i`. `HALT` and illegal words never complete a step,
    /// so `control` counts stay 0; they are listed to keep the match whole.
    pub fn of(i: Instr) -> Family {
        match i {
            Instr::Add { .. }
            | Instr::Sub { .. }
            | Instr::Xor { .. }
            | Instr::Neg { .. }
            | Instr::Addi { .. }
            | Instr::Xori { .. }
            | Instr::Andx { .. }
            | Instr::Orx { .. }
            | Instr::Mac { .. }
            | Instr::Sltux { .. } => Family::Alu,
            Instr::Sllx { .. } | Instr::Srlx { .. } | Instr::Rotl { .. } | Instr::Rotr { .. } => {
                Family::Shift
            }
            Instr::Bnz { .. }
            | Instr::Cbnz { .. }
            | Instr::Bgtz { .. }
            | Instr::Cbgtz { .. }
            | Instr::Bra { .. }
            | Instr::Cbra { .. }
            | Instr::Swapbr { .. } => Family::Branch,
            Instr::Exch { .. } | Instr::Mxor { .. } => Family::Memory,
            Instr::Swap { .. } | Instr::Cswap { .. } => Family::Swap,
            Instr::Park { .. } | Instr::Wake { .. } | Instr::Parkz { .. } | Instr::Wakez { .. } => {
                Family::Park
            }
            Instr::In { .. } | Instr::Out { .. } => Family::Io,
            Instr::Burn { .. } => Family::Burn,
            Instr::Halt | Instr::Illegal => Family::Control,
        }
    }
}
