//! Stage execution helpers for [`Core`]: IF (`fetch_stage`), ID
//! (`decode_stage`, `interleave_instr`, `commit`), MEM (`mem_stage`), and WB
//! (`writeback`, `check_retire`). Split along domain seams from
//! `pipeline.rs` to keep every file well under the 500 LOC ceiling.

use recant_emu::encoding::decode as decode_word;
use recant_emu::isa::{Instr, Reg};
use recant_emu::machine::{Dir, Machine, Trap};

use crate::bundle::{self, Issued};
use crate::decode::{Resolved, decode_instr, delta};
use crate::invariants::{Invariant, Violation};
use crate::mem::{access, held, in_rom};
use crate::pipeline::{Core, UnFetch, is_branch};
use crate::uop::{Fetched, Stage, Uop};

impl Core {
    /// IF: fetch for the thread whose slot this is.
    pub(super) fn fetch_stage(&mut self) -> Result<(), Violation> {
        let t = (self.cycle % self.timing.threads as u64) as usize;
        if t >= self.threads.len() || !self.threads[t].ready_at(self.cycle) {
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
                if self.pairing.is_some() && th.issued < th.limit {
                    let pc2 = match th.m.dir {
                        Dir::Forward => pc.wrapping_add(delta(th.m.br)),
                        Dir::Backward => pc.wrapping_sub(delta(th.m.br)),
                    };
                    if let Some(&word) = th.m.prog.get(pc2 as usize) {
                        self.events.fetches += 1;
                        self.fetch2 = Some(Fetched {
                            thread: t,
                            word,
                            pc: pc2,
                        });
                    }
                }
            }
        }
        Ok(())
    }

    /// ID: hazard check, decode, traps, branch and PC resolution.
    pub(super) fn decode_stage(
        &mut self,
        f: Fetched,
        second: Option<Fetched>,
    ) -> Result<(), Violation> {
        let t = f.thread;
        let i = decode_word(f.word);
        self.interleave_instr(t, i)?;
        self.events.count_decode_instr(i);
        let res = decode_instr(&self.threads[t].m, f, i);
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
                for w in u.writes.iter().chain(u.park.iter().map(|(r, _)| r)) {
                    th.pending[w.index()] += 1;
                }
                if let Some(u2) = &b {
                    for w in u2.writes.iter().chain(u2.park.iter().map(|(r, _)| r)) {
                        th.pending[w.index()] += 1;
                    }
                    self.lane2[0] = b;
                }
                self.stages[0] = Some(u);
            }
        }
        Ok(())
    }

    /// Invariant 1 at ID for the decoded instruction `i` of thread `t`: no
    /// operand (value or park flag) has an older write of its thread pending.
    pub(crate) fn interleave_instr(&self, t: usize, i: Instr) -> Result<(), Violation> {
        for r in i.operands() {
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
    pub(super) fn mem_stage(&mut self, first: usize, second: bool) -> Result<(), Violation> {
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
    pub(super) fn writeback(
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
            Some(b) => bundle::with_after_first(&mut self.threads[t].m, &u, b, |m| retired(t, m)),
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

impl Core {
    /// Compare every pipeline latch, the barrel phase and the scheduler.
    /// Elapsed clocks, retirements, memory high-water marks and energy
    /// counters are cumulative observations outside the reversible state.
    pub(crate) fn same_pipeline(&self, other: &Self) -> bool {
        let slots = self.timing.threads as u64;
        self.timing == other.timing
            && self.unfetch == other.unfetch
            && self.dual_issue() == other.dual_issue()
            && self.rom == other.rom
            && self.cycle % slots == other.cycle % slots
            && self.released == other.released
            && self.fetch == other.fetch
            && self.fetch2 == other.fetch2
            && self.stages == other.stages
            && self.lane2 == other.lane2
            && self.threads.len() == other.threads.len()
            && self.threads.iter().zip(&other.threads).all(|(a, b)| {
                a.stop == b.stop
                    && a.resolved == b.resolved
                    && a.in_flight == b.in_flight
                    && a.pending == b.pending
                    && a.port == b.port
                    && a.launch_delay == b.launch_delay
                    && a.ready_cycle == b.ready_cycle
                    && a.limit == b.limit
                    && a.issued == b.issued
            })
    }
}
