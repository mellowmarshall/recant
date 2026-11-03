//! The instruction mix of a run: the testbench's histogram of retired
//! instructions by key (`sim.rs`), classified here into the classes of the
//! energy model ([`crate::model`]), and the line between the workloads
//! that are simulated at gate level and those that are modeled.
//!
//! A key is 11 bits of a retired instruction, from PicoRV32's formal
//! interface: bits 0–4 are instruction bits 6:2 (the major opcode), bits
//! 5–7 `funct3` (instruction bits 14:12), bit 8 instruction bit 25 (the
//! M extension's `funct7`), bit 9 instruction bit 30 (`sub`, `sra`,
//! `srai`), bit 10 whether the next PC differs from PC + 4. The classes
//! follow the RV32IM base opcode map (the RISC-V unprivileged
//! specification, chapter "RV32/64G Instruction Set Listings").

/// The most RTL cycles a workload may take to be simulated at gate level;
/// longer ones are modeled. On the Baseline A host one workload's `gate`
/// and `power` steps (timed and zero-delay runs, two power analyses) took
/// about 5.3 ms of wall time per cycle in the slice 3 run (#135), and the
/// timed VCD about 33 kB per cycle, so this bounds a workload at about
/// half an hour and 10 GB.
pub const GATE_MAX_CYCLES: u64 = 300_000;

/// The cycle limit of every simulation: the longest modeled workload
/// must finish within it in RTL.
pub const SIM_MAX_CYCLES: u64 = 400_000_000;

/// An instruction class of the energy model.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Class {
    /// Register and immediate arithmetic, logic and compares; `lui`,
    /// `auipc`.
    Alu,
    /// Shifts by a register or an immediate (PicoRV32's two-stage shifter
    /// takes a cycle per 4 or 1 bit positions).
    Shift,
    /// `mul`, `mulh`, `mulhsu`, `mulhu` (sequential multiplier).
    Mul,
    /// `div`, `divu`, `rem`, `remu` (sequential divider).
    Div,
    /// Loads.
    Load,
    /// Stores.
    Store,
    /// Conditional branches that were taken.
    BranchTaken,
    /// Conditional branches that fell through.
    BranchNotTaken,
    /// `jal` and `jalr`.
    Jump,
    /// Anything else (`fence`, system instructions): none is expected.
    Other,
}

/// The classes, in report order.
pub const CLASSES: [Class; 10] = [
    Class::Alu,
    Class::Shift,
    Class::Mul,
    Class::Div,
    Class::Load,
    Class::Store,
    Class::BranchTaken,
    Class::BranchNotTaken,
    Class::Jump,
    Class::Other,
];

impl Class {
    /// The class's name in reports.
    pub fn name(self) -> &'static str {
        match self {
            Class::Alu => "alu",
            Class::Shift => "shift",
            Class::Mul => "mul",
            Class::Div => "div",
            Class::Load => "load",
            Class::Store => "store",
            Class::BranchTaken => "branch taken",
            Class::BranchNotTaken => "branch not taken",
            Class::Jump => "jump",
            Class::Other => "other",
        }
    }
}

/// The key of instruction word `insn` whose next PC was other than PC + 4
/// when `redirected` (the testbench computes the same bits in Verilog).
pub fn key(insn: u32, redirected: bool) -> u16 {
    let bits = |hi: u32, lo: u32| (insn >> lo) & ((1 << (hi - lo + 1)) - 1);
    (bits(6, 2) | bits(14, 12) << 5 | bits(25, 25) << 8 | bits(30, 30) << 9) as u16
        | u16::from(redirected) << 10
}

/// The class of an instruction key ([`key`]).
pub fn classify(key: u16) -> Class {
    let opcode = key & 0x1f;
    let funct3 = (key >> 5) & 7;
    let m_ext = key & 1 << 8 != 0;
    let redirected = key & 1 << 10 != 0;
    let shift = funct3 == 0b001 || funct3 == 0b101;
    match opcode {
        // LOAD, STORE
        0b00000 => Class::Load,
        0b01000 => Class::Store,
        // OP-IMM: slli, srli, srai have funct3 001 and 101
        0b00100 if shift => Class::Shift,
        0b00100 => Class::Alu,
        // OP: funct7 0000001 is the M extension, funct3 0–3 the
        // multiplies and 4–7 the divides and remainders
        0b01100 if m_ext && funct3 < 4 => Class::Mul,
        0b01100 if m_ext => Class::Div,
        0b01100 if shift => Class::Shift,
        0b01100 => Class::Alu,
        // LUI, AUIPC
        0b01101 | 0b00101 => Class::Alu,
        // BRANCH
        0b11000 if redirected => Class::BranchTaken,
        0b11000 => Class::BranchNotTaken,
        // JALR, JAL
        0b11001 | 0b11011 => Class::Jump,
        _ => Class::Other,
    }
}

/// Retired instructions per class, in [`CLASSES`] order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Mix(pub [u64; CLASSES.len()]);

impl Mix {
    /// The mix of a histogram by key (`SimRun::insns`).
    pub fn of(insns: &[(u16, u64)]) -> Self {
        let mut m = [0; CLASSES.len()];
        for &(k, n) in insns {
            let c = classify(k);
            m[CLASSES
                .iter()
                .position(|&x| x == c)
                .expect("every class is listed")] += n;
        }
        Mix(m)
    }

    /// The count of class `c`.
    pub fn get(&self, c: Class) -> u64 {
        self.0[CLASSES
            .iter()
            .position(|&x| x == c)
            .expect("every class is listed")]
    }

    /// All retired instructions.
    pub fn total(&self) -> u64 {
        self.0.iter().sum()
    }

    /// The fetches a run makes beyond its retired instructions, less a
    /// constant of the run's start and end: PicoRV32 fetches one
    /// instruction more than it retires for each taken branch (it has
    /// already fetched the next one), and none for a jump (it resolves
    /// jumps before the next fetch). So the fetch count checks the
    /// histogram's branch outcomes ([`crate::summary`]).
    pub fn extra_fetches(&self) -> u64 {
        self.get(Class::BranchTaken)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classes_of_assembled_instructions() {
        // encodings from LLVM's assembler (`llvm-mc -triple=riscv32
        // -mattr=+m -show-encoding`), not from this module's tables
        use Class::*;
        let cases: [(&str, u32, Class); 25] = [
            ("add ra, sp, gp", 0x0031_00b3, Alu),
            ("sub a0, a1, a2", 0x40c5_8533, Alu),
            ("addi a0, a0, -1", 0xfff5_0513, Alu),
            ("sltu a0, a1, a2", 0x00c5_b533, Alu),
            ("lui a1, 18", 0x0001_25b7, Alu),
            ("auipc a0, 1", 0x0000_1517, Alu),
            ("sll a0, a1, a2", 0x00c5_9533, Shift),
            ("srai a0, a0, 3", 0x4035_5513, Shift),
            ("srli a0, a0, 31", 0x01f5_5513, Shift),
            ("slli a0, a0, 1", 0x0015_1513, Shift),
            ("sra a0, a1, a2", 0x40c5_d533, Shift),
            ("mul a0, a1, a2", 0x02c5_8533, Mul),
            ("mulhu a0, a1, a2", 0x02c5_b533, Mul),
            ("div a0, a1, a2", 0x02c5_c533, Div),
            ("remu a0, a1, a2", 0x02c5_f533, Div),
            ("lw a0, 0(a1)", 0x0005_a503, Load),
            ("lbu a0, 3(a1)", 0x0035_c503, Load),
            ("sw a0, 4(a1)", 0x00a5_a223, Store),
            ("sb a0, 1(a1)", 0x00a5_80a3, Store),
            ("beq a0, a1, 8", 0x00b5_0463, BranchNotTaken),
            ("bltu a0, a1, -8", 0xfeb5_6ce3, BranchNotTaken),
            ("jal 16", 0x0100_00ef, Jump),
            ("jalr a5", 0x0007_80e7, Jump),
            ("fence", 0x0ff0_000f, Other),
            ("ebreak", 0x0010_0073, Other),
        ];
        for (asm, insn, class) in cases {
            assert_eq!(classify(key(insn, false)), class, "{asm}");
        }
        assert_eq!(classify(key(0x00b5_0463, true)), BranchTaken);
        assert_eq!(classify(key(0x0100_00ef, true)), Jump);
    }

    #[test]
    fn mix_sums_by_class() {
        let add = key(0x0031_00b3, false);
        let sub = key(0x40c5_8533, false);
        let lw = key(0x0005_a503, false);
        let m = Mix::of(&[(add, 3), (sub, 4), (lw, 5)]);
        assert_eq!(
            (m.get(Class::Alu), m.get(Class::Load), m.total()),
            (7, 5, 12)
        );
    }
}
