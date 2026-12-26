//! The array as a reversible machine: its state, one forward cycle, one
//! backward cycle, and the timing check (spec/engine/README.md,
//! "Interconnect" and "Reversibility").
//!
//! A cycle runs every PE's operation of the current slot. It checks all of
//! them against the state before the cycle, then applies them, so a cycle
//! that faults changes nothing. Within a cycle the operations touch
//! disjoint state (each PE its own registers; a link latch at most once,
//! else [`FaultKind::Conflict`]), so their order does not matter and the
//! backward cycle applies the inverses of the same operations.

use std::collections::VecDeque;

use crate::alu::{self, Regs};
use crate::config::{Config, ConfigError};
use crate::counters::{Activity, Counters};
use crate::image::image_len;
use crate::op::{Dir, NREGS, Op, Reg};
use crate::timing::{HOP_TICKS, PORT_TICKS, latency, tick};

/// The reversible state: registers, link latches, port FIFOs, cycle.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct State {
    /// One register file per PE.
    pub regs: Vec<Regs>,
    /// Outgoing link latch of each PE toward each direction (indexed by
    /// [`Dir::bits`]); `Some` when full. Latches toward ports stay `None`.
    pub latches: Vec<[Option<u32>; 4]>,
    /// Per edge port: words the controller has pushed and the array has
    /// not yet received, oldest first.
    pub inputs: Vec<VecDeque<u32>>,
    /// Per edge port: words the array has sent, oldest first.
    pub outputs: Vec<Vec<u32>>,
    /// Cycles run since the start of the configuration.
    pub cycle: u64,
}

/// Why a cycle stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FaultKind {
    /// An operand (register or latch) is read before its value is valid.
    Hazard,
    /// `SEND` into a full latch, or `UNRECV` into one.
    LatchFull,
    /// `RECV` or `UNSEND` from an empty latch or port FIFO.
    LatchEmpty,
    /// The register `RECV` or `UNSEND` writes is not 0.
    NotZero,
    /// Two operations touch the same latch in one cycle.
    Conflict,
}

impl FaultKind {
    /// The code the controller's `FAULT` register reports (0 = none).
    pub fn code(self) -> u32 {
        self as u32 + 1
    }
}

/// A stopped cycle: where and why.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fault {
    /// The cycle that stopped.
    pub cycle: u64,
    /// The PE whose operation stopped it.
    pub pe: usize,
    /// Why.
    pub kind: FaultKind,
}

/// Where a move operation goes.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Site {
    /// The outgoing latch of (PE, direction).
    Latch(usize, Dir),
    /// An edge port.
    Port(usize),
}

/// The array: configuration, state, timing bookkeeping and counters.
#[derive(Clone, Debug)]
pub struct Array {
    cfg: Config,
    pass_cycles: u64,
    total_cycles: u64,
    seg_ends: Vec<u64>,
    state: State,
    full_latch_count: u64,
    /// Tick at which each register's value is valid (model bookkeeping,
    /// not part of the reversible state).
    reg_ready: Vec<[u64; NREGS]>,
    /// Tick at which each latch's word is valid.
    latch_ready: Vec<[u64; 4]>,
    /// Per forward cycle, the timing entries it overwrote, so a backward
    /// cycle restores the bookkeeping too: (PE, register or `NREGS` +
    /// latch direction, old tick).
    ready_log: Vec<(usize, usize, u64)>,
    ready_marks: Vec<usize>,
    used: Vec<[bool; 4]>,
    used_dirty: bool,
    counters: Counters,
}

impl Array {
    /// The array loaded with `cfg`, at cycle 0, with empty port FIFOs.
    pub fn new(cfg: Config) -> Result<Array, ConfigError> {
        cfg.check()?;
        let n = cfg.topo.pes();
        let mut state = State {
            regs: vec![[0; NREGS]; n],
            latches: vec![[None; 4]; n],
            inputs: vec![VecDeque::new(); cfg.topo.ports()],
            outputs: vec![Vec::new(); cfg.topo.ports()],
            cycle: 0,
        };
        for &(pe, r, v) in cfg.live.iter().chain(&cfg.consts) {
            state.regs[pe][r.index()] = v;
        }
        for &(pe, dir, v) in &cfg.tokens {
            state.latches[pe][dir.bits() as usize] = Some(v);
        }
        let full_latch_count = cfg.tokens.len() as u64;
        let mut pass_cycles = 0u64;
        let mut seg_ends = Vec::with_capacity(cfg.segments.len());
        for s in &cfg.segments {
            pass_cycles += u64::from(s.repeat) * s.slots.len() as u64;
            seg_ends.push(pass_cycles);
        }
        let total_cycles = u64::from(cfg.repeat).saturating_mul(pass_cycles);
        let config_words = image_len(&cfg);
        Ok(Array {
            pass_cycles,
            total_cycles,
            seg_ends,
            full_latch_count,
            reg_ready: vec![[0; NREGS]; n],
            latch_ready: vec![[0; 4]; n],
            ready_log: Vec::new(),
            ready_marks: Vec::new(),
            used: vec![[false; 4]; n],
            used_dirty: false,
            counters: Counters {
                forward: Activity::new(n),
                backward: Activity::new(n),
                config_words,
                ..Counters::default()
            },
            cfg,
            state,
        })
    }

    /// The configuration.
    pub fn config(&self) -> &Config {
        &self.cfg
    }

    /// The reversible state.
    pub fn state(&self) -> &State {
        &self.state
    }

    /// Stage or collect one word at a port exclusively bound to a GALS
    /// channel. The bridge empties the bound side even on a cycle fault.
    pub(crate) fn port_fifos(&mut self, port: usize) -> (&mut VecDeque<u32>, &mut Vec<u32>) {
        (&mut self.state.inputs[port], &mut self.state.outputs[port])
    }

    /// The counters.
    pub fn counters(&self) -> &Counters {
        &self.counters
    }

    /// Push words onto edge port `port`'s input FIFO (the controller side).
    pub fn push(&mut self, port: usize, words: &[u32]) {
        self.state.inputs[port].extend(words);
    }

    /// Remove and return edge port `port`'s output FIFO (the controller
    /// side). This erases information: a backward run cannot pass it.
    pub fn drain(&mut self, port: usize) -> Vec<u32> {
        std::mem::take(&mut self.state.outputs[port])
    }

    /// Remove and return port `port`'s oldest output word; panics if
    /// there is none.
    pub fn drain_one(&mut self, port: usize) -> u32 {
        self.state.outputs[port].remove(0)
    }

    /// Whether every cycle of the configuration has run.
    pub fn done(&self) -> bool {
        self.state.cycle >= self.total_cycles
    }

    fn slot_index(&self, cycle: u64) -> Option<(usize, usize)> {
        if self.pass_cycles == 0 || cycle >= self.total_cycles {
            return None;
        }
        let left = if self.cfg.repeat == 1 {
            cycle
        } else {
            cycle % self.pass_cycles
        };
        let seg_idx = self.seg_ends.partition_point(|&end| end <= left);
        let start = if seg_idx == 0 {
            0
        } else {
            self.seg_ends[seg_idx - 1]
        };
        let len = self.cfg.segments[seg_idx].slots.len() as u64;
        Some((seg_idx, ((left - start) % len) as usize))
    }

    fn site_out(&self, pe: usize, dir: Dir) -> Site {
        match self.cfg.topo.port(pe, dir) {
            Some(p) => Site::Port(p),
            None => Site::Latch(pe, dir),
        }
    }

    fn site_in(&self, pe: usize, dir: Dir) -> Site {
        match self.cfg.topo.neighbour(pe, dir) {
            Some(q) => Site::Latch(q, dir.opposite()),
            None => Site::Port(self.cfg.topo.port(pe, dir).expect("edge port")),
        }
    }

    fn latch(&self, site: Site) -> Option<u32> {
        match site {
            Site::Latch(p, d) => self.state.latches[p][d.bits() as usize],
            Site::Port(_) => None,
        }
    }

    /// Check `op` of `pe` against the state; `now` is the cycle's first
    /// tick, or `None` for a backward cycle (no timing check).
    fn check(&mut self, pe: usize, op: Op, now: Option<u64>) -> Result<(), FaultKind> {
        let regs = &self.state.regs[pe];
        if let Some(now) = now
            && op
                .read_regs()
                .into_iter()
                .flatten()
                .any(|r| self.reg_ready[pe][r.index()] > now)
        {
            return Err(FaultKind::Hazard);
        }
        let site = match op {
            Op::Send { dir, .. } | Op::Unsend { dir, .. } => self.site_out(pe, dir),
            Op::Recv { dir, .. } | Op::Unrecv { dir, .. } => self.site_in(pe, dir),
            _ => return Ok(()),
        };
        if let Site::Latch(p, d) = site {
            self.used_dirty = true;
            if std::mem::replace(&mut self.used[p][d.bits() as usize], true) {
                return Err(FaultKind::Conflict);
            }
        }
        let zero = |r: Reg| {
            if alu::get(regs, r) == 0 {
                Ok(())
            } else {
                Err(FaultKind::NotZero)
            }
        };
        let full = |site: Site| match site {
            Site::Latch(..) => self.latch(site).is_some(),
            Site::Port(p) => match op {
                Op::Recv { .. } => !self.state.inputs[p].is_empty(),
                _ => !self.state.outputs[p].is_empty(),
            },
        };
        match op {
            Op::Send { .. } | Op::Unrecv { .. } => {
                if matches!(site, Site::Latch(..)) && full(site) {
                    return Err(FaultKind::LatchFull);
                }
                Ok(())
            }
            Op::Recv { d, .. } | Op::Unsend { s: d, .. } => {
                if !full(site) {
                    return Err(FaultKind::LatchEmpty);
                }
                if let (Some(now), Site::Latch(p, dir)) = (now, site)
                    && self.latch_ready[p][dir.bits() as usize] > now
                {
                    return Err(FaultKind::Hazard);
                }
                zero(d)
            }
            _ => Ok(()),
        }
    }

    /// Apply a checked operation.
    fn apply(&mut self, pe: usize, op: Op, now: u64) {
        let lat = latency(op.class());
        match op {
            Op::Send { dir, s } => {
                let v = std::mem::take(&mut self.state.regs[pe][s.index()]);
                match self.site_out(pe, dir) {
                    Site::Latch(p, d) => {
                        self.state.latches[p][d.bits() as usize] = Some(v);
                        self.latch_ready[p][d.bits() as usize] = now + lat + HOP_TICKS;
                        self.full_latch_count += 1;
                    }
                    Site::Port(port) => self.state.outputs[port].push(v),
                }
            }
            Op::Unsend { dir, s } => {
                let v = match self.site_out(pe, dir) {
                    Site::Latch(p, d) => {
                        self.full_latch_count -= 1;
                        self.state.latches[p][d.bits() as usize].take()
                    }
                    Site::Port(port) => self.state.outputs[port].pop(),
                };
                self.state.regs[pe][s.index()] = v.expect("checked");
            }
            Op::Recv { d, dir } => {
                let site = self.site_in(pe, dir);
                let v = match site {
                    Site::Latch(p, l) => {
                        self.full_latch_count -= 1;
                        self.state.latches[p][l.bits() as usize].take()
                    }
                    Site::Port(port) => self.state.inputs[port].pop_front(),
                };
                self.state.regs[pe][d.index()] = v.expect("checked");
                let extra = if matches!(site, Site::Port(_)) {
                    PORT_TICKS
                } else {
                    0
                };
                self.reg_ready[pe][d.index()] = now + lat + extra;
            }
            Op::Unrecv { d, dir } => {
                let v = std::mem::take(&mut self.state.regs[pe][d.index()]);
                match self.site_in(pe, dir) {
                    Site::Latch(p, l) => {
                        self.state.latches[p][l.bits() as usize] = Some(v);
                        self.latch_ready[p][l.bits() as usize] = now + lat;
                        self.full_latch_count += 1;
                    }
                    Site::Port(port) => self.state.inputs[port].push_front(v),
                }
            }
            local => {
                alu::apply(local, &mut self.state.regs[pe]);
                for r in local.write_regs().into_iter().flatten() {
                    self.reg_ready[pe][r.index()] = now + lat;
                }
            }
        }
    }

    /// Run one forward cycle. `Ok(false)` if the configuration is done.
    pub fn step(&mut self) -> Result<bool, Fault> {
        let cycle = self.state.cycle;
        let Some((seg_idx, slot_idx)) = self.slot_index(cycle) else {
            return Ok(false);
        };
        let len = self.cfg.segments[seg_idx].slots[slot_idx].len();
        let now = tick(cycle);
        if self.used_dirty {
            self.used.fill([false; 4]);
            self.used_dirty = false;
        }
        for pe in 0..len {
            let op = self.cfg.segments[seg_idx].slots[slot_idx][pe];
            if op == Op::Nop {
                continue;
            }
            self.check(pe, op, Some(now))
                .map_err(|kind| Fault { cycle, pe, kind })?;
        }
        self.ready_marks.push(self.ready_log.len());
        for pe in 0..len {
            let op = self.cfg.segments[seg_idx].slots[slot_idx][pe];
            if op == Op::Nop {
                continue;
            }
            for r in op.write_regs().into_iter().flatten() {
                self.ready_log
                    .push((pe, r.index(), self.reg_ready[pe][r.index()]));
            }
            let site = match op {
                Op::Send { dir, .. } | Op::Unsend { dir, .. } => Some(self.site_out(pe, dir)),
                Op::Recv { dir, .. } | Op::Unrecv { dir, .. } => Some(self.site_in(pe, dir)),
                _ => None,
            };
            if let Some(Site::Latch(p, d)) = site {
                let l = d.bits() as usize;
                self.ready_log.push((p, NREGS + l, self.latch_ready[p][l]));
            }
            self.apply(pe, op, now);
            self.counters.forward.count(&self.cfg.topo, pe, op);
        }
        self.state.cycle += 1;
        self.counters.cycles += 1;
        self.counters.forward.latch_word_cycles += self.full_latch_count;
        Ok(true)
    }

    /// Undo the last cycle: apply the inverse of each of its operations.
    /// `Ok(false)` at cycle 0.
    pub fn step_back(&mut self) -> Result<bool, Fault> {
        let Some(cycle) = self.state.cycle.checked_sub(1) else {
            return Ok(false);
        };
        let (seg_idx, slot_idx) = self.slot_index(cycle).expect("a cycle that ran");
        let len = self.cfg.segments[seg_idx].slots[slot_idx].len();
        if self.used_dirty {
            self.used.fill([false; 4]);
            self.used_dirty = false;
        }
        for pe in 0..len {
            let op = self.cfg.segments[seg_idx].slots[slot_idx][pe];
            if op == Op::Nop {
                continue;
            }
            self.check(pe, op.inverse(), None)
                .map_err(|kind| Fault { cycle, pe, kind })?;
        }
        self.counters.backward.latch_word_cycles += self.full_latch_count;
        let now = tick(cycle);
        for pe in 0..len {
            let op = self.cfg.segments[seg_idx].slots[slot_idx][pe];
            if op == Op::Nop {
                continue;
            }
            self.apply(pe, op.inverse(), now);
            self.counters.backward.count(&self.cfg.topo, pe, op);
        }
        let mark = self.ready_marks.pop().unwrap_or(self.ready_log.len());
        for (pe, i, t) in self.ready_log.drain(mark..).rev() {
            if i < NREGS {
                self.reg_ready[pe][i] = t;
            } else {
                self.latch_ready[pe][i - NREGS] = t;
            }
        }
        self.state.cycle = cycle;
        self.counters.backward_cycles += 1;
        Ok(true)
    }
}
