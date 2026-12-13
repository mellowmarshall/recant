//! Straight-line code: the operations that expression and update code
//! uses, with their static inverses. Each is an instance of a lowering
//! rule ([`crate::rules`]), whose template is its PISA-T code. Uncomputing a temporary runs the
//! [`inverse`] of the code that computed it. An operation names its
//! registers with `R`: selection's names ([`crate::spill::V`]) until
//! [`crate::spill::assign`] gives each a PISA-T register ([`Reg`]).

use crate::rules::{Inst, asm};
use recant_emu::asm::assemble;
use recant_emu::encoding::decode;
use recant_emu::isa::{Instr, Reg};
use recant_mir::ir::{FlagOp, MemOp};
use std::fmt;
use std::ops::Deref;

#[derive(Clone, Copy)]
pub(crate) struct SmallRegs<R> {
    arr: [R; 4],
    len: u8,
}

impl<R: Copy> SmallRegs<R> {
    #[inline]
    pub(crate) fn empty(dummy: R) -> Self {
        Self {
            arr: [dummy; 4],
            len: 0,
        }
    }

    #[inline]
    pub(crate) fn from1(a: R) -> Self {
        Self {
            arr: [a, a, a, a],
            len: 1,
        }
    }

    #[inline]
    pub(crate) fn from2(a: R, b: R) -> Self {
        Self {
            arr: [a, b, a, a],
            len: 2,
        }
    }

    #[inline]
    pub(crate) fn from3(a: R, b: R, c: R) -> Self {
        Self {
            arr: [a, b, c, a],
            len: 3,
        }
    }

    #[inline]
    pub(crate) fn from4(a: R, b: R, c: R, d: R) -> Self {
        Self {
            arr: [a, b, c, d],
            len: 4,
        }
    }

    #[inline]
    pub(crate) fn push(&mut self, r: R) {
        self.arr[self.len as usize] = r;
        self.len += 1;
    }

    #[inline]
    pub(crate) fn remove(&mut self, idx: usize) -> R {
        let out = self.arr[idx];
        let last = self.len as usize - 1;
        for i in idx..last {
            self.arr[i] = self.arr[i + 1];
        }
        self.len -= 1;
        out
    }

    #[inline]
    pub(crate) fn as_slice(&self) -> &[R] {
        &self.arr[..self.len as usize]
    }
}

impl<R: Copy> Deref for SmallRegs<R> {
    type Target = [R];
    #[inline]
    fn deref(&self) -> &[R] {
        self.as_slice()
    }
}

/// One straight-line operation: one rule instance ([`Op::inst`]). Spilling
/// moves never come between the instructions of one operation.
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
    /// `CSWAP c, a, b` (roles `a`, `b`, `c`).
    Cswap(R, R, R),
    /// `EXCH d, [a]`: exchange `d` and the data word at the address in
    /// `a` (a spill or reload, [`crate::spill`]).
    Exch(R, R),
    /// `MXOR d, [a]`: the program's `d ^= m[a]`, `a` proven below `msize`.
    Mxor(R, R),
    /// The program's `d <=> m[a]` or `d ^= m[a]` behind the bounds guard
    /// against `k` = `msize`, with the temporaries `t` and `m` (0 before
    /// and after): rules `exch-guarded`, `mxor-guarded`.
    Guarded {
        /// `EXCH` or `MXOR`.
        op: MemOp,
        /// The register exchanged or changed.
        d: R,
        /// The address.
        a: R,
        /// The guard's compare temporary.
        t: R,
        /// The temporary that holds `msize`.
        m: R,
        /// `msize`.
        k: u16,
    },
    /// R-MIR's `Flag` instruction on `d`: `PARK`, `PARKZ`, `WAKE` or
    /// `WAKEZ`, or `BURN d; BURN w` with `w` a zero temporary (`burn`; an
    /// `Unburn` has no rule).
    Flag(FlagOp, R, R),
    /// `d ^= k << 16`: `ROTL d, 16; XORI d, k; ROTR d, 16`.
    XorHi(R, u16),
    /// `d ^= !a`, with the temporary `w` (0 before and after).
    Not(R, R, R),
    #[doc = "Assert a register is zero in both directions."]
    AssertZero(R),
    /// Rotate `d` by the low 5 bits of `a`, with the temporary `c`
    /// (0 before and after): rules `rotlv`, `rotrv`.
    RotV {
        /// The register rotated.
        d: R,
        /// The amount.
        a: R,
        /// The condition temporary.
        c: R,
        /// Left or right.
        left: bool,
    },
}

impl<R: Copy> Op<R> {
    #[inline]
    pub(crate) fn push_inverse(self, out: &mut Vec<Op<R>>) {
        match self {
            Op::Add(d, s) => out.push(Op::Sub(d, s)),
            Op::Sub(d, s) => out.push(Op::Add(d, s)),
            Op::Addi(d, i16::MIN) => {
                out.push(Op::Addi(d, 16384));
                out.push(Op::Addi(d, 16384));
            }
            Op::Addi(d, k) => out.push(Op::Addi(d, -k)),
            Op::Mac(d, a, b) => {
                out.push(Op::Neg(d));
                out.push(Op::Mac(d, a, b));
                out.push(Op::Neg(d));
            }
            Op::Rot { d, left, sh } => out.push(Op::Rot { d, left: !left, sh }),
            Op::Flag(op, d, w) => out.push(Op::Flag(recant_mir::invert::flag(op), d, w)),
            Op::RotV { d, a, c, left } => out.push(Op::RotV {
                d,
                a,
                c,
                left: !left,
            }),
            _ => out.push(self),
        }
    }

    #[inline]
    pub(crate) fn regs_small(self) -> SmallRegs<R> {
        match self {
            Op::AssertZero(d)
            | Op::Neg(d)
            | Op::Addi(d, _)
            | Op::Xori(d, _)
            | Op::XorHi(d, _)
            | Op::Rot { d, .. } => SmallRegs::from1(d),
            Op::Add(d, s)
            | Op::Sub(d, s)
            | Op::Xor(d, s)
            | Op::Swap(d, s)
            | Op::Exch(d, s)
            | Op::Mxor(d, s) => SmallRegs::from2(d, s),
            Op::Guarded { d, a, t, m, .. } => SmallRegs::from4(d, a, t, m),
            Op::Flag(FlagOp::Burn, d, w) => SmallRegs::from2(d, w),
            Op::Flag(_, d, _) => SmallRegs::from1(d),
            Op::Shift { d, a, .. } => SmallRegs::from2(d, a),
            Op::RotV { d, a, c, .. } => SmallRegs::from3(d, a, c),
            Op::Cswap(a, b, c) => SmallRegs::from3(a, b, c),
            Op::Andx(d, a, b)
            | Op::Orx(d, a, b)
            | Op::Mac(d, a, b)
            | Op::Sltux(d, a, b)
            | Op::Not(d, a, b) => SmallRegs::from3(d, a, b),
        }
    }

    #[inline]
    pub(crate) fn named_small(self) -> SmallRegs<R> {
        match self {
            Op::RotV { a, c, .. } => SmallRegs::from2(a, c),
            _ => self.regs_small(),
        }
    }

    #[inline]
    pub(crate) fn writes_small(self) -> SmallRegs<R> {
        match self {
            Op::Flag(FlagOp::OutCommit, d, _) | Op::AssertZero(d) => SmallRegs::empty(d),
            Op::Swap(a, b) | Op::Cswap(a, b, _) => SmallRegs::from2(a, b),
            _ => SmallRegs::from1(self.dst()),
        }
    }

    #[inline]
    pub(crate) fn insn_count(self) -> u32 {
        match self {
            Op::XorHi(..) | Op::Not(..) | Op::AssertZero(_) => 3,
            Op::Flag(FlagOp::Burn, ..) => 2,
            Op::Guarded { k, .. } => {
                if crate::rules::is_pow2_msize(u32::from(k)) {
                    7
                } else {
                    15
                }
            }
            Op::RotV { .. } => 24,
            _ => 1,
        }
    }

    /// The operations that undo this one, in run order.
    pub fn inverse(self) -> Vec<Op<R>> {
        let mut out = Vec::with_capacity(3);
        self.push_inverse(&mut out);
        out
    }

    /// The registers the operation names, in field order.
    pub fn regs(self) -> Vec<R> {
        self.regs_small().as_slice().to_vec()
    }

    /// The registers an instruction of the operation names on every path
    /// through its code: [`Op::regs`], but for the rotation by a variable,
    /// whose `ROTL`/`ROTR` of `d` each `BGTZ` skips when its bit is clear
    /// (rules `rotlv`, `rotrv`), so only `a` and `c` are named on every
    /// path. A guarded access names `d` on both (the access, or the trap
    /// stub's `EXCH`). PISA-T's `TPark` comes only from an instruction
    /// that names the parked register ([`crate::select`], Parked variables).
    pub fn named(self) -> Vec<R> {
        self.named_small().as_slice().to_vec()
    }

    /// The registers the operation writes (`SWAP` and `CSWAP` write both
    /// `a` and `b`; every other operation writes [`Op::dst`]).
    pub fn writes(self) -> Vec<R> {
        self.writes_small().as_slice().to_vec()
    }

    /// The register the operation writes (`SWAP`, `CSWAP` and `EXCH` write
    /// both; this is the first).
    pub fn dst(self) -> R {
        self.regs_small()[0]
    }

    /// The same operation with each register `r` renamed `f(r)`.
    pub fn map<S>(self, f: impl Fn(R) -> S) -> Op<S> {
        match self {
            Op::Add(d, s) => Op::Add(f(d), f(s)),
            Op::Sub(d, s) => Op::Sub(f(d), f(s)),
            Op::Xor(d, s) => Op::Xor(f(d), f(s)),
            Op::Neg(d) => Op::Neg(f(d)),
            Op::AssertZero(d) => Op::AssertZero(f(d)),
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
            Op::Cswap(a, b, c) => Op::Cswap(f(a), f(b), f(c)),
            Op::Exch(d, a) => Op::Exch(f(d), f(a)),
            Op::Mxor(d, a) => Op::Mxor(f(d), f(a)),
            Op::Guarded { op, d, a, t, m, k } => Op::Guarded {
                op,
                d: f(d),
                a: f(a),
                t: f(t),
                m: f(m),
                k,
            },
            Op::Flag(op, d, w) => Op::Flag(op, f(d), f(w)),
            Op::XorHi(d, k) => Op::XorHi(f(d), k),
            Op::Not(d, a, w) => Op::Not(f(d), f(a), f(w)),
            Op::RotV { d, a, c, left } => Op::RotV {
                d: f(d),
                a: f(a),
                c: f(c),
                left,
            },
        }
    }
}

impl Op {
    /// The rule instance of the operation ([`crate::rules::RULES`]).
    pub fn inst(self) -> Inst {
        let regs = self.regs();
        let (name, k) = match self {
            Op::Add(..) => ("add", 0),
            Op::Sub(..) => ("sub", 0),
            Op::Xor(..) => ("xor", 0),
            Op::Neg(_) => ("neg", 0),
            Op::Addi(_, k) => ("addi", i32::from(k) as u32),
            Op::Xori(_, k) => ("xori", k.into()),
            Op::XorHi(_, k) => ("xorhi", k.into()),
            Op::Andx(..) => ("andx", 0),
            Op::Orx(..) => ("orx", 0),
            Op::Mac(..) => ("mac", 0),
            Op::Sltux(..) => ("sltux", 0),
            Op::Shift { left: true, sh, .. } => ("sllx", sh),
            Op::Shift { sh, .. } => ("srlx", sh),
            Op::Rot { left: true, sh, .. } => ("rotl", sh),
            Op::Rot { sh, .. } => ("rotr", sh),
            Op::Swap(..) => ("swap", 0),
            Op::Cswap(..) => ("cswap", 0),
            Op::Exch(..) => ("exch", 0),
            Op::Mxor(..) => ("mxor", 0),
            Op::Guarded { op, k, .. } => (
                crate::rules::guarded_rule_name(op, u32::from(k)),
                u32::from(k),
            ),
            Op::Flag(op, ..) => (flag_rule(op), 0),
            Op::Not(..) => ("not", 0),
            Op::AssertZero(_) => ("assert-zero", 0),
            Op::RotV { left: true, .. } => ("rotlv", 0),
            Op::RotV { .. } => ("rotrv", 0),
        };
        Inst::of(name, regs, k)
    }

    pub(crate) fn write_asm(self, out: &mut String) {
        asm::write_op_asm(self, out);
    }

    /// The PISA-T asm lines of the operation: its rule's template.
    pub fn text(self) -> String {
        text(&self.inst())
    }

    /// The PISA-T instructions of the operation, assembled from
    /// [`Op::text`].
    pub fn instrs(self) -> Vec<Instr> {
        let p = assemble(&self.text()).expect("a rule's template assembles");
        p.machine.prog.iter().map(|w| decode(*w)).collect()
    }
}

/// The rule of a `Flag` operation. `Unburn` has none: no PISA-T
/// instruction stops a forward run with `THorizon`, so the backend
/// refuses it before selection (crate README, Burn). `in_end` has none
/// either: PISA-T has no read of the input state.
fn flag_rule(op: FlagOp) -> &'static str {
    match op {
        FlagOp::Park { z: false } => "park",
        FlagOp::Park { z: true } => "parkz",
        FlagOp::Wake { z: false } => "wake",
        FlagOp::Wake { z: true } => "wakez",
        FlagOp::Burn => "burn",
        FlagOp::Unburn => "unburn",
        FlagOp::InExch => "in_exch",
        FlagOp::InEnd => "in_end",
        FlagOp::OutCommit => "out_commit",
        FlagOp::UnInExch => "un_in_exch",
        FlagOp::UnInEnd => "un_in_end",
        FlagOp::UnOutCommit => "un_out_commit",
    }
}

/// The PISA-T asm lines of `i`, the rule instance of an operation
/// ([`Op::inst`]).
fn text(i: &Inst) -> String {
    i.text()
        .expect("every operation is an instance of a rule of the table")
}

/// The asm of `i`, the rule instance of an operation, as the operation
/// displays it: its lines, with no newline after the last.
fn line(i: &Inst) -> String {
    let mut t = text(i);
    t.truncate(t.trim_end_matches('\n').len());
    t
}

/// The asm lines of the operations whose rule instances are `insts`, one
/// operation's display per line ([`crate::flow`]'s steps).
pub fn lines(insts: &[Inst]) -> String {
    let mut out = String::with_capacity(insts.len() * 24);
    for i in insts {
        let ok = i.write_text(&mut out);
        assert!(ok, "every operation is an instance of a rule of the table");
    }
    out
}

impl fmt::Display for Op {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&line(&self.inst()))
    }
}

pub(crate) fn extend_inverse<R: Copy>(seq: &[Op<R>], out: &mut Vec<Op<R>>) {
    out.reserve(seq.len());
    for &o in seq.iter().rev() {
        o.push_inverse(out);
    }
}

/// The code that undoes `seq`: the inverses of its operations in reverse
/// order.
pub fn inverse<R: Copy>(seq: &[Op<R>]) -> Vec<Op<R>> {
    let mut out = Vec::with_capacity(seq.len());
    extend_inverse(seq, &mut out);
    out
}
