//! Encoding [R-ENC]: round trip over every opcode and field extreme, the
//! field positions of the README's table, every reserved bit making a word
//! illegal, and the disassembler's text assembling back to the same word.

use recant_emu::asm::assemble;
use recant_emu::disasm::word_text;
use recant_emu::encoding::{decode, decode_raw, encode};
use recant_emu::isa::{Instr, Off26, Reg};

const REGS: [u32; 4] = [0, 1, 16, 31];
const IMMS: [u16; 6] = [0, 1, 0x7fff, 0x8000, 0xfffe, 0xffff];
const OFF26S: [u32; 6] = [0, 1, 0x01ff_ffff, 0x0200_0000, 0x03ff_fffe, 0x03ff_ffff];

/// Field masks by layout, written from the README's encoding table.
const F1: u32 = 0x1f << 21;
const F2: u32 = 0x1f << 16;
const F3: u32 = 0x1f << 11;
const SH: u32 = 0x1f << 6;
const IMM: u32 = 0xffff;
const OFF26: u32 = 0x03ff_ffff;

fn r(n: u32) -> Reg {
    Reg::new(n).unwrap()
}

/// Every instruction with every combination of field extremes, and the mask
/// of the bits its fields own (README table).
fn samples() -> Vec<(Instr, u32)> {
    let mut v = vec![(Instr::Halt, 0)];
    for &d in &REGS {
        let d = r(d);
        for i in [
            Instr::Neg { d },
            Instr::Swapbr { d },
            Instr::Park { d },
            Instr::Wake { d },
            Instr::Parkz { d },
            Instr::Wakez { d },
            Instr::Burn { d },
            Instr::In { d },
            Instr::Out { s: d },
        ] {
            v.push((i, F1));
        }
        for &imm in &IMMS {
            v.push((Instr::Addi { d, imm }, F1 | IMM));
            v.push((Instr::Xori { d, imm }, F1 | IMM));
            v.push((Instr::Bnz { s: d, off: imm }, F1 | IMM));
            v.push((Instr::Cbnz { s: d, off: imm }, F1 | IMM));
            v.push((Instr::Bgtz { s: d, off: imm }, F1 | IMM));
            v.push((Instr::Cbgtz { s: d, off: imm }, F1 | IMM));
        }
        for &sh in &REGS {
            v.push((Instr::Rotl { d, sh: r(sh) }, F1 | SH));
            v.push((Instr::Rotr { d, sh: r(sh) }, F1 | SH));
        }
        for &a in &REGS {
            let a = r(a);
            v.push((Instr::Add { d, s: a }, F1 | F2));
            v.push((Instr::Sub { d, s: a }, F1 | F2));
            v.push((Instr::Xor { d, s: a }, F1 | F2));
            v.push((Instr::Swap { a: d, b: a }, F1 | F2));
            v.push((Instr::Exch { d, a }, F1 | F2));
            v.push((Instr::Mxor { d, a }, F1 | F2));
            for &b in &REGS {
                let b = r(b);
                v.push((Instr::Andx { d, a, b }, F1 | F2 | F3));
                v.push((Instr::Orx { d, a, b }, F1 | F2 | F3));
                v.push((Instr::Mac { d, a, b }, F1 | F2 | F3));
                v.push((Instr::Sltux { d, a, b }, F1 | F2 | F3));
                v.push((Instr::Cswap { c: d, a, b }, F1 | F2 | F3));
                v.push((Instr::Sllx { d, a, sh: b }, F1 | F2 | SH));
                v.push((Instr::Srlx { d, a, sh: b }, F1 | F2 | SH));
            }
        }
    }
    for &o in &OFF26S {
        v.push((
            Instr::Bra {
                off: Off26::from_bits(o),
            },
            OFF26,
        ));
        v.push((
            Instr::Cbra {
                off: Off26::from_bits(o),
            },
            OFF26,
        ));
    }
    v
}

#[test]
fn decode_encode_round_trips_every_opcode_and_extreme() {
    let s = samples();
    let ops: std::collections::BTreeSet<u32> = s.iter().map(|(i, _)| i.opcode()).collect();
    assert_eq!(ops, (0..33).collect());
    for (i, _) in s {
        let w = encode(i);
        assert_eq!(w >> 26, i.opcode(), "{i:?}");
        assert_eq!(decode(w), i, "{i:?} {w:#010x}");
    }
}

#[test]
fn field_positions_follow_the_readme_table() {
    let x = |op: u32, rest: u32| (op << 26) | rest;
    assert_eq!(
        encode(Instr::Add { d: r(3), s: r(5) }),
        x(1, (3 << 21) | (5 << 16))
    );
    assert_eq!(
        encode(Instr::Swap { a: r(7), b: r(9) }),
        x(12, (7 << 21) | (9 << 16))
    );
    assert_eq!(
        encode(Instr::Cswap {
            c: r(1),
            a: r(2),
            b: r(3)
        }),
        x(13, (1 << 21) | (2 << 16) | (3 << 11))
    );
    assert_eq!(
        encode(Instr::Sllx {
            d: r(1),
            a: r(2),
            sh: r(3)
        }),
        x(10, (1 << 21) | (2 << 16) | (3 << 6))
    );
    assert_eq!(
        encode(Instr::Exch { d: r(31), a: r(30) }),
        x(14, (31 << 21) | (30 << 16))
    );
    assert_eq!(
        encode(Instr::Bgtz {
            s: r(4),
            off: 0xabcd
        }),
        x(18, (4 << 21) | 0xabcd)
    );
    assert_eq!(
        encode(Instr::Cbra {
            off: Off26::from_bits(0x0123_4567)
        }),
        x(21, 0x0123_4567)
    );
    assert_eq!(encode(Instr::Out { s: r(6) }), x(29, 6 << 21));
    assert_eq!(
        encode(Instr::Rotl { d: r(1), sh: r(5) }),
        x(30, (1 << 21) | (5 << 6))
    );
    assert_eq!(
        encode(Instr::Rotr {
            d: r(31),
            sh: r(31)
        }),
        x(31, (31 << 21) | (31 << 6))
    );
    assert_eq!(
        encode(Instr::Sltux {
            d: r(3),
            a: r(4),
            b: r(5)
        }),
        x(32, (3 << 21) | (4 << 16) | (5 << 11))
    );
    assert_eq!(encode(Instr::Illegal), 63 << 26);
}

/// Setting any one reserved bit of a canonical word gives an illegal word;
/// changing any one field bit gives another canonical word.
#[test]
fn every_reserved_bit_makes_the_word_illegal() {
    for (i, mask) in samples() {
        let w = encode(i);
        for b in 0..26 {
            let v = w ^ (1 << b);
            if mask & (1 << b) == 0 {
                assert_eq!(decode(v), Instr::Illegal, "{i:?}: bit {b}");
                assert_ne!(decode_raw(v), Instr::Illegal, "{i:?}: bit {b}");
            } else {
                assert_eq!(encode(decode(v)), v, "{i:?}: bit {b}");
            }
        }
    }
}

/// Opcodes 33..=63 are illegal with any fields.
#[test]
fn opcodes_33_to_63_are_illegal() {
    for op in 33..64u32 {
        for f in [0, 1, 0x0020_0000, 0x03ff_ffff, 0x0155_5555] {
            assert_eq!(decode((op << 26) | f), Instr::Illegal, "op {op} f {f:#x}");
        }
    }
}

/// The disassembly of every sample assembles back to the same word, and so
/// does that of illegal words.
#[test]
fn disassembly_assembles_back() {
    let mut ws: Vec<u32> = samples().into_iter().map(|(i, _)| encode(i)).collect();
    ws.extend([0x0441_0001, 0x7800_0000, 0x8400_0000, 0xffff_ffff, 63 << 26]);
    let src: String = ws.iter().map(|&w| word_text(w) + "\n").collect();
    let p = assemble(&src).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(p.machine.prog, ws);
}
