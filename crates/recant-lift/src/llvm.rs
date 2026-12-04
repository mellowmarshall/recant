//! The subset of LLVM IR the lifter reads: integer functions of the widths
//! `i1`, `i8`, `i16` and `i32` (the 32-bit word holds each value
//! zero-extended), with the instructions below. The parser (`crate::parse`)
//! refuses everything else.

/// The rustc flags of the IR the lifter reads, after `--emit=llvm-ir`:
/// the lift tests' IR is made with them
/// (`crates/recant-lift/tests/support/ir.rs`), and so are `energy.lock`'s
/// programs (recant-cli's `energy_programs`), the RV32IM fixtures
/// (`recant-ir32`) and the measured CMOS count's build of the same
/// functions (recant-baseline's `kernel_harness`). The one statement of
/// them; [`RUSTC_TARGET`] is the one statement of their target.
pub const RUSTC_FLAGS: [&str; 8] = [
    "--edition",
    "2024",
    "-C",
    "opt-level=1",
    "-C",
    "overflow-checks=off",
    "-C",
    "codegen-units=1",
];

/// The default target of the IR the lifter reads: RV32IM, the target of
/// the CMOS baseline (#543), so a lifted program and the CMOS count of
/// the same function come from IR of one target and one set of flags. It
/// is passed as `--target` beside [`RUSTC_FLAGS`] at every place that
/// compiles for the product path: the lifted programs of `energy.lock`
/// and of the bank's traces (recant-cli's `energy_programs`), the CLI's
/// and the core model's tests, the RV32IM fixtures (`recant-ir32`), and
/// the baseline's firmware and kernel harness (recant-baseline's
/// `workload::TARGET`). `recant --cmos-rv32` refuses IR of another target.
/// The IR must not depend on the host that runs rustc (an aarch64 host
/// writes its own layout and triple, #528). It is not in `RUSTC_FLAGS`,
/// because rustc takes one `--target` and the tests also compile for
/// [`HOST_TARGET`]. `rust-toolchain.toml` lists it, so rustup installs its
/// `rust-std` on every host.
pub const RUSTC_TARGET: &str = "riscv32im-unknown-none-elf";

/// The second target both readers take (`crate::target`): x86-64, the
/// default until #543. The tests of a reader form, a certificate or a
/// pipeline stage that pin the host's programs compile for it by name;
/// `rust-toolchain.toml` lists it.
pub const HOST_TARGET: &str = "x86_64-unknown-linux-gnu";

/// An operand: a local value, an integer constant, or `poison`/`undef`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Operand {
    /// `%name` (without the `%`).
    Local(String),
    /// An integer constant, already cut to its width.
    Const(u32),
    /// `poison` or `undef`: any word refines it; the lifter takes 0.
    Undef,
}

/// A two-operand integer instruction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bin {
    /// `add`
    Add,
    /// `sub`
    Sub,
    /// `mul`
    Mul,
    /// `xor`
    Xor,
    /// `and`
    And,
    /// `or`
    Or,
    /// `shl`
    Shl,
    /// `lshr`
    Lshr,
    /// `ashr`
    Ashr,
}

/// An `icmp` predicate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pred {
    /// `eq`
    Eq,
    /// `ne`
    Ne,
    /// `ugt`
    Ugt,
    /// `uge`
    Uge,
    /// `ult`
    Ult,
    /// `ule`
    Ule,
    /// `sgt`
    Sgt,
    /// `sge`
    Sge,
    /// `slt`
    Slt,
    /// `sle`
    Sle,
}

/// An intrinsic the lifter reads (`@llvm.<name>.iN`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Intrinsic {
    /// `llvm.fshl`: funnel shift left (a rotation when both inputs agree).
    Fshl,
    /// `llvm.fshr`: funnel shift right.
    Fshr,
    /// `llvm.umin`
    Umin,
    /// `llvm.umax`
    Umax,
    /// `llvm.smin`
    Smin,
    /// `llvm.smax`
    Smax,
    /// `llvm.abs` (its `is_int_min_poison` flag dropped: the word it gives
    /// at INT_MIN, INT_MIN, refines the poison the flag allows there).
    Abs,
    /// `llvm.bitreverse`
    Bitreverse,
    /// `llvm.bswap.i32`: the four bytes in reverse order.
    Bswap,
    /// `llvm.scmp`: the signed three-way compare, -1, 0 or 1 (operands and
    /// result of one width).
    Scmp,
    /// `llvm.ctpop`: the number of set bits.
    Ctpop,
    /// `llvm.usub.sat.i32`: unsigned saturating subtraction (`max(a - b, 0)`).
    UsubSat,
    /// `llvm.ctlz.i32(..., i1 false)`: count leading zero bits (`ctlz(0) = 32`).
    Ctlz,
    /// Signed 32-bit addition overflow bit (`extractvalue` 1 of `llvm.sadd.with.overflow.i32`).
    SaddOverflow,
    /// Signed 32-bit subtraction overflow bit (`extractvalue` 1 of `llvm.ssub.with.overflow.i32`).
    SsubOverflow,
}

impl Intrinsic {
    /// The number of value operands (`llvm.abs`'s and `llvm.ctlz`'s flag left out).
    pub fn arity(self) -> usize {
        match self {
            Intrinsic::Fshl | Intrinsic::Fshr => 3,
            Intrinsic::Abs
            | Intrinsic::Bitreverse
            | Intrinsic::Bswap
            | Intrinsic::Ctpop
            | Intrinsic::Ctlz => 1,
            _ => 2,
        }
    }
}

/// An unsigned division (`crate::divide`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Div {
    /// `udiv`: the quotient.
    Udiv,
    /// `urem`: the remainder.
    Urem,
}

/// What an instruction computes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Op {
    /// `a op b`.
    Bin(Bin, Operand, Operand),
    /// `icmp pred a, b` on operands of the instruction's `arg_width`.
    Icmp(Pred, Operand, Operand),
    /// `select c, a, b`.
    Select(Operand, Operand, Operand),
    /// `zext` from `arg_width`.
    Zext(Operand),
    /// `sext` from `arg_width`.
    Sext(Operand),
    /// `trunc` from `arg_width`.
    Trunc(Operand),
    /// `freeze`: the operand itself.
    Freeze(Operand),
    /// A call of an intrinsic.
    Intrinsic(Intrinsic, Vec<Operand>),
    /// `udiv a, b` or `urem a, b`: not one expression, but a reversible
    /// restoring division (`crate::divide`).
    Div(Div, Operand, Operand),
    /// A load at a run-time index (`crate::memory`): word `k + x` of
    /// array `a` ([`crate::memory::Memory::arrays`]), `k` the element the
    /// pointer steps from and `x` of the instruction's `arg_width`, which
    /// the lifter bounds below the array's words from `k` on. Not one
    /// expression either: the statement `v ^= m[base + k + x]` (MXOR).
    Load(usize, u32, Operand),
    /// A store at a run-time index (#387, `crate::store`): value `v` (the
    /// last operand, of the instruction's `width`) into word `k + x` of
    /// array `a`, as [`Op::Load`]'s word. It defines no value: the
    /// statements `h ^= v; h <=> m[s + k + x]` on the array's shadow `s`,
    /// `h` the history word.
    Store(usize, u32, Operand, Operand),
    /// A call of a pure scalar function the module defines (#1026,
    /// `crate::scall`): its symbol and arguments, each of its parameter's
    /// width. Not one expression either: the call site's statements, the
    /// callee lifted once as a procedure of its own.
    Call(String, Vec<Operand>),
}

impl Op {
    /// The operands, in order.
    pub fn operands(&self) -> Vec<&Operand> {
        match self {
            Op::Bin(_, a, b) | Op::Icmp(_, a, b) | Op::Div(_, a, b) => vec![a, b],
            Op::Select(c, a, b) => vec![c, a, b],
            Op::Zext(a) | Op::Sext(a) | Op::Trunc(a) | Op::Freeze(a) | Op::Load(_, _, a) => vec![a],
            Op::Intrinsic(_, args) | Op::Call(_, args) => args.iter().collect(),
            Op::Store(_, _, x, v) => vec![x, v],
        }
    }
}

/// An instruction that defines a value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Inst {
    /// The value it defines.
    pub name: String,
    /// The width of the value.
    pub width: u32,
    /// The width of the operands (the source width of a cast).
    pub arg_width: u32,
    /// What it computes.
    pub op: Op,
    /// Its line in the IR text (1-based).
    pub line: usize,
}

/// A `phi`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Phi {
    /// The value it defines.
    pub name: String,
    /// Its width.
    pub width: u32,
    /// Each incoming value with the label it comes from.
    pub incoming: Vec<(Operand, String)>,
    /// Its line.
    pub line: usize,
}

/// How a block ends.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Term {
    /// `br label %l`.
    Br(String),
    /// `br i1 c, label %t, label %f`.
    CondBr(Operand, String, String),
    /// `ret iN v`, or the words of a returned aggregate in field order
    /// (`crate::parse_ret`).
    Ret(Vec<Operand>),
    /// Not LLVM: where an unrolled loop would run one iteration more than
    /// the lifter unrolled (`crate::unroll`). The lifted program stops
    /// there with `SAssert`, so it never gives a wrong word.
    Stop,
}

/// A basic block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    /// Its label.
    pub label: String,
    /// Its phis.
    pub phis: Vec<Phi>,
    /// Its other instructions (no-op hints such as `llvm.assume` dropped).
    pub insts: Vec<Inst>,
    /// Its terminator.
    pub term: Term,
    /// The terminator's line.
    pub term_line: usize,
}

impl Block {
    /// The labels the block jumps to.
    pub fn succs(&self) -> Vec<&str> {
        match &self.term {
            Term::Br(l) => vec![l],
            Term::CondBr(_, t, f) => vec![t, f],
            Term::Ret(_) | Term::Stop => vec![],
        }
    }
}

/// A function.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Function {
    /// Its name (without the `@`).
    pub name: String,
    /// Its `define` line.
    pub line: usize,
    /// Its parameters: name and width.
    pub params: Vec<(String, u32)>,
    /// The width of each result word: one for `ret iN`, one per field of
    /// a returned aggregate (`crate::parse_ret`).
    pub rets: Vec<u32>,
    /// Its blocks; the first is the entry.
    pub blocks: Vec<Block>,
    /// The number of instructions in the IR text (phis, terminators and
    /// hints included).
    pub instructions: usize,
    /// Its guarded panics (`crate::panic`): each a precondition, the panic
    /// path is never taken.
    pub panics: Vec<crate::panic::Panic>,
    /// Its read-only slice parameters with external capacities
    /// (`crate::slice`): each `len <= capacity` a precondition, stated by
    /// name.
    pub slices: Vec<crate::slice::Slice>,
    /// Its arrays and the words it touches (`crate::memory`): the words
    /// are its last parameters and, the stored ones, its last result
    /// words.
    pub memory: Option<crate::memory::Memory>,
    /// Whether it was read with each `i128` value as four words
    /// (`crate::wide128`): its unrolled size limit is
    /// [`crate::embed::MAX_UNROLLED_WIDE`].
    pub wide: bool,
}
