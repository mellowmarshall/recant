//! The ID stage: decode the fetched word, read the operands by gate
//! coupling, run every trap check, resolve branches (BR) and compute the
//! next PC. Nothing is speculated: a branch is resolved here, before the
//! thread's next fetch (#2 §6 invariant 5), and every trap is found here or
//! at IF (`TPc`), so a trapped instruction changes nothing.
//!
//! The checks run in the order of `spec/isa/isa.bend` (the operand checks,
//! `TReg` then `TPark`, then the instruction's own), on the thread's state
//! at the start of the cycle. ID writes no register: it returns the
//! [`Uop`] that carries the writes to WB, and the [`Resolved`] BR and PC
//! (and the input pop) that the pipeline commits at ID.

use recant_emu::encoding::decode as decode_word;
use recant_emu::isa::{Instr, Reg, sext16};
use recant_emu::machine::{Dir, LIVE, Machine, NULL_ZERO, PEAK, Trap};

use crate::uop::{Fetched, SmallRegs, SmallWords, Uop};

/// What ID commits to the thread when the instruction does not trap.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Resolved {
    /// BR after the instruction.
    pub br: u32,
    /// The PC after the instruction.
    pub pc: u32,
    /// The instruction takes the input stream's first word.
    pub pops: bool,
}

/// Fail with `why` unless `ok`.
fn chk(ok: bool, why: Trap) -> Result<(), Trap> {
    if ok { Ok(()) } else { Err(why) }
}

/// `delta`: BR if BR is not zero, else 1 (#2 §6 invariant 7).
pub fn delta(br: u32) -> u32 {
    if br == 0 { 1 } else { br }
}

/// The ID stage on the fetched word `f` of a thread whose state is `m`.
pub fn decode(m: &Machine, f: Fetched) -> Result<(Uop, Resolved), Trap> {
    decode_instr(m, f, decode_word(f.word))
}

pub(crate) fn decode_instr(m: &Machine, f: Fetched, i: Instr) -> Result<(Uop, Resolved), Trap> {
    let ops = i.operands();
    let back = m.dir == Dir::Backward;
    let skip = if back { i.bwakes() } else { i.wakes() };
    chk(ops.iter().all(|&r| m.exists(r)), Trap::TReg)?;
    chk(skip || ops.iter().all(|&r| m.unparked(r)), Trap::TPark)?;
    let mut u = Uop {
        thread: f.thread,
        word: f.word,
        ctrl: i,
        back,
        pc: f.pc,
        regs: [Reg::ZERO; 3],
        vals: [0; 3],
        nops: ops.len(),
        reads: SmallRegs::empty(),
        writes: SmallRegs::empty(),
        results: SmallWords::empty(),
        park: None,
        aux: 0,
        out: None,
        addr: None,
        come: None,
    };
    for (k, &r) in ops.iter().enumerate() {
        u.regs[k] = r;
        u.vals[k] = m.reg(r);
    }
    let mut id = Id {
        m,
        u,
        br: m.br,
        pops: false,
    };
    id.instr(i, back)?;
    let pc = match back {
        false => f.pc.wrapping_add(delta(id.br)),
        true => f.pc,
    };
    let r = Resolved {
        br: id.br,
        pc,
        pops: id.pops,
    };
    Ok((id.u, r))
}

/// The ID stage's work on one instruction.
struct Id<'a> {
    m: &'a Machine,
    u: Uop,
    br: u32,
    pops: bool,
}

impl Id<'_> {
    fn v(&self, r: Reg) -> u32 {
        self.u.val(r)
    }

    /// `brz`: BR must be 0.
    fn brz(&self) -> Result<(), Trap> {
        chk(self.m.br == 0, Trap::TCome)
    }

    /// `br_from`: a branch from BR = 0; taken: BR := off.
    fn br_from(&mut self, taken: bool, off: u32) -> Result<(), Trap> {
        self.brz()?;
        if taken {
            self.br = off;
        }
        Ok(())
    }

    /// `come_from`: taken: BR must be off and becomes 0; else BR must be 0.
    fn come_from(&mut self, taken: bool, off: u32) -> Result<(), Trap> {
        if taken {
            chk(self.m.br == off, Trap::TCome)?;
            self.u.come = Some((self.m.br, off));
            self.br = 0;
            Ok(())
        } else {
            self.brz()
        }
    }

    /// Park `d` (flag 0 → 1, or with `zero` 0 → 2 and `d` must be 0).
    fn park(&mut self, d: Reg, zero: bool) -> Result<(), Trap> {
        self.brz()?;
        dst(d)?;
        if zero {
            chk(self.v(d) == 0, Trap::TNull)?;
        }
        self.u.park = Some((d, if zero { NULL_ZERO } else { PEAK }));
        self.u.reads = SmallRegs::one(d);
        Ok(())
    }

    /// Wake `d` (flag 1 → 0, or with `zero` 2 → 0 and `d` must be 0).
    fn wake(&mut self, d: Reg, zero: bool) -> Result<(), Trap> {
        self.brz()?;
        dst(d)?;
        let state = if zero { NULL_ZERO } else { PEAK };
        chk(self.m.parked(d, state), Trap::TPark)?;
        if zero {
            chk(self.v(d) == 0, Trap::TNull)?;
        }
        self.u.park = Some((d, LIVE));
        self.u.reads = SmallRegs::one(d);
        Ok(())
    }

    fn instr(&mut self, i: Instr, back: bool) -> Result<(), Trap> {
        let gtz = |w: u32| (w as i32) > 0;
        match (i, back) {
            (Instr::Halt, _) => Err(Trap::THalt),
            (Instr::Illegal, _) => Err(Trap::TDecode),
            (Instr::Bnz { s, off }, false) | (Instr::Cbnz { s, off }, true) => {
                self.u.reads = SmallRegs::one(s);
                self.br_from(self.v(s) != 0, sext16(off))
            }
            (Instr::Bnz { s, off }, true) | (Instr::Cbnz { s, off }, false) => {
                self.u.reads = SmallRegs::one(s);
                self.come_from(self.v(s) != 0, sext16(off))
            }
            (Instr::Bgtz { s, off }, false) | (Instr::Cbgtz { s, off }, true) => {
                self.u.reads = SmallRegs::one(s);
                self.br_from(gtz(self.v(s)), sext16(off))
            }
            (Instr::Bgtz { s, off }, true) | (Instr::Cbgtz { s, off }, false) => {
                self.u.reads = SmallRegs::one(s);
                self.come_from(gtz(self.v(s)), sext16(off))
            }
            (Instr::Bra { off }, false) | (Instr::Cbra { off }, true) => {
                self.br_from(true, off.sext())
            }
            (Instr::Bra { off }, true) | (Instr::Cbra { off }, false) => {
                self.come_from(true, off.sext())
            }
            (Instr::Swapbr { d }, _) => {
                dst(d)?;
                self.u.aux = self.m.br;
                self.br = self.v(d);
                self.u.writes = SmallRegs::one(d);
                Ok(())
            }
            (Instr::Park { d }, false) | (Instr::Wake { d }, true) => self.park(d, false),
            (Instr::Wake { d }, false) | (Instr::Park { d }, true) => self.wake(d, false),
            (Instr::Parkz { d }, false) | (Instr::Wakez { d }, true) => self.park(d, true),
            (Instr::Wakez { d }, false) | (Instr::Parkz { d }, true) => self.wake(d, true),
            (Instr::Burn { .. } | Instr::In { .. } | Instr::Out { .. }, true) => {
                Err(Trap::THorizon)
            }
            (Instr::Burn { d }, false) => {
                self.brz()?;
                dst(d)?;
                self.u.writes = SmallRegs::one(d);
                Ok(())
            }
            (Instr::In { d }, false) => {
                self.brz()?;
                dst(d)?;
                chk(self.v(d) == 0, Trap::TNull)?;
                self.u.aux = self.m.input.front().copied().ok_or(Trap::TIn)?;
                self.pops = true;
                self.u.writes = SmallRegs::one(d);
                Ok(())
            }
            (Instr::Out { s }, false) => {
                self.brz()?;
                self.u.out = Some(self.v(s));
                self.u.reads = SmallRegs::one(s);
                Ok(())
            }
            _ => self.plain(i),
        }
    }

    /// `g1`: BR = 0, the target not r0, the operands distinct.
    fn g1(&self, d: Reg, alias: bool) -> Result<(), Trap> {
        self.brz()?;
        dst(d)?;
        chk(!alias, Trap::TAlias)
    }

    /// A plain instruction's checks (`guard`, the same both ways) and its
    /// read and write sets.
    fn plain(&mut self, i: Instr) -> Result<(), Trap> {
        let (writes, reads) = match i {
            Instr::Add { d, s } | Instr::Sub { d, s } | Instr::Xor { d, s } => {
                self.g1(d, d == s)?;
                (SmallRegs::one(d), SmallRegs::one(s))
            }
            Instr::Neg { d }
            | Instr::Addi { d, .. }
            | Instr::Xori { d, .. }
            | Instr::Rotl { d, .. }
            | Instr::Rotr { d, .. } => {
                self.g1(d, false)?;
                (SmallRegs::one(d), SmallRegs::empty())
            }
            Instr::Andx { d, a, b }
            | Instr::Orx { d, a, b }
            | Instr::Mac { d, a, b }
            | Instr::Sltux { d, a, b } => {
                self.g1(d, d == a || d == b)?;
                (SmallRegs::one(d), SmallRegs::two(a, b))
            }
            Instr::Sllx { d, a, .. } | Instr::Srlx { d, a, .. } => {
                self.g1(d, d == a)?;
                (SmallRegs::one(d), SmallRegs::one(a))
            }
            Instr::Swap { a, b } => {
                self.g1(a, a == b)?;
                dst(b)?;
                (SmallRegs::two(a, b), SmallRegs::empty())
            }
            Instr::Cswap { c, a, b } => {
                self.g1(a, a == b || c == a || c == b)?;
                dst(b)?;
                (SmallRegs::two(a, b), SmallRegs::one(c))
            }
            Instr::Exch { d, a } | Instr::Mxor { d, a } => {
                self.g1(d, d == a)?;
                let addr = self.v(a) as usize;
                chk(addr < self.m.mem.len(), Trap::TMem)?;
                self.u.addr = Some(addr);
                (SmallRegs::one(d), SmallRegs::one(a))
            }
            _ => unreachable!("every other instruction is decoded in Id::instr"),
        };
        self.u.writes = writes;
        self.u.reads = reads;
        Ok(())
    }
}

/// `dst`: a write target must not be r0.
fn dst(d: Reg) -> Result<(), Trap> {
    chk(d != Reg::ZERO, Trap::TZero)
}
