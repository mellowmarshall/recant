//! Forward and backward steps [R-STEP], [R-FWD], [R-BWD] of
//! `spec/isa/isa.bend`.
//!
//! Every instruction body checks first and changes the machine only after
//! all its checks pass, so a step that stops leaves the machine exactly as
//! it was (the backward step's new PC is written last, after the body). The checks run in the spec's order: the PC (`TPc`), then the
//! operand checks (`TReg` for every operand, then `TPark`), then the
//! instruction's own checks.

use crate::code::Code;
use crate::encoding::decode;
use crate::isa::{Instr, Operands, Reg, sext16, zext16};
use crate::machine::{Dir, LIVE, Machine, NULL_ZERO, PEAK, Res, Trap};
use crate::step_fast;

/// Fail with `why` unless `ok`.
fn chk(ok: bool, why: Trap) -> Result<(), Trap> {
    if ok { Ok(()) } else { Err(why) }
}

/// `brz`: BR must be 0 (`TCome`).
fn brz(m: &Machine) -> Result<(), Trap> {
    chk(m.br == 0, Trap::TCome)
}

/// `dst`: a write target must not be r0 (`TZero`).
fn dst(d: Reg) -> Result<(), Trap> {
    chk(d != Reg::ZERO, Trap::TZero)
}

/// `gtz`: signed greater than 0.
fn gtz(w: u32) -> bool {
    (w as i32) > 0
}

/// `delta`: BR if BR is not zero, else 1.
pub fn delta(br: u32) -> u32 {
    if br == 0 { 1 } else { br }
}

/// `g1`: BR = 0 (`TCome`), the write target not r0 (`TZero`), the operands
/// distinct (`TAlias`).
fn g1(m: &Machine, d: Reg, alias: bool) -> Result<(), Trap> {
    brz(m)?;
    dst(d)?;
    chk(!alias, Trap::TAlias)
}

/// `guard`: the checks of a plain instruction, the same in both directions.
fn guard(i: Instr, m: &Machine) -> Result<(), Trap> {
    match i {
        Instr::Add { d, s } | Instr::Sub { d, s } | Instr::Xor { d, s } => g1(m, d, d == s),
        Instr::Neg { d }
        | Instr::Addi { d, .. }
        | Instr::Xori { d, .. }
        | Instr::Rotl { d, .. }
        | Instr::Rotr { d, .. } => g1(m, d, false),
        Instr::Andx { d, a, b }
        | Instr::Orx { d, a, b }
        | Instr::Mac { d, a, b }
        | Instr::Sltux { d, a, b } => g1(m, d, d == a || d == b),
        Instr::Sllx { d, a, .. } | Instr::Srlx { d, a, .. } => g1(m, d, d == a),
        Instr::Swap { a, b } => {
            g1(m, a, a == b)?;
            dst(b)
        }
        Instr::Cswap { c, a, b } => {
            g1(m, a, a == b || c == a || c == b)?;
            dst(b)
        }
        Instr::Exch { d, a } | Instr::Mxor { d, a } => {
            g1(m, d, d == a)?;
            chk(m.addr_ok(a), Trap::TMem)
        }
        _ => Ok(()),
    }
}

/// `swapregs`
fn swap_regs(m: &mut Machine, a: Reg, b: Reg) {
    let (va, vb) = (m.reg(a), m.reg(b));
    m.set_reg(a, vb);
    m.set_reg(b, va);
}

/// `apply` (`back = false`) and `unapply` (`back = true`): the effect of a
/// plain instruction and its undo. Only ADD, SUB, ADDI and MAC (add or
/// subtract) and ROTL and ROTR (rotate left or right) differ.
fn effect(i: Instr, m: &mut Machine, back: bool) {
    let acc = |m: &mut Machine, d: Reg, v: u32, sub: bool| {
        let x = m.reg(d);
        m.set_reg(
            d,
            if sub {
                x.wrapping_sub(v)
            } else {
                x.wrapping_add(v)
            },
        );
    };
    let xor = |m: &mut Machine, d: Reg, v: u32| {
        let x = m.reg(d);
        m.set_reg(d, x ^ v);
    };
    match i {
        Instr::Add { d, s } => acc(m, d, m.reg(s), back),
        Instr::Sub { d, s } => acc(m, d, m.reg(s), !back),
        Instr::Addi { d, imm } => acc(m, d, sext16(imm), back),
        Instr::Mac { d, a, b } => acc(m, d, m.reg(a).wrapping_mul(m.reg(b)), back),
        Instr::Xor { d, s } => xor(m, d, m.reg(s)),
        Instr::Neg { d } => m.set_reg(d, 0u32.wrapping_sub(m.reg(d))),
        Instr::Xori { d, imm } => xor(m, d, zext16(imm)),
        Instr::Andx { d, a, b } => xor(m, d, m.reg(a) & m.reg(b)),
        Instr::Orx { d, a, b } => xor(m, d, m.reg(a) | m.reg(b)),
        Instr::Sllx { d, a, sh } => xor(m, d, m.reg(a) << sh.bits()),
        Instr::Srlx { d, a, sh } => xor(m, d, m.reg(a) >> sh.bits()),
        Instr::Rotl { d, sh } => rot(m, d, sh, back),
        Instr::Rotr { d, sh } => rot(m, d, sh, !back),
        Instr::Sltux { d, a, b } => xor(m, d, u32::from(m.reg(a) < m.reg(b))),
        Instr::Swap { a, b } => swap_regs(m, a, b),
        Instr::Cswap { c, a, b } => {
            if m.reg(c) != 0 {
                swap_regs(m, a, b);
            }
        }
        Instr::Exch { d, a } => {
            let addr = m.reg(a) as usize;
            let (vd, vm) = (m.reg(d), m.mem[addr]);
            m.mem[addr] = vd;
            m.set_reg(d, vm);
        }
        Instr::Mxor { d, a } => xor(m, d, m.mem[m.reg(a) as usize]),
        _ => {}
    }
}

/// `rotlk` (`right = false`) or `rotrk` (`right = true`) of `rd` by `sh`
/// bits, in place; `sh = 0` is the identity.
fn rot(m: &mut Machine, d: Reg, sh: Reg, right: bool) {
    let x = m.reg(d);
    let k = sh.bits();
    m.set_reg(
        d,
        if right {
            x.rotate_right(k)
        } else {
            x.rotate_left(k)
        },
    );
}

/// `plain` / `unplain`
fn plain(i: Instr, m: &mut Machine, back: bool) -> Result<(), Trap> {
    guard(i, m)?;
    effect(i, m, back);
    Ok(())
}

/// `br_from`: a branch from BR = 0; if taken, BR := off.
fn br_from(m: &mut Machine, taken: bool, off: u32) -> Result<(), Trap> {
    brz(m)?;
    if taken {
        m.br = off;
    }
    Ok(())
}

/// `come_from`: if taken, BR must equal off and becomes 0; otherwise BR
/// must be 0.
fn come_from(m: &mut Machine, taken: bool, off: u32) -> Result<(), Trap> {
    if taken {
        chk(m.br == off, Trap::TCome)?;
        m.br = 0;
        Ok(())
    } else {
        brz(m)
    }
}

/// `SWAPBR`: exchange BR and rd, in both directions; any BR.
fn swapbr(m: &mut Machine, d: Reg) -> Result<(), Trap> {
    dst(d)?;
    let v = m.reg(d);
    m.set_reg(d, m.br);
    m.br = v;
    Ok(())
}

/// The park flag a park sets and a wake requires: [`NULL_ZERO`] for
/// `PARKZ`/`WAKEZ` (`zero`), [`PEAK`] for `PARK`/`WAKE`.
fn park_state(zero: bool) -> u32 {
    if zero { NULL_ZERO } else { PEAK }
}

/// Park `d`, flag 0 -> 1 (`PARK` forward, `WAKE` backward); with `zero`,
/// `d` must be 0 and the flag becomes 2 (`PARKZ` forward, `WAKEZ`
/// backward). The operand check has required the flag to be 0.
fn park(m: &mut Machine, d: Reg, zero: bool) -> Result<(), Trap> {
    brz(m)?;
    dst(d)?;
    if zero {
        chk(m.reg(d) == 0, Trap::TNull)?;
    }
    m.set_park(d, park_state(zero));
    Ok(())
}

/// Wake `d`, flag 1 -> 0 (`WAKE` forward, `PARK` backward); with `zero`,
/// flag 2 -> 0 and `d` must be 0 (`WAKEZ` forward, `PARKZ` backward). Any
/// other flag, including the other park state, stops with `TPark`.
fn wake(m: &mut Machine, d: Reg, zero: bool) -> Result<(), Trap> {
    brz(m)?;
    dst(d)?;
    chk(m.parked(d, park_state(zero)), Trap::TPark)?;
    if zero {
        chk(m.reg(d) == 0, Trap::TNull)?;
    }
    m.set_park(d, LIVE);
    Ok(())
}

/// `fwd`: the forward effect of `i` (the PC is updated by [`fstep`]).
fn fwd(i: Instr, m: &mut Machine) -> Result<(), Trap> {
    match i {
        Instr::Halt => Err(Trap::THalt),
        Instr::Illegal => Err(Trap::TDecode),
        Instr::Bnz { s, off } => br_from(m, m.reg(s) != 0, sext16(off)),
        Instr::Cbnz { s, off } => come_from(m, m.reg(s) != 0, sext16(off)),
        Instr::Bgtz { s, off } => br_from(m, gtz(m.reg(s)), sext16(off)),
        Instr::Cbgtz { s, off } => come_from(m, gtz(m.reg(s)), sext16(off)),
        Instr::Bra { off } => br_from(m, true, off.sext()),
        Instr::Cbra { off } => come_from(m, true, off.sext()),
        Instr::Swapbr { d } => swapbr(m, d),
        Instr::Park { d } => park(m, d, false),
        Instr::Wake { d } => wake(m, d, false),
        Instr::Parkz { d } => park(m, d, true),
        Instr::Wakez { d } => wake(m, d, true),
        Instr::Burn { d } => {
            brz(m)?;
            dst(d)?;
            m.set_reg(d, 0);
            Ok(())
        }
        Instr::In { d } => {
            brz(m)?;
            dst(d)?;
            chk(m.reg(d) == 0, Trap::TNull)?;
            let x = m.input.pop_front().ok_or(Trap::TIn)?;
            m.set_reg(d, x);
            Ok(())
        }
        Instr::Out { s } => {
            brz(m)?;
            m.output.push(m.reg(s));
            Ok(())
        }
        _ => plain(i, m, false),
    }
}

/// `bwd`: the backward effect of `i`, the inverse of [`fwd`] for every
/// instruction that is not a horizon.
fn bwd(i: Instr, m: &mut Machine) -> Result<(), Trap> {
    match i {
        Instr::Halt => Err(Trap::THalt),
        Instr::Illegal => Err(Trap::TDecode),
        Instr::Bnz { s, off } => come_from(m, m.reg(s) != 0, sext16(off)),
        Instr::Cbnz { s, off } => br_from(m, m.reg(s) != 0, sext16(off)),
        Instr::Bgtz { s, off } => come_from(m, gtz(m.reg(s)), sext16(off)),
        Instr::Cbgtz { s, off } => br_from(m, gtz(m.reg(s)), sext16(off)),
        Instr::Bra { off } => come_from(m, true, off.sext()),
        Instr::Cbra { off } => br_from(m, true, off.sext()),
        Instr::Swapbr { d } => swapbr(m, d),
        Instr::Park { d } => wake(m, d, false),
        Instr::Wake { d } => park(m, d, false),
        Instr::Parkz { d } => wake(m, d, true),
        Instr::Wakez { d } => park(m, d, true),
        Instr::Burn { .. } | Instr::In { .. } | Instr::Out { .. } => Err(Trap::THorizon),
        _ => plain(i, m, true),
    }
}

/// `opchk` (`skip_park` = `wakes(i)`) and `bopchk` (`skip_park` =
/// `bwakes(i)`): every operand exists (`TReg`), then none is parked
/// (`TPark`) unless the step wakes it.
fn opchk(m: &Machine, ops: Operands, skip_park: bool) -> Result<(), Trap> {
    chk(ops.iter().all(|&r| m.exists(r)), Trap::TReg)?;
    chk(skip_park || ops.iter().all(|&r| m.unparked(r)), Trap::TPark)
}

/// Where a step fetches the instruction at a PC from (`fetch` with
/// `pc_ok`): the instruction and its operands, or `TPc` if the PC is past
/// the end of program memory.
pub(crate) trait Fetch {
    fn fetch(&self, m: &Machine, pc: u32) -> Result<(Instr, Operands), Trap>;
}

/// The canonical decoding of the word at the PC, at each step.
struct Words;

impl Fetch for Words {
    fn fetch(&self, m: &Machine, pc: u32) -> Result<(Instr, Operands), Trap> {
        let w = m.prog.get(pc as usize).copied().ok_or(Trap::TPc)?;
        let i = decode(w);
        Ok((i, i.operands()))
    }
}

/// The table of the machine's program words ([`run_code`] checks that it
/// is).
impl Fetch for Code {
    fn fetch(&self, _: &Machine, pc: u32) -> Result<(Instr, Operands), Trap> {
        self.at(pc).ok_or(Trap::TPc)
    }
}

/// `fstep`: one forward step. On a stop, `m` is unchanged.
pub fn fstep(m: &mut Machine) -> Result<(), Trap> {
    fstep_by(m, &Words)
}

pub(crate) fn fstep_by(m: &mut Machine, f: &impl Fetch) -> Result<(), Trap> {
    let (i, ops) = f.fetch(m, m.pc)?;
    opchk(m, ops, i.wakes())?;
    fwd(i, m)?;
    m.pc = m.pc.wrapping_add(delta(m.br));
    Ok(())
}

/// `bstep`: one backward step: PC := PC - delta(BR), then the backward form
/// of the instruction there. On a stop, `m` is unchanged.
pub fn bstep(m: &mut Machine) -> Result<(), Trap> {
    bstep_by(m, &Words)
}

pub(crate) fn bstep_by(m: &mut Machine, f: &impl Fetch) -> Result<(), Trap> {
    let pc = m.pc.wrapping_sub(delta(m.br));
    let (i, ops) = f.fetch(m, pc)?;
    opchk(m, ops, i.bwakes())?;
    bwd(i, m)?;
    m.pc = pc;
    Ok(())
}

/// `step`: one step in the machine's direction. On a stop, `m` is unchanged.
pub fn step(m: &mut Machine) -> Result<(), Trap> {
    step_by(m, &Words)
}

fn step_by(m: &mut Machine, f: &impl Fetch) -> Result<(), Trap> {
    match m.dir {
        Dir::Forward => fstep_by(m, f),
        Dir::Backward => bstep_by(m, f),
    }
}

/// The step limit of a run when its caller gives none (the `recant-emu`
/// and `recant run --engine emu` command lines).
pub const DEFAULT_STEPS: u64 = 1_000_000;

#[doc = "Execute at most `n` steps; a stopped machine stays stopped."]
pub fn run(n: u64, r: Res) -> Res {
    let (res, _) = run_counted(n, r);
    res
}

#[doc = "Execute at most `n` steps and return `(result, attempted_steps)`."]
pub fn run_counted(n: u64, r: Res) -> (Res, u64) {
    let m = match r {
        Res::Run(m) => m,
        stop @ Res::Stop(..) => return (stop, 0),
    };
    if m.regs.len() == 32 && m.park.len() == 32 {
        let (res, steps) = step_fast::run_warmup_counted(n, m);
        recant_meter::charge(recant_meter::Unit::Emu, steps);
        return (res, steps);
    }
    run_by_counted(n, Res::Run(m), |_| {}, None)
}

#[doc = "Execute at most `n` steps, invoking `seen` before each attempted step."]
pub fn run_seen(n: u64, r: Res, seen: impl FnMut(&Machine)) -> Res {
    run_by(n, r, seen, None)
}

#[doc = "Execute at most `n` steps using `code` when it matches program memory, invoking `seen` before each step."]
pub fn run_code(n: u64, r: Res, code: &Code, seen: impl FnMut(&Machine)) -> Res {
    let m = match r {
        Res::Run(m) => m,
        stop @ Res::Stop(..) => return stop,
    };
    if !code.is_of_prog(&m.prog) {
        return run_by(n, Res::Run(m), seen, None);
    }
    if m.regs.len() == 32 && m.park.len() == 32 && m.regs[0] == 0 {
        return step_fast::run_seen(n, m, code, seen);
    }
    run_by(n, Res::Run(m), seen, Some(code))
}

#[doc = "Unobserved `run_code` using the compiled compact-bytecode VM when `code` matches program memory."]
pub fn run_code_quiet(n: u64, r: Res, code: &Code) -> Res {
    let (res, _) = run_code_counted(n, r, code);
    res
}

#[doc = "Unobserved `run_code` returning `(result, attempted_steps)`."]
pub fn run_code_counted(n: u64, r: Res, code: &Code) -> (Res, u64) {
    let m = match r {
        Res::Run(m) => m,
        stop @ Res::Stop(..) => return (stop, 0),
    };
    if !code.is_of_prog(&m.prog) {
        return run_by_counted(n, Res::Run(m), |_| {}, None);
    }
    if m.regs.len() == 32 && m.park.len() == 32 {
        let (res, steps) = step_fast::run_quiet_counted(n, m, code);
        recant_meter::charge(recant_meter::Unit::Emu, steps);
        return (res, steps);
    }
    run_by_counted(n, Res::Run(m), |_| {}, Some(code))
}

fn step_in(m: &mut Machine, code: Option<&Code>) -> Result<(), Trap> {
    match code {
        Some(c) => step_by(m, c),
        None => step_by(m, &Words),
    }
}

fn run_by(n: u64, r: Res, seen: impl FnMut(&Machine), code: Option<&Code>) -> Res {
    run_by_counted(n, r, seen, code).0
}

fn run_by_counted(
    n: u64,
    r: Res,
    mut seen: impl FnMut(&Machine),
    code: Option<&Code>,
) -> (Res, u64) {
    let mut m = match r {
        Res::Run(m) => m,
        stop @ Res::Stop(..) => return (stop, 0),
    };
    for i in 0..n {
        seen(&m);
        if let Err(t) = step_in(&mut m, code) {
            recant_meter::charge(recant_meter::Unit::Emu, i + 1);
            return (Res::Stop(t, m), i + 1);
        }
    }
    recant_meter::charge(recant_meter::Unit::Emu, n);
    (Res::Run(m), n)
}
