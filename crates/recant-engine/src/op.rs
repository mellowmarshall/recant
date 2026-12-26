//! The PE operation set: the reversible word-level operations of one
//! processing element (spec/engine/README.md, "Processing element").
//!
//! The ALU operations are PISA-T v0.1 operations (`spec/isa/README.md`)
//! with the same names, operand rules and semantics; the engine adds
//! [`Op::Mulhx`], [`Op::Msub`] (the backward form of `MAC`, issuable
//! forward), the link and port operations and [`Op::Nop`]. Every operation
//! is a bijection on the PE's state; [`Op::inverse`] is its undo.

/// Registers per PE (as PISA-T: r0..r31, r0 reads 0).
pub const NREGS: usize = 32;

/// A register index, 0..[`NREGS`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Reg(u8);

impl Reg {
    /// r0, which always reads 0 and is never a write target.
    pub const ZERO: Reg = Reg(0);

    /// Register `n`, if `n < NREGS`.
    pub const fn new(n: u8) -> Option<Reg> {
        if (n as usize) < NREGS {
            Some(Reg(n))
        } else {
            None
        }
    }

    /// Register `n`; panics unless `n < NREGS` (for mapping code with
    /// fixed register numbers).
    pub const fn r(n: u8) -> Reg {
        match Reg::new(n) {
            Some(r) => r,
            None => panic!("register out of range"),
        }
    }

    /// The index.
    pub fn index(self) -> usize {
        usize::from(self.0)
    }
}

/// A mesh direction: toward a neighbour PE, or off the array to an edge
/// port.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Dir {
    /// Row − 1.
    N,
    /// Column + 1.
    E,
    /// Row + 1.
    S,
    /// Column − 1.
    W,
}

impl Dir {
    /// All four, in encoding order.
    pub const ALL: [Dir; 4] = [Dir::N, Dir::E, Dir::S, Dir::W];

    /// The opposite direction.
    pub fn opposite(self) -> Dir {
        match self {
            Dir::N => Dir::S,
            Dir::E => Dir::W,
            Dir::S => Dir::N,
            Dir::W => Dir::E,
        }
    }

    /// The encoding (0..4).
    pub fn bits(self) -> u32 {
        self as u32
    }
}

/// One PE operation. `d` is the register written in place, `a`, `b`, `c`,
/// `s` are read; `sh` is a constant shift or rotation amount (0..32).
#[allow(missing_docs)] // the fields are register and shift fields, as in PISA-T
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Op {
    /// No operation (the all-zero configuration word).
    Nop,
    /// `rd += rs`.
    Add { d: Reg, s: Reg },
    /// `rd -= rs`.
    Sub { d: Reg, s: Reg },
    /// `rd ^= rs`.
    Xor { d: Reg, s: Reg },
    /// `rd := -rd`.
    Neg { d: Reg },
    /// `rd ^= ra & rb`.
    Andx { d: Reg, a: Reg, b: Reg },
    /// `rd ^= ra | rb`.
    Orx { d: Reg, a: Reg, b: Reg },
    /// `rd += ra · rb` (low 32 bits).
    Mac { d: Reg, a: Reg, b: Reg },
    /// `rd -= ra · rb` (low 32 bits): `MAC`'s backward form (engine).
    Msub { d: Reg, a: Reg, b: Reg },
    /// `rd ^= high 32 bits of the signed 64-bit product ra · rb` (engine).
    Mulhx { d: Reg, a: Reg, b: Reg },
    /// `rd ^= (ra <u rb)`.
    Sltux { d: Reg, a: Reg, b: Reg },
    /// `rd ^= ra << sh`.
    Sllx { d: Reg, a: Reg, sh: u8 },
    /// `rd ^= ra >> sh` (logical).
    Srlx { d: Reg, a: Reg, sh: u8 },
    /// `rd := rotl(rd, sh)`.
    Rotl { d: Reg, sh: u8 },
    /// `rd := rotr(rd, sh)`.
    Rotr { d: Reg, sh: u8 },
    /// Exchange `ra` and `rb`.
    Swap { a: Reg, b: Reg },
    /// If `rc ≠ 0`, exchange `ra` and `rb` (Fredkin).
    Cswap { c: Reg, a: Reg, b: Reg },
    /// Move `rs` into the outgoing latch (or port) toward `dir`; `rs`
    /// becomes 0 (engine).
    Send { dir: Dir, s: Reg },
    /// Move the word arriving from `dir` into `rd`, which must be 0
    /// (engine).
    Recv { d: Reg, dir: Dir },
    /// `SEND`'s backward form: take the word back from the outgoing latch
    /// (or the end of the port's output FIFO) into `rs`, which must be 0.
    Unsend { dir: Dir, s: Reg },
    /// `RECV`'s backward form: put `rd` back where it came from; `rd`
    /// becomes 0.
    Unrecv { d: Reg, dir: Dir },
}

/// Operation classes, for the timing and cell tables.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Class {
    /// [`Op::Nop`].
    Nop,
    /// XOR-into forms of one gate level: `XOR`, `SLLX`, `SRLX`.
    Xor,
    /// AND/OR then XOR: `ANDX`, `ORX`.
    Logic,
    /// Wire permutations re-buffered once: `ROTL`, `ROTR`, `SWAP`.
    Wire,
    /// `CSWAP` (the #88 Fredkin cell).
    Cswap,
    /// Carry-propagate adder: `ADD`, `SUB`, `NEG`, `SLTUX`.
    Adder,
    /// Low-half multiplier with accumulate: `MAC`, `MSUB`.
    Mul,
    /// Full signed multiplier, high half: `MULHX`.
    MulHigh,
    /// Link and port moves: `SEND`, `RECV`, `UNSEND`, `UNRECV`.
    Move,
}

impl Class {
    /// Every class, in table order.
    pub const ALL: [Class; 9] = [
        Class::Nop,
        Class::Xor,
        Class::Logic,
        Class::Wire,
        Class::Cswap,
        Class::Adder,
        Class::Mul,
        Class::MulHigh,
        Class::Move,
    ];
}

impl Op {
    /// The assembly mnemonic.
    pub fn mnemonic(self) -> &'static str {
        match self {
            Op::Nop => "NOP",
            Op::Add { .. } => "ADD",
            Op::Sub { .. } => "SUB",
            Op::Xor { .. } => "XOR",
            Op::Neg { .. } => "NEG",
            Op::Andx { .. } => "ANDX",
            Op::Orx { .. } => "ORX",
            Op::Mac { .. } => "MAC",
            Op::Msub { .. } => "MSUB",
            Op::Mulhx { .. } => "MULHX",
            Op::Sltux { .. } => "SLTUX",
            Op::Sllx { .. } => "SLLX",
            Op::Srlx { .. } => "SRLX",
            Op::Rotl { .. } => "ROTL",
            Op::Rotr { .. } => "ROTR",
            Op::Swap { .. } => "SWAP",
            Op::Cswap { .. } => "CSWAP",
            Op::Send { .. } => "SEND",
            Op::Recv { .. } => "RECV",
            Op::Unsend { .. } => "UNSEND",
            Op::Unrecv { .. } => "UNRECV",
        }
    }

    /// The operation class.
    pub fn class(self) -> Class {
        match self {
            Op::Nop => Class::Nop,
            Op::Xor { .. } | Op::Sllx { .. } | Op::Srlx { .. } => Class::Xor,
            Op::Andx { .. } | Op::Orx { .. } => Class::Logic,
            Op::Rotl { .. } | Op::Rotr { .. } | Op::Swap { .. } => Class::Wire,
            Op::Cswap { .. } => Class::Cswap,
            Op::Add { .. } | Op::Sub { .. } | Op::Neg { .. } | Op::Sltux { .. } => Class::Adder,
            Op::Mac { .. } | Op::Msub { .. } => Class::Mul,
            Op::Mulhx { .. } => Class::MulHigh,
            Op::Send { .. } | Op::Recv { .. } | Op::Unsend { .. } | Op::Unrecv { .. } => {
                Class::Move
            }
        }
    }

    /// The undo: `op` followed by `op.inverse()` is the identity on every
    /// state where `op` runs.
    pub fn inverse(self) -> Op {
        match self {
            Op::Add { d, s } => Op::Sub { d, s },
            Op::Sub { d, s } => Op::Add { d, s },
            Op::Mac { d, a, b } => Op::Msub { d, a, b },
            Op::Msub { d, a, b } => Op::Mac { d, a, b },
            Op::Rotl { d, sh } => Op::Rotr { d, sh },
            Op::Rotr { d, sh } => Op::Rotl { d, sh },
            Op::Send { dir, s } => Op::Unsend { dir, s },
            Op::Unsend { dir, s } => Op::Send { dir, s },
            Op::Recv { d, dir } => Op::Unrecv { d, dir },
            Op::Unrecv { d, dir } => Op::Recv { d, dir },
            other => other,
        }
    }

    /// The registers the operation reads (every write target is also
    /// read: all updates are in place).
    pub fn reads(self) -> Vec<Reg> {
        self.read_regs().into_iter().flatten().collect()
    }

    pub(crate) fn read_regs(self) -> [Option<Reg>; 3] {
        match self {
            Op::Nop => [None, None, None],
            Op::Add { d, s } | Op::Sub { d, s } | Op::Xor { d, s } => [Some(d), Some(s), None],
            Op::Neg { d } | Op::Rotl { d, .. } | Op::Rotr { d, .. } => [Some(d), None, None],
            Op::Andx { d, a, b }
            | Op::Orx { d, a, b }
            | Op::Mac { d, a, b }
            | Op::Msub { d, a, b }
            | Op::Mulhx { d, a, b }
            | Op::Sltux { d, a, b } => [Some(d), Some(a), Some(b)],
            Op::Sllx { d, a, .. } | Op::Srlx { d, a, .. } => [Some(d), Some(a), None],
            Op::Swap { a, b } => [Some(a), Some(b), None],
            Op::Cswap { c, a, b } => [Some(c), Some(a), Some(b)],
            Op::Send { s, .. } | Op::Unsend { s, .. } => [Some(s), None, None],
            Op::Recv { d, .. } | Op::Unrecv { d, .. } => [Some(d), None, None],
        }
    }

    /// The registers the operation may change.
    pub fn writes(self) -> Vec<Reg> {
        self.write_regs().into_iter().flatten().collect()
    }

    pub(crate) fn write_regs(self) -> [Option<Reg>; 2] {
        match self {
            Op::Nop => [None, None],
            Op::Swap { a, b } | Op::Cswap { a, b, .. } => [Some(a), Some(b)],
            Op::Send { s, .. } | Op::Unsend { s, .. } => [Some(s), None],
            other => [other.read_regs()[0], None],
        }
    }

    /// The link or port direction, for the move operations.
    pub fn dir(self) -> Option<Dir> {
        match self {
            Op::Send { dir, .. }
            | Op::Recv { dir, .. }
            | Op::Unsend { dir, .. }
            | Op::Unrecv { dir, .. } => Some(dir),
            _ => None,
        }
    }

    /// The static operand check (PISA-T's `TZero`, `TAlias` and shift
    /// range rules, decided at configuration time): no write to r0, the
    /// written register distinct from the ones it is computed from, and
    /// `sh < 32`.
    pub fn check(self) -> Result<(), &'static str> {
        if self == Op::Nop {
            return Ok(());
        }
        if self.write_regs().contains(&Some(Reg::ZERO)) {
            return Err("writes r0");
        }
        let alias = match self {
            Op::Add { d, s } | Op::Sub { d, s } | Op::Xor { d, s } => d == s,
            Op::Andx { d, a, b }
            | Op::Orx { d, a, b }
            | Op::Mac { d, a, b }
            | Op::Msub { d, a, b }
            | Op::Mulhx { d, a, b }
            | Op::Sltux { d, a, b } => d == a || d == b,
            Op::Sllx { d, a, .. } | Op::Srlx { d, a, .. } => d == a,
            Op::Swap { a, b } => a == b,
            Op::Cswap { c, a, b } => a == b || c == a || c == b,
            _ => false,
        };
        if alias {
            return Err("operands alias");
        }
        match self {
            Op::Sllx { sh, .. }
            | Op::Srlx { sh, .. }
            | Op::Rotl { sh, .. }
            | Op::Rotr { sh, .. }
                if sh >= 32 =>
            {
                Err("shift out of range")
            }
            _ => Ok(()),
        }
    }
}
