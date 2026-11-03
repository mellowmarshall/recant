//! Straight-line code: the PISA-T instructions that expression and update
//! code uses, with their static inverses. Uncomputing a temporary runs the
//! [`inverse`] of the code that computed it.

use recant_emu::isa::{Instr, Reg};
use std::fmt;

/// One straight-line operation. Each is one PISA-T instruction, except
/// [`Op::CondRot`], a `BNZ`/`ROTx`/`CBNZ` triple that is reversible as a
/// unit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    /// `ADD d, s`.
    Add(Reg, Reg),
    /// `SUB d, s`.
    Sub(Reg, Reg),
    /// `XOR d, s`.
    Xor(Reg, Reg),
    /// `NEG d`.
    Neg(Reg),
    /// `ADDI d, imm`.
    Addi(Reg, i16),
    /// `XORI d, imm`.
    Xori(Reg, u16),
    /// `ANDX d, a, b`.
    Andx(Reg, Reg, Reg),
    /// `ORX d, a, b`.
    Orx(Reg, Reg, Reg),
    /// `MAC d, a, b`.
    Mac(Reg, Reg, Reg),
    /// `SLTUX d, a, b`.
    Sltux(Reg, Reg, Reg),
    /// `SLLX d, a, sh` (`left`) or `SRLX d, a, sh`.
    Shift {
        /// The target.
        d: Reg,
        /// The source.
        a: Reg,
        /// Left or right.
        left: bool,
        /// The amount, below 32.
        sh: u32,
    },
    /// `ROTL d, sh` (`left`) or `ROTR d, sh`.
    Rot {
        /// The register rotated.
        d: Reg,
        /// Left or right.
        left: bool,
        /// The amount, below 32.
        sh: u32,
    },
    /// `SWAP a, b`.
    Swap(Reg, Reg),
    /// `BNZ c, 2; ROTx d, sh; CBNZ c, 2`: rotate `d` when `c` is 0.
    CondRot {
        /// The skip condition: the rotation runs when it is 0.
        c: Reg,
        /// The register rotated.
        d: Reg,
        /// Left or right.
        left: bool,
        /// The amount, below 32.
        sh: u32,
    },
}

/// A shift or rotation amount as a register field (`sh` < 32).
fn sh(n: u32) -> Reg {
    Reg::from_bits(n)
}

fn rot(d: Reg, left: bool, n: u32) -> Instr {
    match left {
        true => Instr::Rotl { d, sh: sh(n) },
        false => Instr::Rotr { d, sh: sh(n) },
    }
}

impl Op {
    /// The operations that undo this one, in run order.
    pub fn inverse(self) -> Vec<Op> {
        match self {
            Op::Add(d, s) => vec![Op::Sub(d, s)],
            Op::Sub(d, s) => vec![Op::Add(d, s)],
            // -(-32768) does not fit: add 32768 in two halves
            Op::Addi(d, i16::MIN) => vec![Op::Addi(d, 16384), Op::Addi(d, 16384)],
            Op::Addi(d, k) => vec![Op::Addi(d, -k)],
            Op::Mac(d, a, b) => vec![Op::Neg(d), Op::Mac(d, a, b), Op::Neg(d)],
            Op::Rot { d, left, sh } => vec![Op::Rot { d, left: !left, sh }],
            Op::CondRot { c, d, left, sh } => vec![Op::CondRot {
                c,
                d,
                left: !left,
                sh,
            }],
            Op::Xor(..)
            | Op::Neg(_)
            | Op::Xori(..)
            | Op::Andx(..)
            | Op::Orx(..)
            | Op::Sltux(..)
            | Op::Shift { .. }
            | Op::Swap(..) => vec![self],
        }
    }

    /// The PISA-T instructions of the operation.
    pub fn instrs(self) -> Vec<Instr> {
        let one = match self {
            Op::Add(d, s) => Instr::Add { d, s },
            Op::Sub(d, s) => Instr::Sub { d, s },
            Op::Xor(d, s) => Instr::Xor { d, s },
            Op::Neg(d) => Instr::Neg { d },
            Op::Addi(d, k) => Instr::Addi { d, imm: k as u16 },
            Op::Xori(d, imm) => Instr::Xori { d, imm },
            Op::Andx(d, a, b) => Instr::Andx { d, a, b },
            Op::Orx(d, a, b) => Instr::Orx { d, a, b },
            Op::Mac(d, a, b) => Instr::Mac { d, a, b },
            Op::Sltux(d, a, b) => Instr::Sltux { d, a, b },
            Op::Shift { d, a, left, sh: n } => match left {
                true => Instr::Sllx { d, a, sh: sh(n) },
                false => Instr::Srlx { d, a, sh: sh(n) },
            },
            Op::Rot { d, left, sh } => rot(d, left, sh),
            Op::Swap(a, b) => Instr::Swap { a, b },
            Op::CondRot { c, d, left, sh } => {
                return vec![
                    Instr::Bnz { s: c, off: 2 },
                    rot(d, left, sh),
                    Instr::Cbnz { s: c, off: 2 },
                ];
            }
        };
        vec![one]
    }
}

impl fmt::Display for Op {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let lines: Vec<String> = self.instrs().iter().map(|i| format!("    {i}")).collect();
        f.write_str(&lines.join("\n"))
    }
}

/// The code that undoes `seq`: the inverses of its operations in reverse
/// order.
pub fn inverse(seq: &[Op]) -> Vec<Op> {
    seq.iter().rev().flat_map(|o| o.inverse()).collect()
}
