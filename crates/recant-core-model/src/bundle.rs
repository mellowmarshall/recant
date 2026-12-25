//! Dual issue (#404): 2-wide bundles, paired in ID by #2 §6 invariant 9,
//! bidirectional disjointness, W_A ∩ (R_B ∪ W_B) = ∅ ∧ W_B ∩ (R_A ∪ W_A) = ∅,
//! and checked again at run time by a second, independent computation.
//! An option of the core ([`crate::pipeline::Core::with_dual_issue`]), off
//! by default; PISA-T is unchanged (no bundle encoding: the core pairs two
//! consecutive instructions of a thread).
//!
//! **Resources.** Every architectural resource an instruction reads or
//! writes: each register's value and its park flag (ID's `TPark` test
//! reads every operand's flag, so every operand's flag is read), BR, DIR,
//! the data memory, the input and the output stream. Every instruction
//! reads BR (its guard, BR = 0, and its step Δ) and DIR; nothing in a run
//! writes DIR (the host flips it on a drained thread, invariant 8). The PC
//! is the bundle's sequencer, not a resource: by invariant 7 each step adds
//! Δ = BR or 1, and with BR written by neither member the two steps are
//! Δ + Δ in either order, so the PC flow is BR.
//!
//! **Pairing** ([`pairs`]): from the two instruction words alone (the
//! decoded controls), a static read and write set per instruction. The
//! pair issues when the sets meet the rule and these structural limits,
//! each a model assumption [I]:
//!
//! - at most one data-memory access (EXCH, MXOR) per bundle: a thread's
//!   bank has one port and the MEM stage one 5-ramp sequence;
//! - a branch, a come-from or SWAPBR (anything that writes BR, the PC flow)
//!   is alone. The limit "alone or last" would fail invariant 9 itself:
//!   every instruction reads BR, so a BR write in either slot meets the
//!   other's read;
//! - a horizon (BURN, IN_EXCH, OUT_COMMIT) and HALT or an illegal word are
//!   alone.
//!
//! **Backward**, the same rule pairs the next two instructions in the
//! backward order: the first at PC − Δ, the second at PC − 2Δ. The rule is
//! symmetric, so either order of a bundle gives the same state, and the
//! core retires its two instructions in the run's order, each compared
//! with the emulator's step.
//!
//! **Fetch.** IF reads the thread's next two words at once, the second at
//! the first's PC ± Δ(BR); ID issues the second only if the pair meets the
//! rule. The second word's address is exact whenever it issues (the first
//! writes no BR), and a word ID does not issue was never decoded: nothing
//! is erased (invariant 5), the read of the unclocked IMEM is counted
//! (`Events::fetches`, `Events::unpaired`) and its latch is cleared by the
//! read's own un-read [I].
//!
//! **No forwarding, N unchanged.** Both members travel the stages in one
//! slot and write back in the same cycle, P − 2 cycles after their ID; the
//! thread's next ID is N cycles after, and N = P − 1 > P − 2, so no member
//! of the next bundle reads a register or a flag either member has yet to
//! write back (invariant 1, checked as before for each member). Within a
//! bundle there is no RAW and no WAR by invariant 9.
//!
//! **The run-time check** ([`check`]) does not reuse the pairing's sets: it
//! takes each member's effects from what ID made of it (the [`Uop`]'s
//! operand copies, write targets, park write, data address, output word,
//! and the [`Resolved`] BR and input pop against BR before it), with the
//! memory cell written read off the MEM sequence ([`crate::mem::sequence`]),
//! and checks the rule and the structural limits on them. A failure stops
//! the run with [`Invariant::Bundle`](crate::invariants::Invariant::Bundle).

use recant_emu::encoding::decode as decode_word;
use recant_emu::isa::{Instr, Reg};
use recant_emu::machine::Machine;

use crate::decode::{Resolved, decode_instr};
use crate::invariants::{Invariant, Violation};
use crate::mem::{Tick, sequence};
use crate::pipeline::{Core, is_branch};
use crate::uop::{Fetched, Uop};

/// An architectural resource of a thread.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Resource {
    /// A register's value.
    Reg(Reg),
    /// A register's park flag.
    Flag(Reg),
    /// The branch register (the PC flow).
    Br,
    /// The direction.
    Dir,
    /// A data-memory word, by address (the run-time check's: the pairing
    /// sees no address, and with at most one access per bundle no word can
    /// be shared, so it takes an access as a kind, not a resource).
    Mem(usize),
    /// The input stream.
    Input,
    /// The output stream.
    Output,
}

/// What an instruction is, for the structural limits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// Pairs by the rule.
    Plain,
    /// A data-memory access: pairs by the rule, at most one per bundle.
    Mem,
    /// Writes BR, a horizon, or stops: alone.
    Alone,
}

const MISC_BR: u8 = 1 << 0;
const MISC_DIR: u8 = 1 << 1;
const MISC_INPUT: u8 = 1 << 2;
const MISC_OUTPUT: u8 = 1 << 3;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct ResourceMask {
    rf: u64,
    misc: u8,
    mem: Option<usize>,
}

impl ResourceMask {
    const EMPTY: ResourceMask = ResourceMask {
        rf: 0,
        misc: 0,
        mem: None,
    };
    const BR_DIR: ResourceMask = ResourceMask {
        rf: 0,
        misc: MISC_BR | MISC_DIR,
        mem: None,
    };

    fn insert_reg(&mut self, r: Reg) {
        self.rf |= 1u64 << r.index();
    }

    fn insert_flag(&mut self, r: Reg) {
        self.rf |= 1u64 << (32 + r.index());
    }

    fn insert_reg_and_flag(&mut self, r: Reg) {
        self.rf |= 0x0000_0001_0000_0001u64 << r.index();
    }

    fn overlaps_either(self, a: ResourceMask, b: ResourceMask) -> bool {
        (self.rf & (a.rf | b.rf)) != 0
            || (self.misc & (a.misc | b.misc)) != 0
            || matches!(self.mem, Some(m) if a.mem == Some(m) || b.mem == Some(m))
    }

    fn first_overlap(self, a: ResourceMask, b: ResourceMask) -> Option<Resource> {
        let rf = self.rf & (a.rf | b.rf);
        if rf != 0 {
            let regs = rf as u32;
            if regs != 0 {
                return Some(Resource::Reg(Reg::from_bits(regs.trailing_zeros())));
            }
            let flags = (rf >> 32) as u32;
            return Some(Resource::Flag(Reg::from_bits(flags.trailing_zeros())));
        }
        if let Some(m) = self.mem
            && (a.mem == Some(m) || b.mem == Some(m))
        {
            return Some(Resource::Mem(m));
        }
        let misc = self.misc & (a.misc | b.misc);
        if misc & MISC_BR != 0 {
            return Some(Resource::Br);
        }
        if misc & MISC_DIR != 0 {
            return Some(Resource::Dir);
        }
        if misc & MISC_INPUT != 0 {
            return Some(Resource::Input);
        }
        if misc & MISC_OUTPUT != 0 {
            return Some(Resource::Output);
        }
        None
    }
}

/// The pairing's static sets of `i`: reads, writes and kind, the same in
/// both directions (a step and its undo touch the same resources).
fn statics(i: Instr) -> (ResourceMask, ResourceMask, Kind) {
    let regs = |w: &[Reg], r: &[Reg]| {
        let mut reads = ResourceMask::BR_DIR;
        let mut writes = ResourceMask::EMPTY;
        for &x in w {
            reads.insert_reg_and_flag(x);
            writes.insert_reg(x);
        }
        for &x in r {
            reads.insert_reg_and_flag(x);
        }
        (reads, writes)
    };
    let plain = |w: &[Reg], r: &[Reg]| {
        let (reads, writes) = regs(w, r);
        (reads, writes, Kind::Plain)
    };
    match i {
        Instr::Add { d, s } | Instr::Sub { d, s } | Instr::Xor { d, s } => plain(&[d], &[s]),
        Instr::Neg { d } | Instr::Addi { d, .. } | Instr::Xori { d, .. } => plain(&[d], &[]),
        Instr::Rotl { d, .. } | Instr::Rotr { d, .. } => plain(&[d], &[]),
        Instr::Andx { d, a, b }
        | Instr::Orx { d, a, b }
        | Instr::Mac { d, a, b }
        | Instr::Sltux { d, a, b } => plain(&[d], &[a, b]),
        Instr::Sllx { d, a, .. } | Instr::Srlx { d, a, .. } => plain(&[d], &[a]),
        Instr::Swap { a, b } => plain(&[a, b], &[]),
        Instr::Cswap { c, a, b } => plain(&[a, b], &[c]),
        Instr::Park { d } | Instr::Wake { d } | Instr::Parkz { d } | Instr::Wakez { d } => {
            let (reads, _) = regs(&[], &[d]);
            let mut writes = ResourceMask::EMPTY;
            writes.insert_flag(d);
            (reads, writes, Kind::Plain)
        }
        Instr::Mxor { d, a } | Instr::Exch { d, a } => {
            let (reads, writes) = regs(&[d], &[a]);
            (reads, writes, Kind::Mem)
        }
        _ => (ResourceMask::EMPTY, ResourceMask::EMPTY, Kind::Alone),
    }
}

/// W_A ∩ (R_B ∪ W_B) = ∅ ∧ W_B ∩ (R_A ∪ W_A) = ∅.
fn disjoint(
    (ra, wa): (ResourceMask, ResourceMask),
    (rb, wb): (ResourceMask, ResourceMask),
) -> bool {
    !wa.overlaps_either(rb, wb) && !wb.overlaps_either(ra, wa)
}

/// The pairing rule: the instructions `a` then `b` (in the run's order)
/// issue together. Static: decided on the decoded controls alone.
pub fn pairs(a: Instr, b: Instr) -> bool {
    let (ra, wa, ka) = statics(a);
    let (rb, wb, kb) = statics(b);
    let limits = !matches!(
        (ka, kb),
        (Kind::Alone, _) | (_, Kind::Alone) | (Kind::Mem, Kind::Mem)
    );
    limits && disjoint((ra, wa), (rb, wb))
}

/// An issued member of a bundle, as ID made it: its micro-op, what it
/// resolved, and BR before it.
#[derive(Clone, Copy, Debug)]
pub struct Issued<'a> {
    /// The micro-op.
    pub u: &'a Uop,
    /// BR, PC and the input pop it resolved.
    pub r: Resolved,
    /// BR before it.
    pub br: u32,
}

impl Issued<'_> {
    /// Its effects, from the micro-op and its resolution: reads, writes.
    fn effects(&self) -> (ResourceMask, ResourceMask) {
        let u = self.u;
        let mut reads = ResourceMask::BR_DIR;
        for &r in &u.regs[..u.nops] {
            reads.insert_reg_and_flag(r);
        }
        let mut writes = ResourceMask::EMPTY;
        for &r in u.writes.iter() {
            writes.insert_reg(r);
        }
        if let Some((r, _)) = u.park {
            writes.insert_flag(r);
        }
        if let Some(a) = u.addr {
            reads.mem = Some(a);
            if sequence(u.ctrl).contains(&Tick::Write) {
                writes.mem = Some(a);
            }
        }
        if self.r.br != self.br || u.come.is_some() {
            writes.misc |= MISC_BR;
        }
        if self.r.pops {
            reads.misc |= MISC_INPUT;
            writes.misc |= MISC_INPUT;
        }
        if u.out.is_some() {
            writes.misc |= MISC_OUTPUT;
        }
        (reads, writes)
    }
}

struct Restore<'a> {
    m: &'a mut Machine,
    pc: u32,
    mem: Option<(usize, u32)>,
}

impl Drop for Restore<'_> {
    fn drop(&mut self) {
        self.m.pc = self.pc;
        if let Some((addr, val)) = self.mem {
            self.m.mem[addr] = val;
        }
    }
}

pub(crate) fn with_after_first<R>(
    m: &mut Machine,
    a: &Uop,
    b: &Uop,
    f: impl FnOnce(&Machine) -> R,
) -> R {
    let saved_pc = m.pc;
    let writes_mem = sequence(b.ctrl).contains(&Tick::Write);
    let saved_mem = if let (Some(addr), true) = (b.addr, writes_mem) {
        let wrote = b.val(b.writes[0]);
        assert_eq!(
            m.mem[addr], wrote,
            "{:?} wrote {:#x} at {addr}",
            b.ctrl, m.mem[addr]
        );
        let prev = m.mem[addr];
        m.mem[addr] = b.results[0];
        Some((addr, prev))
    } else {
        None
    };
    m.pc = if b.back { a.pc } else { b.pc };
    let guard = Restore {
        m,
        pc: saved_pc,
        mem: saved_mem,
    };
    let out = f(guard.m);
    drop(guard);
    out
}

/// The thread's state `m` after the first member `a` of a bundle retires,
/// without the second member `b`, for the per-instruction comparison: ID has
/// moved the PC past both and MEM may have written `b`'s cell before WB, so
/// the state after `a` has the PC between them (BR is written by neither)
/// and `b`'s cell as it was (an EXCH's old word is its result). `b`'s
/// registers and flags are written in WB, after `a`'s. The cell must hold
/// the word `b` wrote (its target's copy), so a wrong write stops here, at
/// `a`, not one instruction later.
pub fn after_first(m: &Machine, a: &Uop, b: &Uop) -> Machine {
    let mut m = m.clone();
    m.pc = if b.back { a.pc } else { b.pc };
    if let (Some(addr), true) = (b.addr, sequence(b.ctrl).contains(&Tick::Write)) {
        let wrote = b.val(b.writes[0]);
        assert_eq!(
            m.mem[addr], wrote,
            "{:?} wrote {:#x} at {addr}",
            b.ctrl, m.mem[addr]
        );
        m.mem[addr] = b.results[0];
    }
    m
}

/// The run-time check of an issued bundle `a` then `b`: invariant 9 on
/// their effects as ID made them (evaluated apart from [`pairs`]), then
/// the structural limits. What breaks,
/// if anything.
pub fn check(a: &Issued, b: &Issued) -> Result<(), String> {
    let (ra, wa) = a.effects();
    let (rb, wb) = b.effects();
    if let Some(x) = wa
        .first_overlap(rb, wb)
        .or_else(|| wb.first_overlap(ra, wa))
    {
        return Err(format!(
            "{:?} and {:?} share {x:?}, written by one of them",
            a.u.ctrl, b.u.ctrl
        ));
    }
    if a.u.addr.is_some() && b.u.addr.is_some() {
        return Err(format!(
            "{:?} and {:?}: two data-memory accesses in one bundle",
            a.u.ctrl, b.u.ctrl
        ));
    }
    let alone = |u: &Uop| {
        u.ctrl.is_horizon() || is_branch(u.ctrl) || matches!(u.ctrl, Instr::Swapbr { .. })
    };
    if let Some(u) = [a.u, b.u].into_iter().find(|u| alone(u)) {
        return Err(format!(
            "{:?}, a branch, SWAPBR or horizon, in a bundle",
            u.ctrl
        ));
    }
    Ok(())
}

impl Core {
    /// The core with dual issue (#404, [`crate::bundle`]): each slot
    /// issues its thread's next two instructions as a bundle when they meet
    /// invariant 9 and the structural limits ([`pairs`]).
    pub fn with_dual_issue(self) -> Core {
        self.with_pairing(pairs)
    }

    /// The core with dual issue by the pairing rule `rule` in place of
    /// [`pairs`]: for the near-miss tests, where a wrong rule must
    /// be caught by the run-time check.
    pub fn with_pairing(mut self, rule: fn(Instr, Instr) -> bool) -> Core {
        self.pairing = Some(rule);
        self
    }

    /// Whether the core issues bundles (off unless set).
    pub fn dual_issue(&self) -> bool {
        self.pairing.is_some()
    }

    /// ID of the second word `f` fetched with the issued `a`: decoded and
    /// issued if the pairing rule pairs the two, its trap stopping the
    /// thread after `a`. Both members decode on the thread's state at the
    /// start of the cycle (ID reads them at once), and the bundle is checked
    /// by invariant 9's independent computation ([`check`]) before either is
    /// committed; the caller commits `a`, then the second.
    pub(crate) fn decode_second(
        &mut self,
        a: Issued,
        f: Fetched,
    ) -> Result<Option<(Uop, Resolved)>, Violation> {
        let t = f.thread;
        let rule = self.pairing.expect("a second word only with dual issue");
        let i = decode_word(f.word);
        if !rule(a.u.ctrl, i) {
            self.events.unpaired += 1;
            return Ok(None);
        }
        self.interleave_instr(t, i)?;
        self.events.count_decode_instr(i);
        self.threads[t].issued += 1;
        let br = self.threads[t].m.br;
        let (u, r) = match decode_instr(&self.threads[t].m, f, i) {
            Err(trap) => {
                self.threads[t].stop = Some(trap);
                self.events.traps += 1;
                self.events.unpaired += 1;
                return Ok(None);
            }
            Ok(ur) => ur,
        };
        let b = Issued { u: &u, r, br };
        if let Err(e) = check(&a, &b) {
            return Err(self.violation(Invariant::Bundle, t, e));
        }
        self.threads[t].in_flight += 1;
        self.events.bundles += 1;
        Ok(Some((u, r)))
    }
}

#[cfg(test)]
mod tests;
