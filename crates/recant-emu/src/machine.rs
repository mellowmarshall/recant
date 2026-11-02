//! The PISA-T machine state (`type Mach` of `spec/isa/isa.bend`) and the
//! reasons a machine stops (`type Why`).

use std::collections::VecDeque;
use std::fmt;

use crate::isa::Reg;

/// The direction of execution (`dir`: `False` = forward, `True` = backward).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Dir {
    /// DIR = 0.
    Forward,
    /// DIR = 1.
    Backward,
}

impl Dir {
    /// The other direction.
    pub fn flip(self) -> Dir {
        match self {
            Dir::Forward => Dir::Backward,
            Dir::Backward => Dir::Forward,
        }
    }
}

/// Why a step stopped (`type Why`). The names are the spec's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Trap {
    /// `HALT`, in either direction.
    THalt,
    /// The PC is past the end of program memory.
    TPc,
    /// The word at the PC is not the canonical encoding of an instruction.
    TDecode,
    /// Two operands that must differ name the same register.
    TAlias,
    /// A write target is r0.
    TZero,
    /// A named register is past the end of the register file or park flags.
    TReg,
    /// A named register is parked (or, for a wake, not in the park state
    /// the wake needs: flag 1 for `WAKE`, 2 for `WAKEZ`).
    TPark,
    /// A data address is past the end of data memory.
    TMem,
    /// BR is wrong for the instruction: not 0, or not the come-from offset.
    TCome,
    /// A register that must be 0 is not.
    TNull,
    /// `IN_EXCH` with an empty input stream.
    TIn,
    /// A backward step onto a horizon.
    THorizon,
}

impl Trap {
    /// Every trap, in the order of `type Why`.
    pub const ALL: [Trap; 12] = [
        Trap::THalt,
        Trap::TPc,
        Trap::TDecode,
        Trap::TAlias,
        Trap::TZero,
        Trap::TReg,
        Trap::TPark,
        Trap::TMem,
        Trap::TCome,
        Trap::TNull,
        Trap::TIn,
        Trap::THorizon,
    ];

    /// The trap with the spec name `name` (for example `"TCome"`).
    pub fn from_name(name: &str) -> Option<Trap> {
        Trap::ALL.into_iter().find(|t| t.to_string() == name)
    }
}

impl fmt::Display for Trap {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self, f)
    }
}

/// Park flag of a live register.
pub const LIVE: u32 = 0;
/// Park flag of a register parked at the peak by `PARK` (woken by `WAKE`).
pub const PEAK: u32 = 1;
/// Park flag of a register parked as NullZero by `PARKZ` (woken by `WAKEZ`).
pub const NULL_ZERO: u32 = 2;

/// The machine state. Field for field the spec's `Mach`, except that the
/// output log is kept in emission order (the spec conses each new word onto
/// the front of its list).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Machine {
    /// Program counter (an instruction index).
    pub pc: u32,
    /// Branch register, two's complement.
    pub br: u32,
    /// Direction.
    pub dir: Dir,
    /// Register file. Index 0 is stored but r0 always reads 0.
    pub regs: Vec<u32>,
    /// Park flags, one word per register: [`LIVE`], [`PEAK`] (`PARK`) or
    /// [`NULL_ZERO`] (`PARKZ`); any other value fails every check.
    pub park: Vec<u32>,
    /// Data memory.
    pub mem: Vec<u32>,
    /// Program memory: encoded instruction words.
    pub prog: Vec<u32>,
    /// Input stream; `IN_EXCH` takes from the front.
    pub input: VecDeque<u32>,
    /// Output log, oldest first.
    pub output: Vec<u32>,
}

impl Machine {
    /// A machine at PC 0, BR 0, forward, with `nregs` zero registers and
    /// park flags, `mem_words` zero data words and program `prog`.
    pub fn new(prog: Vec<u32>, nregs: usize, mem_words: usize) -> Machine {
        Machine {
            pc: 0,
            br: 0,
            dir: Dir::Forward,
            regs: vec![0; nregs],
            park: vec![0; nregs],
            mem: vec![0; mem_words],
            prog,
            input: VecDeque::new(),
            output: Vec::new(),
        }
    }

    /// `reg`: the value of register `r`; r0 and registers past the end of
    /// the file read 0.
    pub fn reg(&self, r: Reg) -> u32 {
        match r.index() {
            0 => 0,
            i => self.regs.get(i).copied().unwrap_or(0),
        }
    }

    /// `setreg`: write register `r`; a write past the end changes nothing
    /// (the spec's `set`).
    pub fn set_reg(&mut self, r: Reg, v: u32) {
        if let Some(x) = self.regs.get_mut(r.index()) {
            *x = v;
        }
    }

    /// The park flag of `r`; past the end reads 0 (the spec's `get`).
    pub fn park_flag(&self, r: Reg) -> u32 {
        self.park.get(r.index()).copied().unwrap_or(0)
    }

    /// `setpk`: set the park flag of `r` to `v`; past the end changes
    /// nothing (the spec's `set`).
    pub fn set_park(&mut self, r: Reg, v: u32) {
        if let Some(x) = self.park.get_mut(r.index()) {
            *x = v;
        }
    }

    /// `rexists`: `r` is inside both the register file and the park flags.
    pub fn exists(&self, r: Reg) -> bool {
        r.index() < self.regs.len() && r.index() < self.park.len()
    }

    /// `parked`: the flag is exactly `v` ([`PEAK`] or [`NULL_ZERO`]).
    pub fn parked(&self, r: Reg, v: u32) -> bool {
        self.park_flag(r) == v
    }

    /// `unparked`: the flag is exactly [`LIVE`].
    pub fn unparked(&self, r: Reg) -> bool {
        self.park_flag(r) == LIVE
    }

    /// `addr_ok`: the address in register `a` is inside data memory.
    pub fn addr_ok(&self, a: Reg) -> bool {
        (self.reg(a) as usize) < self.mem.len()
    }

    /// The same machine running in direction `dir`.
    pub fn with_dir(&self, dir: Dir) -> Machine {
        Machine {
            dir,
            ..self.clone()
        }
    }
}

/// The result of a step or a run (`type Res`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Res {
    /// The machine is running.
    Run(Machine),
    /// The machine stopped; the machine is as it was before the stopping step.
    Stop(Trap, Machine),
}

impl Res {
    /// The machine, running or stopped.
    pub fn machine(&self) -> &Machine {
        match self {
            Res::Run(m) | Res::Stop(_, m) => m,
        }
    }

    /// The trap if the machine stopped.
    pub fn trap(&self) -> Option<Trap> {
        match self {
            Res::Run(_) => None,
            Res::Stop(t, _) => Some(*t),
        }
    }
}
