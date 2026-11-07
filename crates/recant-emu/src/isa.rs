//! The PISA-T v0.1 instructions (`type Instr` of `spec/isa/isa.bend`).
//!
//! Field widths are those of the spec: a register field is 5 bits, an
//! immediate or short offset 16 bits, a long offset 26 bits. [`Reg`] and
//! [`Off26`] hold only values that fit their field, so every [`Instr`] is an
//! instruction of the spec.

/// A 5-bit register field, `r0`..`r31`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Reg(u8);

impl Reg {
    /// The register `r0`, which always reads 0.
    pub const ZERO: Reg = Reg(0);

    /// The register with number `n`, if `n` fits in 5 bits.
    pub fn new(n: u32) -> Option<Reg> {
        u8::try_from(n).ok().filter(|&n| n < 32).map(Reg)
    }

    /// The register named by the low 5 bits of `bits`.
    pub fn from_bits(bits: u32) -> Reg {
        Reg((bits & 0x1f) as u8)
    }

    /// The register number, 0..=31.
    pub fn index(self) -> usize {
        usize::from(self.0)
    }

    /// The register number as a field value.
    pub fn bits(self) -> u32 {
        u32::from(self.0)
    }
}

/// A 26-bit offset field (`BRA`, `CBRA`), stored as its raw bits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Off26(u32);

impl Off26 {
    /// The field made of the low 26 bits of `bits`.
    pub fn from_bits(bits: u32) -> Off26 {
        Off26(bits & 0x03ff_ffff)
    }

    /// The raw 26 field bits.
    pub fn bits(self) -> u32 {
        self.0
    }

    /// The offset sign-extended to 32 bits (`sext26`).
    pub fn sext(self) -> u32 {
        (((self.0 << 6) as i32) >> 6) as u32
    }
}

/// The width of the short offset field (`off16`) of `BNZ`, `CBNZ`, `BGTZ`
/// and `CBGTZ`: their `off` is a `u16`.
pub const OFF16_BITS: u32 = u16::BITS;

/// `sext16`: a 16-bit field sign-extended to 32 bits.
pub fn sext16(v: u16) -> u32 {
    i32::from(v as i16) as u32
}

/// `zext16`: a 16-bit field zero-extended to 32 bits.
pub fn zext16(v: u16) -> u32 {
    u32::from(v)
}

/// One PISA-T instruction. Variant and field names follow `isa.bend`.
#[allow(missing_docs)] // the fields are the register and immediate fields of the spec
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Instr {
    /// Opcode 0: stop in both directions (`THalt`).
    Halt,
    /// Opcode 1: `rd += rs`.
    Add { d: Reg, s: Reg },
    /// Opcode 2: `rd -= rs`.
    Sub { d: Reg, s: Reg },
    /// Opcode 3: `rd ^= rs`.
    Xor { d: Reg, s: Reg },
    /// Opcode 4: `rd := -rd`.
    Neg { d: Reg },
    /// Opcode 5: `rd += sext(imm)`.
    Addi { d: Reg, imm: u16 },
    /// Opcode 6: `rd ^= zext(imm)`.
    Xori { d: Reg, imm: u16 },
    /// Opcode 7: `rd ^= ra & rb`.
    Andx { d: Reg, a: Reg, b: Reg },
    /// Opcode 8: `rd ^= ra | rb`.
    Orx { d: Reg, a: Reg, b: Reg },
    /// Opcode 9: `rd += ra * rb` (low 32 bits).
    Mac { d: Reg, a: Reg, b: Reg },
    /// Opcode 10: `rd ^= ra << sh`.
    Sllx { d: Reg, a: Reg, sh: Reg },
    /// Opcode 11: `rd ^= ra >> sh` (logical).
    Srlx { d: Reg, a: Reg, sh: Reg },
    /// Opcode 12: exchange `ra` and `rb`.
    Swap { a: Reg, b: Reg },
    /// Opcode 13: if `rc != 0`, exchange `ra` and `rb` (Fredkin).
    Cswap { c: Reg, a: Reg, b: Reg },
    /// Opcode 14: exchange `rd` and `mem[ra]`.
    Exch { d: Reg, a: Reg },
    /// Opcode 15: `rd ^= mem[ra]`.
    Mxor { d: Reg, a: Reg },
    /// Opcode 16: if `rs != 0`, `BR := sext(off)`.
    Bnz { s: Reg, off: u16 },
    /// Opcode 17: come-from of `BNZ`.
    Cbnz { s: Reg, off: u16 },
    /// Opcode 18: if `rs > 0` (signed), `BR := sext(off)`.
    Bgtz { s: Reg, off: u16 },
    /// Opcode 19: come-from of `BGTZ`.
    Cbgtz { s: Reg, off: u16 },
    /// Opcode 20: `BR := sext(off)`.
    Bra { off: Off26 },
    /// Opcode 21: come-from of `BRA`.
    Cbra { off: Off26 },
    /// Opcode 22: exchange `BR` and `rd`.
    Swapbr { d: Reg },
    /// Opcode 23: park `rd` at the peak (flag 0 -> 1).
    Park { d: Reg },
    /// Opcode 24: wake `rd` (flag 1 -> 0).
    Wake { d: Reg },
    /// Opcode 25: park `rd` as NullZero (flag 0 -> 2; `rd` must be 0).
    Parkz { d: Reg },
    /// Opcode 26: wake `rd` (flag 2 -> 0; `rd` must be 0).
    Wakez { d: Reg },
    /// Opcode 27: `rd := 0`; a horizon.
    Burn { d: Reg },
    /// Opcode 28: `rd := next input` (rd must be 0); a horizon.
    In { d: Reg },
    /// Opcode 29: append `rs` to the output log; a horizon.
    Out { s: Reg },
    /// Opcode 30: `rd := rotl(rd, sh)`.
    Rotl { d: Reg, sh: Reg },
    /// Opcode 31: `rd := rotr(rd, sh)`.
    Rotr { d: Reg, sh: Reg },
    /// Opcode 32: `rd ^= (ra <u rb) ? 1 : 0` (unsigned compare).
    Sltux { d: Reg, a: Reg, b: Reg },
    /// Opcodes 33..=63 and every non-canonical word: stops with `TDecode`.
    Illegal,
}

impl Instr {
    /// The opcode number of the instruction; 63 for [`Instr::Illegal`], as `encode` writes it.
    pub fn opcode(self) -> u32 {
        match self {
            Instr::Halt => 0,
            Instr::Add { .. } => 1,
            Instr::Sub { .. } => 2,
            Instr::Xor { .. } => 3,
            Instr::Neg { .. } => 4,
            Instr::Addi { .. } => 5,
            Instr::Xori { .. } => 6,
            Instr::Andx { .. } => 7,
            Instr::Orx { .. } => 8,
            Instr::Mac { .. } => 9,
            Instr::Sllx { .. } => 10,
            Instr::Srlx { .. } => 11,
            Instr::Swap { .. } => 12,
            Instr::Cswap { .. } => 13,
            Instr::Exch { .. } => 14,
            Instr::Mxor { .. } => 15,
            Instr::Bnz { .. } => 16,
            Instr::Cbnz { .. } => 17,
            Instr::Bgtz { .. } => 18,
            Instr::Cbgtz { .. } => 19,
            Instr::Bra { .. } => 20,
            Instr::Cbra { .. } => 21,
            Instr::Swapbr { .. } => 22,
            Instr::Park { .. } => 23,
            Instr::Wake { .. } => 24,
            Instr::Parkz { .. } => 25,
            Instr::Wakez { .. } => 26,
            Instr::Burn { .. } => 27,
            Instr::In { .. } => 28,
            Instr::Out { .. } => 29,
            Instr::Rotl { .. } => 30,
            Instr::Rotr { .. } => 31,
            Instr::Sltux { .. } => 32,
            Instr::Illegal => 63,
        }
    }

    /// The assembly mnemonic (README opcode table).
    pub fn mnemonic(self) -> &'static str {
        MNEMONICS
            .get(self.opcode() as usize)
            .copied()
            .unwrap_or("ILLEGAL")
    }

    /// `operands`: the registers the instruction names, each of which must
    /// exist (`TReg`) and, except as [`Instr::wakes`] says, be unparked
    /// (`TPark`). The shift amount of `SLLX`/`SRLX`/`ROTL`/`ROTR` is not a
    /// register.
    pub fn operands(self) -> Operands {
        match self {
            Instr::Halt | Instr::Bra { .. } | Instr::Cbra { .. } | Instr::Illegal => {
                Operands::of(&[])
            }
            Instr::Add { d, s } | Instr::Sub { d, s } | Instr::Xor { d, s } => {
                Operands::of(&[d, s])
            }
            Instr::Andx { d, a, b }
            | Instr::Orx { d, a, b }
            | Instr::Mac { d, a, b }
            | Instr::Sltux { d, a, b } => Operands::of(&[d, a, b]),
            Instr::Sllx { d, a, .. } | Instr::Srlx { d, a, .. } => Operands::of(&[d, a]),
            Instr::Swap { a, b } => Operands::of(&[a, b]),
            Instr::Cswap { c, a, b } => Operands::of(&[c, a, b]),
            Instr::Exch { d, a } | Instr::Mxor { d, a } => Operands::of(&[d, a]),
            Instr::Bnz { s, .. }
            | Instr::Cbnz { s, .. }
            | Instr::Bgtz { s, .. }
            | Instr::Cbgtz { s, .. }
            | Instr::Out { s } => Operands::of(&[s]),
            Instr::Neg { d }
            | Instr::Addi { d, .. }
            | Instr::Xori { d, .. }
            | Instr::Swapbr { d }
            | Instr::Park { d }
            | Instr::Wake { d }
            | Instr::Parkz { d }
            | Instr::Wakez { d }
            | Instr::Burn { d }
            | Instr::In { d }
            | Instr::Rotl { d, .. }
            | Instr::Rotr { d, .. } => Operands::of(&[d]),
        }
    }

    /// `wakes`: the forward step names a parked register (`WAKE`, `WAKEZ`),
    /// so the forward operand check skips the park test.
    pub fn wakes(self) -> bool {
        matches!(self, Instr::Wake { .. } | Instr::Wakez { .. })
    }

    /// `bwakes`: the backward step names a parked register (`PARK`,
    /// `PARKZ`, whose backward forms wake), so the backward operand check
    /// skips the park test.
    pub fn bwakes(self) -> bool {
        matches!(self, Instr::Park { .. } | Instr::Parkz { .. })
    }

    /// A horizon (`BURN`, `IN_EXCH`, `OUT_COMMIT`): runs forward only.
    pub fn is_horizon(self) -> bool {
        matches!(
            self,
            Instr::Burn { .. } | Instr::In { .. } | Instr::Out { .. }
        )
    }
}

/// Mnemonics indexed by opcode 0..=32.
pub const MNEMONICS: [&str; 33] = [
    "HALT",
    "ADD",
    "SUB",
    "XOR",
    "NEG",
    "ADDI",
    "XORI",
    "ANDX",
    "ORX",
    "MAC",
    "SLLX",
    "SRLX",
    "SWAP",
    "CSWAP",
    "EXCH",
    "MXOR",
    "BNZ",
    "CBNZ",
    "BGTZ",
    "CBGTZ",
    "BRA",
    "CBRA",
    "SWAPBR",
    "PARK",
    "WAKE",
    "PARKZ",
    "WAKEZ",
    "BURN",
    "IN_EXCH",
    "OUT_COMMIT",
    "ROTL",
    "ROTR",
    "SLTUX",
];

/// The registers an instruction names ([`Instr::operands`]), in order: at
/// most three, kept in place, so a step reads them without allocating
/// (#282).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Operands {
    regs: [Reg; 3],
    len: u8,
}

impl Operands {
    /// The operands `regs` (at most three).
    fn of(regs: &[Reg]) -> Operands {
        let mut o = Operands {
            regs: [Reg::ZERO; 3],
            len: regs.len() as u8,
        };
        o.regs[..regs.len()].copy_from_slice(regs);
        o
    }
}

impl std::ops::Deref for Operands {
    type Target = [Reg];

    fn deref(&self) -> &[Reg] {
        &self.regs[..usize::from(self.len)]
    }
}

impl IntoIterator for Operands {
    type Item = Reg;
    type IntoIter = std::iter::Take<std::array::IntoIter<Reg, 3>>;

    fn into_iter(self) -> Self::IntoIter {
        self.regs.into_iter().take(usize::from(self.len))
    }
}
