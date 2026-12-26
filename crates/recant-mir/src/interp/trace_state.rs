use super::trace::{TraceDelta, TraceEvent, TraceFrame, TraceReport, TraceSite};
use super::{Act, Cell, Effects, Ran, Site, State, StopAt};
use crate::{
    invert::Oriented,
    ir::{Dir, Link, Value},
    wf::Checked,
};
use std::collections::HashMap;

pub(super) trait Observer {
    fn stack(&mut self, _stack: &[Act<'_, '_>]) {}
    fn depth(&mut self, _depth: usize) {}
    fn before(&mut self, _act: &Act<'_, '_>, _ran: Ran<'_>, _site: Site, _step: u64) {}
    fn memory(&mut self, _op: crate::ir::MemOp, _addr: u32) {}
    fn after(&mut self, _act: &Act<'_, '_>, _effects: &Effects<'_>) {}
    fn stopped(&mut self, _stack: &[Act<'_, '_>], _at: StopAt) {}
}

impl Observer for () {}

pub(super) struct TraceCollector<'a> {
    names: &'a [String],
    maps: Vec<HashMap<Value, usize>>,
    state: State,
    initial_state: State,
    frames: Vec<Vec<TraceFrame>>,
    active: Vec<TraceFrame>,
    events: Vec<TraceEvent>,
    max_events: usize,
    steps: u64,
    depth: usize,
    backtrace: Vec<TraceFrame>,
}

impl<'a> TraceCollector<'a> {
    pub(super) fn new(c: &'a Checked, state: State, max_events: usize) -> Self {
        Self {
            names: &c.module.vars,
            maps: std::iter::once(&c.module.main)
                .chain(&c.module.procs)
                .map(super::before::variables)
                .collect(),
            initial_state: state.clone(),
            frames: Vec::new(),
            active: Vec::new(),
            state,
            events: Vec::new(),
            max_events,
            steps: 0,
            depth: 0,
            backtrace: Vec::new(),
        }
    }

    fn keep_frames(&mut self) {
        if self.steps <= self.max_events as u64 {
            let cursor = self.steps as usize;
            if self.frames.len() == cursor {
                self.frames.push(self.active.clone());
            } else if let Some(frames) = self.frames.get_mut(cursor) {
                frames.clone_from(&self.active);
            }
        }
    }

    fn current(&mut self, act: &Act<'_, '_>, site: Site) {
        if let Some(frame) = self.active.last_mut() {
            frame.site = TraceSite::new(act.proc, site);
        }
        self.keep_frames();
    }

    fn cells(&self, act: &Act<'_, '_>) -> Vec<Cell> {
        let mut cells = self.state.vars.clone();
        let map = &self.maps[act.proc.map_or(0, |p| p + 1)];
        act.for_each_live(|v, cell| {
            if let Some(k) = map.get(&v)
                && let Some(slot) = cells.get_mut(*k)
            {
                *slot = cell;
            }
        });
        cells
    }

    pub(super) fn finish(
        mut self,
        c: &Checked,
        dir: Dir,
        result: Result<State, StopAt>,
    ) -> TraceReport {
        let stop_site = result
            .as_ref()
            .err()
            .map(|at| TraceSite::new(at.proc, at.site));
        if let Some(site) = stop_site
            && self.backtrace.is_empty()
        {
            self.backtrace.push(TraceFrame {
                proc: c.module.main.name.clone(),
                dir,
                depth: 0,
                site,
            });
        }
        if result.is_err() {
            self.active.clone_from(&self.backtrace);
            self.keep_frames();
        } else if self.steps <= self.max_events as u64 {
            self.active.clear();
            self.keep_frames();
        }
        TraceReport {
            initial_state: self.initial_state,
            frames: self.frames,
            store_at_stop: result.is_err().then_some(self.state),
            result: result.map_err(|at| at.stop),
            steps: self.steps,
            truncated: self.steps > self.events.len() as u64,
            events: self.events,
            stop_site,
            backtrace: self.backtrace,
        }
    }
}

impl Observer for TraceCollector<'_> {
    fn stack(&mut self, stack: &[Act<'_, '_>]) {
        if self.steps > self.max_events as u64 {
            return;
        }
        self.active = stack
            .iter()
            .enumerate()
            .map(|(depth, act)| TraceFrame {
                proc: act.p.name.clone(),
                dir: act.dir,
                depth,
                site: TraceSite::new(
                    act.proc,
                    if depth + 1 == stack.len() {
                        super::bounded::next_site(act)
                    } else {
                        act.last_instr()
                    },
                ),
            })
            .collect();
        self.keep_frames();
    }

    fn depth(&mut self, depth: usize) {
        self.depth = depth;
    }

    fn before(&mut self, act: &Act<'_, '_>, ran: Ran<'_>, site: Site, step: u64) {
        self.current(act, site);
        self.steps = step;
        self.keep_frames();
        self.state.vars = self.cells(act);
        if self.events.len() < self.max_events {
            let op = match ran {
                Ran::Instr(Oriented::Update { op, .. }) => format!("update {op:?}"),
                Ran::Instr(Oriented::Swap { .. }) => "swap".into(),
                Ran::Instr(Oriented::Mem { op, .. }) => format!("mem {op:?}"),
                Ran::Instr(Oriented::Flag { op, .. }) => format!("flag {op:?}"),
                Ran::Instr(Oriented::Call { dir, .. }) => match dir {
                    Dir::Forward => "call",
                    Dir::Backward => "uncall",
                }
                .into(),
                Ran::End(Link::Ends(_)) => "return".into(),
                Ran::End(_) => "branch".into(),
            };
            self.events.push(TraceEvent {
                step,
                proc: act.p.name.clone(),
                dir: act.dir,
                depth: self.depth,
                site: TraceSite::new(act.proc, site),
                op,
                deltas: Vec::new(),
            });
        }
    }

    fn after(&mut self, act: &Act<'_, '_>, effects: &Effects<'_>) {
        let vars = self.cells(act);
        if let Some(event) = self.events.last_mut().filter(|e| e.step == self.steps) {
            let mut change = |target, before, after| {
                if before != after {
                    event.deltas.push(TraceDelta {
                        target,
                        before,
                        after,
                    });
                }
            };
            for ((name, before), after) in self.names.iter().zip(&self.state.vars).zip(&vars) {
                change(name.clone(), before.w, after.w);
                let flag = |c: &Cell| c.park.map_or(0, |z| if z { 2 } else { 1 });
                change(format!("park({name})"), flag(before), flag(after));
            }
            for (addr, (&before, &after)) in self.state.mem.iter().zip(&effects.mem).enumerate() {
                change(format!("m[{addr}]"), before, after);
            }
        }
        self.state.vars = vars;
        self.state.mem.clone_from(&effects.mem);
        self.current(act, super::bounded::next_site(act));
    }

    fn stopped(&mut self, stack: &[Act<'_, '_>], at: StopAt) {
        self.backtrace = stack
            .iter()
            .enumerate()
            .map(|(depth, act)| {
                let site = if depth + 1 == stack.len() {
                    at.site
                } else {
                    act.last_instr()
                };
                TraceFrame {
                    proc: act.p.name.clone(),
                    dir: act.dir,
                    depth,
                    site: TraceSite::new(act.proc, site),
                }
            })
            .collect();
    }
}
