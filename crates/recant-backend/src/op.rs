//! Straight-line code: the PISA-T instructions that expression and update
//! code uses, with their static inverses. Uncomputing a temporary runs the
//! [`inverse`] of the code that computed it. An operation names its
//! registers with `R`: selection's names ([`crate::spill::V`]) until
//! [`crate::spill::assign`] gives each a PISA-T register ([`Reg`]).

use recant_emu::isa::{Instr, Reg};
use std::fmt;

/// One straight-line operation. Each is one PISA-T instruction, except
/// [`Op::CondRot`], a `BNZ`/`ROTx`/`CBNZ` triple that is reversible as a
/// unit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op<R = Reg> {
    /// `ADD d, s`.
    Add(R, R),
    /// `SUB d, s`.
    Sub(R, R),
    /// `XOR d, s`.
    Xor(R, R),
    /// `NEG d`.
    Neg(R),
    /// `ADDI d, imm`.
    Addi(R, i16),
    /// `XORI d, imm`.
    Xori(R, u16),
    /// `ANDX d, a, b`.
    Andx(R, R, R),
    /// `ORX d, a, b`.
    Orx(R, R, R),
    /// `MAC d, a, b`.
    Mac(R, R, R),
    /// `SLTUX d, a, b`.
    Sltux(R, R, R),
    /// `SLLX d, a, sh` (`left`) or `SRLX d, a, sh`.
    Shift {
        /// The target.
        d: R,
        /// The source.
        a: R,
        /// Left or right.
        left: bool,
        /// The amount, below 32.
        sh: u32,
    },
    /// `ROTL d, sh` (`left`) or `ROTR d, sh`.
    Rot {
        /// The register rotated.
        d: R,
        /// Left or right.
        left: bool,
        /// The amount, below 32.
        sh: u32,
    },
    /// `SWAP a, b`.
    Swap(R, R),
    /// `EXCH d, [a]`: exchange `d` and the data word at the address in
    /// `a` (a spill or reload, [`crate::spill`]).
    Exch(R, R),
    /// `BNZ c, 2; ROTx d, sh; CBNZ c, 2`: rotate `d` when `c` is 0.
    CondRot {
        /// The skip condition: the rotation runs when it is 0.
        c: R,
        /// The register rotated.
        d: R,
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

impl<R: Copy> Op<R> {
    /// The operations that undo this one, in run order.
    pub fn inverse(self) -> Vec<Op<R>> {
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
            | Op::Swap(..)
            | Op::Exch(..) => vec![self],
        }
    }

    /// The registers the operation names, in field order.
    pub fn regs(self) -> Vec<R> {
        match self {
            Op::Neg(d) | Op::Addi(d, _) | Op::Xori(d, _) | Op::Rot { d, .. } => vec![d],
            Op::Add(d, s) | Op::Sub(d, s) | Op::Xor(d, s) | Op::Swap(d, s) | Op::Exch(d, s) => {
                vec![d, s]
            }
            Op::Shift { d, a, .. } => vec![d, a],
            Op::CondRot { c, d, .. } => vec![c, d],
            Op::Andx(d, a, b) | Op::Orx(d, a, b) | Op::Mac(d, a, b) | Op::Sltux(d, a, b) => {
                vec![d, a, b]
            }
        }
    }

    /// The register the operation writes (`SWAP` and `EXCH` write both;
    /// this is the first).
    pub fn dst(self) -> R {
        match self {
            Op::CondRot { d, .. } => d,
            _ => self.regs()[0],
        }
    }

    /// The same operation with each register `r` renamed `f(r)`.
    pub fn map<S>(self, f: impl Fn(R) -> S) -> Op<S> {
        match self {
            Op::Add(d, s) => Op::Add(f(d), f(s)),
            Op::Sub(d, s) => Op::Sub(f(d), f(s)),
            Op::Xor(d, s) => Op::Xor(f(d), f(s)),
            Op::Neg(d) => Op::Neg(f(d)),
            Op::Addi(d, k) => Op::Addi(f(d), k),
            Op::Xori(d, k) => Op::Xori(f(d), k),
            Op::Andx(d, a, b) => Op::Andx(f(d), f(a), f(b)),
            Op::Orx(d, a, b) => Op::Orx(f(d), f(a), f(b)),
            Op::Mac(d, a, b) => Op::Mac(f(d), f(a), f(b)),
            Op::Sltux(d, a, b) => Op::Sltux(f(d), f(a), f(b)),
            Op::Shift { d, a, left, sh } => Op::Shift {
                d: f(d),
                a: f(a),
                left,
                sh,
            },
            Op::Rot { d, left, sh } => Op::Rot { d: f(d), left, sh },
            Op::Swap(a, b) => Op::Swap(f(a), f(b)),
            Op::Exch(d, a) => Op::Exch(f(d), f(a)),
            Op::CondRot { c, d, left, sh } => Op::CondRot {
                c: f(c),
                d: f(d),
                left,
                sh,
            },
        }
    }
}

impl Op {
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
            Op::Exch(d, a) => Instr::Exch { d, a },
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
pub fn inverse<R: Copy>(seq: &[Op<R>]) -> Vec<Op<R>> {
    seq.iter().rev().flat_map(|o| o.inverse()).collect()
}
