//! The cycle loop: the barrel scheduler and the five stages.
//!
//! Each cycle the latches move one stage, then the stages act in the order
//! IF, ID, EX, MEM, WB on the thread state as it was when the cycle began
//! for everything ID reads (WB's writes of this cycle are still pending
//! when ID reads, so a register written back in a cycle is readable only
//! from the next: no bypass). IF fetches for thread `cycle mod N`. Stage
//! execution helpers live in `pipeline/stages.rs`.

mod stages;

use recant_emu::isa::Instr;
use recant_emu::machine::{Dir, Machine, Res, Trap};

use crate::events::Events;
use crate::exec::execute;
use crate::invariants::{Invariant, Violation};
use crate::mem::{Port, Rom, held};
use crate::timing::Timing;
use crate::uop::{Class, ExOps, Fetched, Uop};

/// Where WB takes the instruction bits it un-decodes from (#2 §6
/// invariant 4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnFetch {
    /// The word carried down the stage latches.
    Carried,
    /// A second IMEM read at the instruction's PC (the fallback).
    Reread,
}

/// Per-cycle snapshot of active pipeline stages observed by
/// [`Core::run_observed`] (used by [`crate::tank`] for 8-phase tank-load
/// analysis).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CycleSnap {
    /// 1-based cycle number.
    pub cycle: u64,
    /// IMEM words fetched in IF this cycle (0, 1, or 2).
    pub if_fetches: u8,
    /// Classes of instructions decoded in ID this cycle (lane 0, optional lane 1).
    pub id_ops: [Option<Class>; 2],
    #[doc = "Decode attempts, including a trapping word that never enters EX."]
    pub id_decodes: u8,
    /// Register-file operand reads issued by ID this cycle.
    pub id_reads: u8,
    /// Active EX sub-cycles (`ex_ops[k]` holds lane 0 and lane 1 in `EX(k)`).
    pub ex_ops: ExOps,
    /// MEM ramps executed this cycle (0 or `MAX_TICKS`).
    pub mem_ticks: u8,
    /// Instructions retired in WB this cycle (0, 1, or 2).
    pub wb_ops: u8,
    #[doc = "Register writes retired by both lanes on this clock."]
    pub wb_writes: u8,
    #[doc = "BURN instructions retired in WB, excluding attempts stopped at a horizon."]
    pub wb_burns: u8,
    /// Register-file source uncomputes performed in WB this cycle.
    pub wb_uncomputes: u8,
    /// Number of live thread contexts held this cycle.
    pub live_contexts: usize,
}

/// Borrowed end-of-cycle observation, including the words that left IF and WB.
/// The public snapshot stays independent of latch layout.
pub(crate) struct CycleView<'a> {
    pub core: &'a Core,
    pub snap: &'a CycleSnap,
    pub decoded: [Option<Fetched>; 2],
    pub wb: [Option<&'a Uop>; 2],
    pub pair_blocked: bool,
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
    pub(super) top: usize,
    pub(super) limit: u64,
    pub(crate) issued: u64,
    pub(super) resolved: bool,
    pub(crate) in_flight: u32,
    pub(super) pending: Vec<u32>,
    pub(super) port: Port,
    /// Configured initial launch stagger delay (in cycles relative to `run` start).
    pub(super) launch_delay: u64,
    /// Cycle number after which this thread is eligible to fetch (`cycle > ready_cycle`).
    pub(super) ready_cycle: u64,
}

impl Thread {
    pub(super) fn runnable(&self) -> bool {
        self.stop.is_none() && self.issued < self.limit
    }

    pub(super) fn ready_at(&self, cycle: u64) -> bool {
        self.runnable() && cycle > self.ready_cycle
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
    pub(super) fetch: Option<Fetched>,
    pub(super) stages: Vec<Option<Uop>>,
    released: Vec<bool>,
    /// The pairing rule of the dual issue, `None` for single issue.
    pub(crate) pairing: Option<fn(Instr, Instr) -> bool>,
    /// The second word fetched with `fetch`.
    pub(super) fetch2: Option<Fetched>,
    /// The second lane's stage latches, alongside `stages`.
    pub(super) lane2: Vec<Option<Uop>>,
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
                launch_delay: 0,
                ready_cycle: 0,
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

    /// Maximum permitted per-thread launch delay in [`Core::with_launch_offsets`]
    /// (prevents saturating `ready_cycle` at `u64::MAX` and hanging [`Core::run`]).
    pub const MAX_LAUNCH_DELAY: u64 = 1_000_000;

    /// Configure initial barrel-thread launch staggers (in clock cycles relative
    /// to each [`Core::run`] / [`Core::run_observed`] call) to spread active
    /// datapath capacitance across the 5 barrel contexts without changing
    /// instruction semantics or barrel slot spacing (`cycle mod N`).
    ///
    /// Panics if any delay exceeds [`Core::MAX_LAUNCH_DELAY`].
    pub fn with_launch_offsets(mut self, offsets: &[u64]) -> Core {
        for (th, &delay) in self.threads.iter_mut().zip(offsets) {
            assert!(
                delay <= Self::MAX_LAUNCH_DELAY,
                "launch delay {delay} exceeds MAX_LAUNCH_DELAY ({})",
                Self::MAX_LAUNCH_DELAY
            );
            th.launch_delay = delay;
        }
        self
    }

    /// Configured per-thread launch delays, in clock cycles.
    pub fn launch_offsets(&self) -> Vec<u64> {
        self.threads.iter().map(|t| t.launch_delay).collect()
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
        self.run_inner(limit, &mut retired, false, &mut |_| Ok(()))
    }

    /// [`Core::run`], additionally invoking `on_cycle` with a [`CycleSnap`]
    /// at the end of every simulated clock cycle.
    pub fn run_observed(
        &mut self,
        limit: u64,
        retired: impl FnMut(usize, &Machine),
        mut on_cycle: impl FnMut(&CycleSnap),
    ) -> Result<(), Violation> {
        self.run_checked(limit, retired, |view| {
            on_cycle(view.snap);
            Ok(())
        })
    }

    pub(crate) fn run_checked(
        &mut self,
        limit: u64,
        mut retired: impl FnMut(usize, &Machine),
        mut on_cycle: impl FnMut(CycleView<'_>) -> Result<(), Violation>,
    ) -> Result<(), Violation> {
        self.run_inner(limit, &mut retired, true, &mut on_cycle)
    }

    fn run_inner(
        &mut self,
        limit: u64,
        retired: &mut impl FnMut(usize, &Machine),
        observe: bool,
        on_cycle: &mut impl FnMut(CycleView<'_>) -> Result<(), Violation>,
    ) -> Result<(), Violation> {
        let start = self.cycle;
        for th in &mut self.threads {
            th.limit = limit;
            th.issued = 0;
            th.ready_cycle = start.saturating_add(th.launch_delay);
        }
        let r = self.cycles(retired, observe, on_cycle);
        recant_meter::charge(recant_meter::Unit::Core, self.cycle - start);
        r
    }

    fn cycles(
        &mut self,
        retired: &mut impl FnMut(usize, &Machine),
        observe: bool,
        on_cycle: &mut impl FnMut(CycleView<'_>) -> Result<(), Violation>,
    ) -> Result<(), Violation> {
        let dual = self.pairing.is_some();
        loop {
            let mut busy = self.fetch.is_some() || self.stages.iter().any(Option::is_some);
            if dual {
                busy = busy || self.lane2.iter().any(Option::is_some);
            }
            if !busy && !self.threads.iter().any(Thread::runnable) {
                return Ok(());
            }
            self.step(retired, observe, on_cycle)?;
        }
    }

    /// One clock cycle.
    pub(crate) fn step(
        &mut self,
        retired: &mut impl FnMut(usize, &Machine),
        observe: bool,
        on_cycle: &mut impl FnMut(CycleView<'_>) -> Result<(), Violation>,
    ) -> Result<(), Violation> {
        let dual = self.pairing.is_some();
        self.cycle += 1;
        self.events.cycles += 1;
        self.stages.rotate_right(1);
        self.stages[0] = None;
        if dual {
            self.lane2.rotate_right(1);
            self.lane2[0] = None;
        }
        let incoming = self.fetch.take();
        let candidate = if dual { self.fetch2.take() } else { None };
        let fetches_before = self.events.fetches;
        let decodes_before = self.events.decodes;
        let id_reads_before = self.events.id_reads;
        let mem_ticks_before = self.events.mem_ticks;
        let wb_uncomputes_before = self.events.wb_uncomputes;
        let retired_before = self.events.retired;
        let writes_before = self.events.rf_writes;

        self.fetch_stage()?;
        if let Some(f) = incoming {
            self.decode_stage(f, candidate)?;
        }
        let ex = self.timing.ex as usize;
        for k in 0..ex {
            if let Some(u) = &mut self.stages[1 + k] {
                let c = Class::of(u.ctrl).index();
                self.events.ex_subcycles[c] += 1;
                if k + 1 == ex {
                    execute(u);
                    self.events.passes[c] += 1;
                }
            }
            if dual && let Some(u) = &mut self.lane2[1 + k] {
                let c = Class::of(u.ctrl).index();
                self.events.ex_subcycles[c] += 1;
                if k + 1 == ex {
                    execute(u);
                    self.events.passes[c] += 1;
                }
            }
        }
        self.mem_stage(1 + ex, false)?;
        if dual {
            self.mem_stage(1 + ex, true)?;
        }
        let last = self.stages.len() - 1;
        let second = if dual { self.lane2[last].take() } else { None };
        let mut wb_burns = 0;
        let first = self.stages[last].take();
        if let Some(u) = first {
            wb_burns += u8::from(matches!(u.ctrl, Instr::Burn { .. }));
            self.writeback(u, retired, second.as_ref())?;
        }
        if let Some(u) = second {
            wb_burns += u8::from(matches!(u.ctrl, Instr::Burn { .. }));
            self.writeback(u, retired, None)?;
        }
        let live = (0..self.timing.threads).map(|t| {
            self.threads
                .get(t)
                .is_some_and(|t| t.runnable() || t.in_flight > 0)
        });
        let live_count = live.clone().filter(|l| *l).count();
        self.events.live_contexts += live_count as u64;
        let released = live.zip(&self.released).map(|(l, r)| *r && !l);
        self.events.count_released_iter(released);
        let mut occupied = self.stages.iter().filter(|s| s.is_some()).count();
        occupied += usize::from(self.fetch.is_some());
        if dual {
            occupied += self.lane2.iter().filter(|s| s.is_some()).count();
        }
        self.events.occupied += occupied as u64;

        if observe {
            let ex_ops = ExOps::from_lanes(ex, &self.stages, &self.lane2, dual);
            let snap = CycleSnap {
                cycle: self.cycle,
                if_fetches: (self.events.fetches - fetches_before) as u8,
                id_ops: [
                    self.stages[0].as_ref().map(|u| Class::of(u.ctrl)),
                    if dual {
                        self.lane2[0].as_ref().map(|u| Class::of(u.ctrl))
                    } else {
                        None
                    },
                ],
                id_decodes: (self.events.decodes - decodes_before) as u8,
                id_reads: (self.events.id_reads - id_reads_before) as u8,
                ex_ops,
                mem_ticks: (self.events.mem_ticks - mem_ticks_before) as u8,
                wb_ops: (self.events.retired - retired_before) as u8,
                wb_writes: (self.events.rf_writes - writes_before) as u8,
                wb_burns,
                wb_uncomputes: (self.events.wb_uncomputes - wb_uncomputes_before) as u8,
                live_contexts: live_count,
            };
            let decoded_two = self.events.decodes - decodes_before == 2;
            on_cycle(CycleView {
                core: self,
                snap: &snap,
                decoded: [incoming, candidate.filter(|_| decoded_two)],
                wb: [first.as_ref(), second.as_ref()],
                pair_blocked: candidate.is_some() && !decoded_two && self.stages[0].is_some(),
            })?;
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
