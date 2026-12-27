use std::ops::Range;

use recant_emu::encoding::encode;
use recant_emu::isa::Instr;
use recant_emu::machine::{Dir, Machine, Trap};
use recant_emu::step::{bstep, fstep};
use recant_emu::trace::step_pc;

use crate::events::Events;
use crate::lockstep::Reference;
use crate::pipeline::{Core, CycleSnap, CycleView, UnFetch};
use crate::timing::Timing;
use crate::trace::drained;

use super::{CoreIslandSpec, IslandOp, SpatialError};

/// One continuously clocked barrel. Counters and samples describe this leg only.
/// The instruction image, emulator and recovery account persist across reversal.
#[derive(Debug)]
pub struct IslandRun {
    pub(super) core: Core,
    reference: Reference,
    segments: Vec<Range<u32>>,
    start: u64,
    samples: Vec<CycleSnap>,
    pub(crate) transfers: Vec<(u64, u32, bool)>,
    waits: u64,
}

impl IslandRun {
    pub(super) fn new(spec: &CoreIslandSpec) -> Result<Self, SpatialError> {
        let mut words = Vec::new();
        let mut segments = Vec::new();
        for op in &spec.program {
            let start = words.len() as u32;
            if let IslandOp::RunPipeline { instructions } = op {
                words.extend(instructions.iter().copied().map(encode));
                if instructions.last() != Some(&Instr::Halt) {
                    words.push(encode(Instr::Halt));
                }
            }
            segments.push(start..words.len() as u32);
        }
        let mut m = Machine::new(words, 32, 0);
        m.regs.copy_from_slice(&spec.initial_regs);
        m.mem.clone_from(&spec.initial_mem);
        let mut core = Core::new(Timing::at(10e6)?, UnFetch::Carried, vec![m]);
        if spec.dual_issue {
            core = core.with_dual_issue();
        }
        Ok(Self {
            reference: Reference::new(&core)?,
            core,
            segments,
            start: 0,
            samples: Vec::new(),
            transfers: Vec::new(),
            waits: 0,
        })
    }

    /// Complete architectural state, including the fenced program image.
    pub fn machine(&self) -> &Machine {
        &self.core.threads[0].m
    }

    /// Actual cycle counts, including clocked waits and bridge actions.
    pub fn events(&self) -> &Events {
        &self.core.events
    }

    /// Real stage observations, in wall-clock order.
    pub fn samples(&self) -> &[CycleSnap] {
        &self.samples
    }

    /// Slots used by host transfers.
    pub fn transfers(&self) -> u64 {
        self.transfers.len() as u64
    }

    /// Token and credit stalls, excluding trailing idle clocks.
    pub fn waits(&self) -> u64 {
        self.waits
    }

    /// Both lanes, pending writes, the MEM port and stop state are clear.
    pub fn is_drained(&self) -> bool {
        drained(&self.core).is_ok() && self.core.threads[0].stop.is_none()
    }

    pub(super) fn reverse(&self) -> Result<Self, SpatialError> {
        let mut core = self.core.clone();
        let mut reference = self.reference.clone();
        reference.reverse(&mut core)?;
        core.events = Events::default();
        Ok(Self {
            start: core.cycle,
            core,
            reference,
            segments: self.segments.clone(),
            samples: Vec::new(),
            transfers: Vec::new(),
            waits: 0,
        })
    }

    pub(super) fn idle(&mut self, cycles: u64) -> Result<(), SpatialError> {
        self.reference
            .idle(&mut self.core, cycles, |s| self.samples.push(s.clone()))?;
        Ok(())
    }

    pub(super) fn transfer(
        &mut self,
        ready: u64,
        channel: u32,
        launch: bool,
    ) -> Result<u64, SpatialError> {
        let wait = ready.saturating_sub(self.events().cycles);
        self.waits += wait;
        self.idle(wait + 1)?;
        self.transfers.push((self.events().cycles, channel, launch));
        Ok(self.events().cycles)
    }

    /// Bridge actions and HALT skips update both checked states only at a drain.
    fn host(&mut self, update: impl Fn(&mut Machine)) -> Result<(), SpatialError> {
        drained(&self.core)?;
        let model = &mut self.core.threads[0].m;
        let emu = self.reference.host_machine(0);
        update(model);
        update(emu);
        if model != emu {
            return Err(SpatialError::Model("host machine mismatch".into()));
        }
        Ok(())
    }

    pub(super) fn write(&mut self, reg: usize, word: u32) -> Result<(), SpatialError> {
        self.host(|m| m.regs[reg] = word)
    }

    /// The host skips exactly one HALT fence after a forward segment and
    /// undoes that skip before its inverse. PC and BR are never reinitialized.
    pub(super) fn segment(
        &mut self,
        id: u32,
        index: usize,
        limit: u64,
    ) -> Result<(), SpatialError> {
        let range = self.segments[index].clone();
        let dir = self.machine().dir;
        let back = dir == Dir::Backward;
        let (entry, exit, stop) = if back {
            let stop = if range.start == 0 {
                Trap::TPc
            } else {
                Trap::THalt
            };
            (range.end, range.start, stop)
        } else {
            (range.start, range.end - 1, Trap::THalt)
        };
        if self.machine().pc != entry || self.machine().br != 0 {
            return Err(SpatialError::InvalidSegment(id));
        }
        if back {
            self.host(|m| m.pc -= 1)?;
        }
        let mut witness = Witness::new(self.machine());
        let mut error = None;
        let before = self.events().retired;
        let stats =
            self.reference
                .run_leg(&mut self.core, limit, usize::from(back), |view, _| {
                    self.samples.push(view.snap.clone());
                    if error.is_none() {
                        error = witness.check(id, &range, view).err();
                    }
                })?;
        if let Some(e) = error {
            return Err(e);
        }
        drained(&self.core)?;
        let leg = stats.threads[0];
        if let Some(t) = leg.trap
            && t != stop
        {
            return Err(SpatialError::Trap(id, t));
        }
        if self.machine().pc != exit
            || self.machine().br != 0
            || leg.retired != self.events().retired - before
            || leg.retired != witness.steps
        {
            return Err(SpatialError::InvalidSegment(id));
        }
        self.core.set_dir(0, dir).map_err(|v| v.to_string())?;
        if !back {
            self.host(|m| m.pc += 1)?;
        }
        Ok(())
    }

    pub(super) fn finish(&mut self, spec: &CoreIslandSpec, back: bool) -> Result<(), SpatialError> {
        if !self.is_drained()
            || self.core.cycle - self.start != self.samples.len() as u64
            || self.events().cycles != self.samples.len() as u64
            || self.core.threads[0].m != *self.reference.host_machine(0)
        {
            return Err(SpatialError::Restoration(spec.id));
        }
        if back {
            self.reference.reverse(&mut self.core)?;
            let initial = Self::new(spec)?;
            if !self.core.same_pipeline(&initial.core)
                || self.machine() != initial.machine()
                || self.core.threads[0].m != *self.reference.host_machine(0)
            {
                return Err(SpatialError::Restoration(spec.id));
            }
        }
        Ok(())
    }
}

/// The retirement reference checks each lane in isolation. This second
/// observer checks intermediate cycles too. With one context in a five-slot
/// barrel at most one bundle has decoded but not retired. Its PC and BR
/// become visible in ID, bank writes in MEM, registers and flags in WB.
struct Witness {
    issued: Machine,
    visible: Machine,
    steps: u64,
}

impl Witness {
    fn new(m: &Machine) -> Self {
        Self {
            issued: m.clone(),
            visible: m.clone(),
            steps: 0,
        }
    }

    fn check(
        &mut self,
        id: u32,
        range: &Range<u32>,
        view: CycleView<'_>,
    ) -> Result<(), SpatialError> {
        let s = view.snap;
        for (lane, _) in s.id_ops.iter().enumerate().filter(|(_, op)| op.is_some()) {
            let pc = step_pc(&self.issued);
            if !range.contains(&pc) || view.decoded[lane].map(|f| f.pc) != Some(pc) {
                return Err(SpatialError::InvalidSegment(id));
            }
            let step = if self.issued.dir == Dir::Forward {
                fstep
            } else {
                bstep
            };
            recant_meter::charge(recant_meter::Unit::Emu, 1);
            step(&mut self.issued).map_err(|t| SpatialError::Trap(id, t))?;
            self.steps += 1;
            self.visible.pc = self.issued.pc;
            self.visible.br = self.issued.br;
        }
        if s.mem_ticks != 0 {
            self.visible.mem.clone_from(&self.issued.mem);
        }
        if s.wb_ops != 0 {
            self.visible.regs.clone_from(&self.issued.regs);
            self.visible.park.clone_from(&self.issued.park);
        }
        if self.visible != view.core.threads[0].m {
            return Err(SpatialError::Model(format!(
                "island {id} cycle {} differs from emulator",
                s.cycle
            )));
        }
        Ok(())
    }
}
