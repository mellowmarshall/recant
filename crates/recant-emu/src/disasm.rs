//! The disassembler: instruction text in the README's assembly syntax.
//!
//! The text assembles back to the same word: `ADDI` immediates and branch
//! offsets print signed, `XORI` immediates unsigned, and a word that does
//! not decode prints as a `.word` directive.

use std::fmt::{self, Write};

use crate::encoding::decode;
use crate::isa::{Instr, Reg};

impl fmt::Display for Reg {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "r{}", self.index())
    }
}

impl fmt::Display for Instr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let n = self.mnemonic();
        match *self {
            Instr::Halt | Instr::Illegal => write!(f, "{n}"),
            Instr::Add { d, s } | Instr::Sub { d, s } | Instr::Xor { d, s } => {
                write!(f, "{n} {d}, {s}")
            }
            Instr::Neg { d }
            | Instr::Swapbr { d }
            | Instr::Park { d }
            | Instr::Wake { d }
            | Instr::Parkz { d }
            | Instr::Wakez { d }
            | Instr::Burn { d }
            | Instr::In { d }
            | Instr::Out { s: d } => write!(f, "{n} {d}"),
            Instr::Addi { d, imm } => write!(f, "{n} {d}, {}", imm as i16),
            Instr::Xori { d, imm } => write!(f, "{n} {d}, {imm}"),
            Instr::Andx { d, a, b }
            | Instr::Orx { d, a, b }
            | Instr::Mac { d, a, b }
            | Instr::Sltux { d, a, b } => write!(f, "{n} {d}, {a}, {b}"),
            Instr::Sllx { d, a, sh } | Instr::Srlx { d, a, sh } => {
                write!(f, "{n} {d}, {a}, {}", sh.index())
            }
            Instr::Rotl { d, sh } | Instr::Rotr { d, sh } => write!(f, "{n} {d}, {}", sh.index()),
            Instr::Swap { a, b } => write!(f, "{n} {a}, {b}"),
            Instr::Cswap { c, a, b } => write!(f, "{n} {c}, {a}, {b}"),
            Instr::Exch { d, a } | Instr::Mxor { d, a } => write!(f, "{n} {d}, [{a}]"),
            Instr::Bnz { s, off }
            | Instr::Cbnz { s, off }
            | Instr::Bgtz { s, off }
            | Instr::Cbgtz { s, off } => write!(f, "{n} {s}, {}", off as i16),
            Instr::Bra { off } | Instr::Cbra { off } => write!(f, "{n} {}", off.sext() as i32),
        }
    }
}

/// The text of one program word: its instruction, or a `.word` directive
/// if it does not decode.
pub fn word_text(w: u32) -> String {
    match decode(w) {
        Instr::Illegal => format!(".word {w:#010x}"),
        i => i.to_string(),
    }
}

/// A listing of a program: one line per word, with its index and its hex
/// encoding in a comment. The listing assembles back to the same words.
pub fn disassemble(prog: &[u32]) -> String {
    let mut listing = String::new();
    let mut text = String::new();
    for (pc, &w) in prog.iter().enumerate() {
        text.clear();
        match decode(w) {
            Instr::Illegal => write!(text, ".word {w:#010x}").unwrap(),
            instruction => write!(text, "{instruction}").unwrap(),
        }
        writeln!(listing, "    {text:<28} ; {pc:>4}: {w:08x}").unwrap();
    }
    listing
}
