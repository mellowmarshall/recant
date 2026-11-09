//! The cycle loop: the barrel scheduler and the five stages.
//!
//! Each cycle the latches move one stage, then the stages act in the order
//! IF, ID, EX, MEM, WB on the thread state as it was when the cycle began
//! for everything ID reads (WB's writes of this cycle are still pending
//! when ID reads, so a register written back in a cycle is readable only
//! from the next: no bypass). IF fetches for thread `cycle mod N`.

use recant_emu::encoding::decode as decode_word;
use recant_emu::isa::{Instr, Reg};
use recant_emu::machine::{Dir, Machine, Res, Trap};

use crate::bundle::{self, Issued};
use crate::decode::{Resolved, decode, delta};
use crate::events::Events;
use crate::exec::execute;
use crate::invariants::{Invariant, Violation};
use crate::mem::{Port, Rom, access, held, in_rom};
use crate::timing::Timing;
use crate::uop::{Class, Fetched, Stage, Uop};

/// Where WB takes the instruction bits it un-decodes from (#2 §6
/// invariant 4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnFetch {
    /// The word carried down the stage latches.
    Carried,
    /// A second IMEM read at the instruction's PC (the fallback).
    Reread,
}

/// One barrel thread: a whole PISA-T machine context with its own data
/// bank and memory port.
#[derive(Clone, Debug)]
pub struct Thread {
    /// The architectural state (registers, park flags, PC, BR, DIR, its
    /// IMEM words, its data bank, its I/O streams).
    pub m: Machine,
    /// The trap that stopped it.
    pub stop: Option<Trap>,
    /// Instructions retired.
    pub retired: u64,
    /// The data-bank words it holds: the highest address + 1 of its
    /// accesses outside the read-only region, less the region's words below
    /// that ([`crate::mem::held`]).
    pub touched: usize,
    top: usize,
    limit: u64,
    pub(crate) issued: u64,
    resolved: bool,
    pub(crate) in_flight: u32,
    pending: Vec<u32>,
    port: Port,
}

impl Thread {
    fn runnable(&self) -> bool {
        self.stop.is_none() && self.issued < self.limit
    }
}

/// The core: N thread contexts and the pipeline latches.
#[derive(Clone, Debug)]
pub struct Core {
    /// The shape.
    pub timing: Timing,
    /// The un-fetch source.
    pub unfetch: UnFetch,
    /// The contexts (at most N are scheduled). A host changes a context
    /// only through [`Core::load`], [`Core::set_dir`] and [`Core::take`]:
    /// they keep the record of which contexts' state is released.
    pub threads: Vec<Thread>,
    /// The cycle count.
    pub cycle: u64,
    /// The events counted.
    pub events: Events,
    /// The read-only data region (#392), empty unless set by
    /// [`Core::with_rom`].
    pub rom: Rom,
    fetch: Option<Fetched>,
    stages: Vec<Option<Uop>>,
    released: Vec<bool>,
    /// The pairing rule of the dual issue, `None` for single issue.
    pub(crate) pairing: Option<fn(Instr, Instr) -> bool>,
    /// The second word fetched with `fetch`.
    fetch2: Option<Fetched>,
    /// The second lane's stage latches, alongside `stages`.
    lane2: Vec<Option<Uop>>,
}

/// A run's result for one thread, in the emulator's terms.
pub type Outcome = Res;

impl Core {
    /// A core of shape `timing` running `machines`, one per thread.
    pub fn new(timing: Timing, unfetch: UnFetch, machines: Vec<Machine>) -> Core {
        assert!(
            machines.len() <= timing.threads,
            "{} programs for {} threads",
            machines.len(),
            timing.threads
        );
        let released = (0..timing.threads).map(|t| t >= machines.len()).collect();
        let threads = machines
            .into_iter()
            .map(|m| Thread {
                pending: vec![0; m.regs.len().max(32)],
                m,
                stop: None,
                retired: 0,
                touched: 0,
                top: 0,
                limit: 0,
                issued: 0,
                resolved: true,
                in_flight: 0,
                port: Port::default(),
            })
            .collect();
        Core {
            timing,
            unfetch,
            threads,
            cycle: 0,
            events: Events::default(),
            rom: 0..0,
            fetch: None,
            stages: vec![None; (timing.depth() - 1) as usize],
            released,
            pairing: None,
            fetch2: None,
            lane2: vec![None; (timing.depth() - 1) as usize],
        }
    }

    /// The core with the data addresses `rom` of every thread taken as the
    /// read-only region (its place [I], [`crate::mem::Rom`]).
    pub fn with_rom(mut self, rom: Rom) -> Core {
        for th in &mut self.threads {
            th.touched = held(&rom, th.top);
        }
        self.rom = rom;
        self
    }

    pub(crate) fn violation(
        &self,
        invariant: Invariant,
        thread: usize,
        detail: String,
    ) -> Violation {
        Violation {
            invariant,
            cycle: self.cycle,
            thread,
            detail,
        }
    }

    /// Flip thread `t`'s DIR and clear its stop, as the host does between
    /// a run and its back run; the thread must be drained (invariant 8).
    pub fn set_dir(&mut self, t: usize, dir: Dir) -> Result<(), Violation> {
        if self.threads[t].in_flight != 0 {
            let n = self.threads[t].in_flight;
            return Err(self.violation(
                Invariant::DirDrain,
                t,
                format!("{n} instructions in flight"),
            ));
        }
        let th = &mut self.threads[t];
        th.m.dir = dir;
        th.stop = None;
        self.released[t] = false;
        Ok(())
    }

    /// Put machine `m` in thread `t`, as the host does between runs (a
    /// new store); the thread must be drained (invariant 8).
    pub fn load(&mut self, t: usize, m: Machine) -> Result<(), Violation> {
        self.set_dir(t, m.dir)?;
        let th = &mut self.threads[t];
        th.pending = vec![0; m.regs.len().max(32)];
        th.m = m;
        Ok(())
    }

    /// Thread `t`'s result: stopped with its trap, or running.
    pub fn outcome(&self, t: usize) -> Outcome {
        let th = &self.threads[t];
        match th.stop {
            Some(trap) => Res::Stop(trap, th.m.clone()),
            None => Res::Run(th.m.clone()),
        }
    }

    /// Thread `t`'s result, taken by the host. If the thread has stopped
    /// and drained, its context's state is not needed (released) from here
    /// until the host loads a new machine in it or restarts it
    /// ([`Core::load`], [`Core::set_dir`]); a thread that has not stopped
    /// can still run, so taking its state releases nothing.
    pub fn take(&mut self, t: usize) -> Outcome {
        let th = &self.threads[t];
        if th.stop.is_some() && th.in_flight == 0 {
            self.released[t] = true;
        }
        self.outcome(t)
    }

    /// Run every thread for at most `limit` more instructions each (the
    /// emulator's `run(limit, ..)`), until each has stopped or reached its
    /// limit and the pipeline has drained. `retired` sees each thread's
    /// state after each instruction it retires.
    pub fn run(
        &mut self,
        limit: u64,
        mut retired: impl FnMut(usize, &Machine),
    ) -> Result<(), Violation> {
        for th in &mut self.threads {
            th.limit = limit;
            th.issued = 0;
        }
        let start = self.cycle;
        let r = self.cycles(&mut retired);
        recant_meter::charge(recant_meter::Unit::Core, self.cycle - start);
        r
    }

    fn cycles(&mut self, retired: &mut impl FnMut(usize, &Machine)) -> Result<(), Violation> {
        loop {
            let busy = self.fetch.is_some() || self.stages.iter().any(Option::is_some);
            let busy = busy || self.lane2.iter().any(Option::is_some);
            if !busy && !self.threads.iter().any(Thread::runnable) {
                return Ok(());
            }
            self.step(retired)?;
        }
    }

    /// One clock cycle.
    fn step(&mut self, retired: &mut impl FnMut(usize, &Machine)) -> Result<(), Violation> {
        self.cycle += 1;
        self.events.cycles += 1;
        for lane in [&mut self.stages, &mut self.lane2] {
            lane.rotate_right(1);
            lane[0] = None;
        }
        let incoming = self.fetch.take();
        let second = self.fetch2.take();
        self.fetch_stage()?;
        if let Some(f) = incoming {
            self.decode_stage(f, second)?;
        }
        let ex = self.timing.ex as usize;
        for k in 0..ex {
            for lane in [&mut self.stages, &mut self.lane2] {
                if let Some(u) = &mut lane[1 + k] {
                    let c = Class::of(u.ctrl).index();
                    self.events.ex_subcycles[c] += 1;
                    if k + 1 == ex {
                        execute(u);
                        self.events.passes[c] += 1;
                    }
                }
            }
        }
        self.mem_stage(1 + ex, false)?;
        self.mem_stage(1 + ex, true)?;
        let last = self.stages.len() - 1;
        // a bundle retires in the run's order, the first lane then the second
        let second = self.lane2[last].take();
        if let Some(u) = self.stages[last].take() {
            self.writeback(u, retired, second.as_ref())?;
        }
        if let Some(u) = second {
            self.writeback(u, retired, None)?;
        }
        let live: Vec<bool> = (0..self.timing.threads)
            .map(|t| {
                self.threads
                    .get(t)
                    .is_some_and(|t| t.runnable() || t.in_flight > 0)
            })
            .collect();
        self.events.live_contexts += live.iter().filter(|l| **l).count() as u64;
        let released: Vec<bool> = live
            .iter()
            .zip(&self.released)
            .map(|(l, r)| *r && !l)
            .collect();
        self.events.count_released(&released);
        let occupied = self
            .stages
            .iter()
            .chain(&self.lane2)
            .filter(|s| s.is_some())
            .count()
            + usize::from(self.fetch.is_some());
        self.events.occupied += occupied as u64;
        Ok(())
    }

    /// IF: fetch for the thread whose slot this is.
    fn fetch_stage(&mut self) -> Result<(), Violation> {
        let t = (self.cycle % self.timing.threads as u64) as usize;
        if t >= self.threads.len() || !self.threads[t].runnable() {
            return Ok(());
        }
        if !self.threads[t].resolved {
            return Err(self.violation(
                Invariant::NoSpeculation,
                t,
                "fetch before the previous instruction resolved its PC in ID".into(),
            ));
        }
        let th = &mut self.threads[t];
        th.issued += 1;
        let pc = match th.m.dir {
            Dir::Forward => th.m.pc,
            Dir::Backward => th.m.pc.wrapping_sub(delta(th.m.br)),
        };
        match th.m.prog.get(pc as usize) {
            None => {
                th.stop = Some(Trap::TPc);
                self.events.traps += 1;
            }
            Some(&word) => {
                th.resolved = false;
                th.in_flight += 1;
                self.events.fetches += 1;
                self.fetch = Some(Fetched {
                    thread: t,
                    word,
                    pc,
                });
                // the next word in the run's order, at PC ± Δ: exact when
                // it issues (the first then writes no BR)
                let pc2 = match th.m.dir {
                    Dir::Forward => pc.wrapping_add(delta(th.m.br)),
                    Dir::Backward => pc.wrapping_sub(delta(th.m.br)),
                };
                let word2 = th.m.prog.get(pc2 as usize).copied();
                if let (Some(_), Some(word), true) = (self.pairing, word2, th.issued < th.limit) {
                    self.events.fetches += 1;
                    self.fetch2 = Some(Fetched {
                        thread: t,
                        word,
                        pc: pc2,
                    });
                }
            }
        }
        Ok(())
    }

    /// ID: hazard check, decode, traps, branch and PC resolution.
    fn decode_stage(&mut self, f: Fetched, second: Option<Fetched>) -> Result<(), Violation> {
        let t = f.thread;
        self.interleave(f)?;
        self.events.count_decode(f.word);
        let res = decode(&self.threads[t].m, f);
        let th = &mut self.threads[t];
        th.resolved = true;
        match res {
            Err(trap) => {
                th.stop = Some(trap);
                th.in_flight -= 1;
                self.events.traps += 1;
                self.events.unpaired += u64::from(second.is_some());
            }
            Ok((u, r)) => {
                if is_branch(u.ctrl) {
                    self.events.resolves += 1;
                }
                let br = self.threads[t].m.br;
                let b = match second {
                    Some(f2) => self.decode_second(Issued { u: &u, r, br }, f2)?,
                    None => None,
                };
                self.commit(Stage::Id, &u, r)?;
                if let Some((u, r)) = &b {
                    self.commit(Stage::Id, u, *r)?;
                }
                let b = b.map(|(u, _)| u);
                let th = &mut self.threads[t];
                for u in std::iter::once(&u).chain(&b) {
                    for w in u.writes.iter().chain(u.park.iter().map(|(r, _)| r)) {
                        th.pending[w.index()] += 1;
                    }
                }
                self.stages[0] = Some(u);
                self.lane2[0] = b;
            }
        }
        Ok(())
    }

    /// Invariant 1 at ID for the word `f`: no operand (value or park flag)
    /// has an older write of its thread pending.
    pub(crate) fn interleave(&self, f: Fetched) -> Result<(), Violation> {
        let t = f.thread;
        for r in decode_word(f.word).operands() {
            let n = self.threads[t].pending.get(r.index()).copied().unwrap_or(0);
            if n != 0 {
                return Err(self.violation(
                    Invariant::Interleave,
                    t,
                    format!("ID reads r{} with {n} older writes pending", r.index()),
                ));
            }
        }
        Ok(())
    }

    /// Write BR and the PC (and take the input word) for `u`, from `stage`.
    fn commit(&mut self, stage: Stage, u: &Uop, r: Resolved) -> Result<(), Violation> {
        let t = u.thread;
        if stage != Stage::Id {
            return Err(self.violation(
                Invariant::NoSpeculation,
                t,
                format!("{:?} resolved in {stage:?}", u.ctrl),
            ));
        }
        let m = &self.threads[t].m;
        let ok = match m.dir {
            Dir::Forward => u.pc == m.pc && r.pc == u.pc.wrapping_add(delta(r.br)),
            Dir::Backward => u.pc == m.pc.wrapping_sub(delta(m.br)) && r.pc == u.pc,
        };
        if !ok {
            return Err(self.violation(
                Invariant::AdditivePc,
                t,
                format!("PC {:#x} -> {:#x} with BR {:#x}", m.pc, r.pc, r.br),
            ));
        }
        let m = &mut self.threads[t].m;
        m.br = r.br;
        m.pc = r.pc;
        if r.pops {
            m.input.pop_front();
        }
        Ok(())
    }

    /// MEM: the access of the instruction entering MEM at `first`, in the
    /// second lane if `second` (a bundle has at most one access).
    fn mem_stage(&mut self, first: usize, second: bool) -> Result<(), Violation> {
        let lane = if second {
            &mut self.lane2
        } else {
            &mut self.stages
        };
        let Some(u) = &mut lane[first] else {
            return Ok(());
        };
        let Some(addr) = u.addr else {
            return Ok(());
        };
        let t = u.thread;
        let rom = match in_rom(&self.rom, u.ctrl, addr) {
            Ok(r) => r,
            Err(e) => return Err(self.violation(Invariant::ReadOnly, t, e)),
        };
        let th = &mut self.threads[t];
        if !rom {
            th.top = th.top.max(addr + 1);
            th.touched = held(&self.rom, th.top);
        }
        match access(&mut th.m.mem, &mut th.port, u) {
            Ok(ticks) if ticks <= self.timing.mem_ticks() => {
                match rom {
                    true => self.events.rom_reads += 1,
                    false => self.events.mem_accesses += 1,
                }
                self.events.mem_ticks += u64::from(ticks);
                Ok(())
            }
            Ok(ticks) => Err(self.violation(
                Invariant::MemSequence,
                t,
                format!(
                    "{ticks} ticks in a {}-tick MEM stage",
                    self.timing.mem_ticks()
                ),
            )),
            Err(e) => Err(self.violation(Invariant::MemSequence, t, e)),
        }
    }

    /// WB: source uncompute, writeback, un-fetch, retire; `retired` sees
    /// the state after `u` without its bundle's `second` member, if any
    /// ([`bundle::after_first`]).
    fn writeback(
        &mut self,
        u: Uop,
        retired: &mut impl FnMut(usize, &Machine),
        second: Option<&Uop>,
    ) -> Result<(), Violation> {
        let t = u.thread;
        self.check_retire(&u)?;
        let th = &mut self.threads[t];
        for (r, v) in u.writes.iter().zip(&u.results) {
            th.m.set_reg(*r, *v);
        }
        if let Some((r, flag)) = u.park {
            th.m.set_park(r, flag);
        }
        if let Some(w) = u.out {
            th.m.output.push(w);
        }
        for w in u.writes.iter().chain(u.park.iter().map(|(r, _)| r)) {
            th.pending[w.index()] -= 1;
        }
        th.in_flight -= 1;
        th.retired += 1;
        self.events.count_retire(&u);
        match second {
            Some(b) => retired(t, &bundle::after_first(&self.threads[t].m, &u, b)),
            None => retired(t, &self.threads[t].m),
        }
        Ok(())
    }

    /// The checks of a retiring instruction (invariants 2, 3, 4, 6, 8).
    fn check_retire(&mut self, u: &Uop) -> Result<(), Violation> {
        let t = u.thread;
        let m = &self.threads[t].m;
        let fail = |inv, d: String| Err(self.violation(inv, t, d));
        if u.back != (m.dir == Dir::Backward) {
            return fail(Invariant::DirDrain, "retires against its DIR".into());
        }
        if let Some(r) = u.reads.iter().find(|r| m.reg(**r) != u.val(**r)) {
            return fail(
                Invariant::NondestructiveRead,
                format!("the copy of r{} does not uncompute", r.index()),
            );
        }
        let w = &u.writes;
        if w.contains(&Reg::ZERO)
            || (w.len() == 2 && w[0] == w[1])
            || w.iter().any(|r| u.reads.contains(r))
            || w.len() != u.results.len()
        {
            return fail(Invariant::Alias, format!("{:?} writes {w:?}", u.ctrl));
        }
        if let Some((before, off)) = u.come
            && before != off
        {
            return fail(
                Invariant::ComeFrom,
                format!("BR {before:#x}, offset {off:#x}"),
            );
        }
        let word = match self.unfetch {
            UnFetch::Carried => u.word,
            UnFetch::Reread => m.prog.get(u.pc as usize).copied().unwrap_or(0),
        };
        if decode_word(word) != u.ctrl {
            return fail(
                Invariant::UnFetch,
                format!("{:?} does not un-decode from {word:#010x}", u.ctrl),
            );
        }
        match self.unfetch {
            UnFetch::Carried => self.events.unfetch_carried += 1,
            UnFetch::Reread => self.events.imem_rereads += 1,
        }
        Ok(())
    }
}

/// A branch or come-from: resolved in ID.
pub(crate) fn is_branch(i: Instr) -> bool {
    matches!(
        i,
        Instr::Bnz { .. }
            | Instr::Cbnz { .. }
            | Instr::Bgtz { .. }
            | Instr::Cbgtz { .. }
            | Instr::Bra { .. }
            | Instr::Cbra { .. }
    )
}
