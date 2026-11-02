//! The PISA-T v0.1 encoding [R-ENC]: `encode`, `decode_raw` and the canonical
//! `decode` of `spec/isa/isa.bend`.
//!
//! A word is 32 bits with the opcode in bits 26..=31. Register fields: d (F1)
//! in 21..=25, a or s (F2) in 16..=20, b (F3) in 11..=15, the shift amount in
//! 6..=10; imm16/off16 in 0..=15, off26 in 0..=25. Every other bit is
//! reserved and must be 0: a word decodes only if re-encoding the decoded
//! instruction gives the word back; any other word decodes as
//! [`Instr::Illegal`].

use crate::isa::{Instr, Off26, Reg};

/// `enc`: the opcode (low 6 bits of `k`) above a 26-bit field word.
fn enc(k: u32, f: u32) -> u32 {
    ((k & 0x3f) << 26) | (f & 0x03ff_ffff)
}

/// `f3`: fields d, a, b; bits 0..=10 zero.
fn f3(d: Reg, a: Reg, b: Reg) -> u32 {
    (d.bits() << 21) | (a.bits() << 16) | (b.bits() << 11)
}

/// `fsh`: fields d, a and the shift amount; bits 0..=5 and 11..=15 zero.
fn fsh(d: Reg, a: Reg, sh: Reg) -> u32 {
    (d.bits() << 21) | (a.bits() << 16) | (sh.bits() << 6)
}

/// `fi`: field d and a 16-bit immediate; bits 16..=20 zero.
fn fi(d: Reg, imm: u16) -> u32 {
    (d.bits() << 21) | u32::from(imm)
}

/// `encode`: the canonical word of an instruction.
pub fn encode(i: Instr) -> u32 {
    let z = Reg::ZERO;
    let field = match i {
        Instr::Halt | Instr::Illegal => 0,
        Instr::Add { d, s } | Instr::Sub { d, s } | Instr::Xor { d, s } => f3(d, s, z),
        Instr::Neg { d }
        | Instr::Swapbr { d }
        | Instr::Park { d }
        | Instr::Wake { d }
        | Instr::Parkz { d }
        | Instr::Wakez { d }
        | Instr::Burn { d }
        | Instr::In { d } => f3(d, z, z),
        Instr::Out { s } => f3(s, z, z),
        Instr::Addi { d, imm } | Instr::Xori { d, imm } => fi(d, imm),
        Instr::Andx { d, a, b } | Instr::Orx { d, a, b } | Instr::Mac { d, a, b } => f3(d, a, b),
        Instr::Sllx { d, a, sh } | Instr::Srlx { d, a, sh } => fsh(d, a, sh),
        Instr::Rotl { d, sh } | Instr::Rotr { d, sh } => fsh(d, z, sh),
        Instr::Sltux { d, a, b } => f3(d, a, b),
        Instr::Swap { a, b } => f3(a, b, z),
        Instr::Cswap { c, a, b } => f3(c, a, b),
        Instr::Exch { d, a } | Instr::Mxor { d, a } => f3(d, a, z),
        Instr::Bnz { s, off }
        | Instr::Cbnz { s, off }
        | Instr::Bgtz { s, off }
        | Instr::Cbgtz { s, off } => fi(s, off),
        Instr::Bra { off } | Instr::Cbra { off } => off.bits(),
    };
    enc(i.opcode(), field)
}

/// `decode_raw`: the instruction an opcode and its fields name, before the
/// canonical check. Opcodes 33..=63 are illegal.
pub fn decode_raw(w: u32) -> Instr {
    let f = w & 0x03ff_ffff;
    let d = Reg::from_bits(f >> 21);
    let a = Reg::from_bits(f >> 16);
    let b = Reg::from_bits(f >> 11);
    let sh = Reg::from_bits(f >> 6);
    let imm = (f & 0xffff) as u16;
    let off = Off26::from_bits(f);
    match w >> 26 {
        0 => Instr::Halt,
        1 => Instr::Add { d, s: a },
        2 => Instr::Sub { d, s: a },
        3 => Instr::Xor { d, s: a },
        4 => Instr::Neg { d },
        5 => Instr::Addi { d, imm },
        6 => Instr::Xori { d, imm },
        7 => Instr::Andx { d, a, b },
        8 => Instr::Orx { d, a, b },
        9 => Instr::Mac { d, a, b },
        10 => Instr::Sllx { d, a, sh },
        11 => Instr::Srlx { d, a, sh },
        12 => Instr::Swap { a: d, b: a },
        13 => Instr::Cswap { c: d, a, b },
        14 => Instr::Exch { d, a },
        15 => Instr::Mxor { d, a },
        16 => Instr::Bnz { s: d, off: imm },
        17 => Instr::Cbnz { s: d, off: imm },
        18 => Instr::Bgtz { s: d, off: imm },
        19 => Instr::Cbgtz { s: d, off: imm },
        20 => Instr::Bra { off },
        21 => Instr::Cbra { off },
        22 => Instr::Swapbr { d },
        23 => Instr::Park { d },
        24 => Instr::Wake { d },
        25 => Instr::Parkz { d },
        26 => Instr::Wakez { d },
        27 => Instr::Burn { d },
        28 => Instr::In { d },
        29 => Instr::Out { s: d },
        30 => Instr::Rotl { d, sh },
        31 => Instr::Rotr { d, sh },
        32 => Instr::Sltux { d, a, b },
        _ => Instr::Illegal,
    }
}

/// `decode`: a word decodes only if it is the canonical encoding of its
/// instruction (every reserved bit 0); otherwise it is [`Instr::Illegal`].
pub fn decode(w: u32) -> Instr {
    let i = decode_raw(w);
    if encode(i) == w { i } else { Instr::Illegal }
}
