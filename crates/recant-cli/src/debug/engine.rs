use super::cmd::index;
use super::cmd_types::{Nav, StepRef};
use super::{cond::Condition, display::DisplayEntry, events, watch};
use crate::run_trace::Locations;
use recant_mir::interp::{State, TraceDelta, TraceFrame, TraceReport, TraceSite};
use std::collections::BTreeMap;

pub(super) enum Place {
    Line(usize),
    Proc(String),
}

pub(super) struct Breakpoint {
    pub place: Place,
    pub cond: Option<Condition>,
    pub enabled: bool,
}

impl Breakpoint {
    pub fn describe(&self) -> String {
        let place = match &self.place {
            Place::Line(n) => format!("line {n}"),
            Place::Proc(p) => format!("procedure {p}"),
        };
        match &self.cond {
            Some(c) => format!("{place} if {}", c.text),
            None => place,
        }
    }
}

pub(super) struct Session {
    pub names: Vec<String>,
    pub declared: usize,
    pub procedures: Vec<String>,
    pub report: TraceReport,
    pub state: State,
    pub cursor: usize,
    pub breaks: BTreeMap<u64, Breakpoint>,
    pub watches: BTreeMap<String, watch::Watch>,
    pub displays: BTreeMap<u64, DisplayEntry>,
    pub next_display: u64,
    pub hit: Option<String>,
    pub marks: BTreeMap<String, usize>,
    pub prev_cursor: Option<usize>,
    next_id: u64,
}

pub(super) fn matches(target: &str, name: &str) -> bool {
    target == name
        || name
            .strip_prefix(target)
            .is_some_and(|s| s.starts_with("__"))
}

fn apply(names: &[String], state: &mut State, delta: &TraceDelta, forward: bool) {
    let value = if forward { delta.after } else { delta.before };
    if let Some(addr) = delta
        .target
        .strip_prefix("m[")
        .and_then(|s| s.strip_suffix(']'))
        .and_then(|s| index(s).ok())
    {
        state.mem[addr] = value;
    } else if let Some(name) = delta
        .target
        .strip_prefix("park(")
        .and_then(|s| s.strip_suffix(')'))
    {
        if let Some(i) = names.iter().position(|n| n == name) {
            state.vars[i].park = match value {
                0 => None,
                1 => Some(false),
                _ => Some(true),
            };
        }
    } else if let Some(i) = names.iter().position(|n| n == &delta.target) {
        state.vars[i].w = value;
    }
}

impl Session {
    pub fn new(
        names: Vec<String>,
        declared: usize,
        procedures: Vec<String>,
        report: TraceReport,
    ) -> Self {
        Self {
            state: report.initial_state.clone(),
            names,
            declared,
            procedures,
            report,
            cursor: 0,
            breaks: BTreeMap::new(),
            watches: BTreeMap::new(),
            displays: BTreeMap::new(),
            next_display: 1,
            hit: None,
            marks: BTreeMap::new(),
            prev_cursor: None,
            next_id: 1,
        }
    }

    pub fn words(&self) -> Vec<u32> {
        self.state
            .vars
            .iter()
            .map(|c| c.w)
            .chain(self.state.mem.iter().copied())
            .collect()
    }

    pub fn frames(&self) -> &[TraceFrame] {
        &self.report.frames[self.cursor]
    }

    pub fn site(&self) -> Option<TraceSite> {
        self.frames().last().map(|f| f.site).or_else(|| {
            self.cursor
                .checked_sub(1)
                .map(|i| self.report.events[i].site)
        })
    }

    pub fn depth(&self) -> usize {
        self.frames().last().map_or(0, |f| f.depth)
    }

    pub fn stopped(&self) -> bool {
        self.cursor == self.report.events.len()
            && !self.report.truncated
            && self.report.result.is_err()
    }

    pub fn phase(&self) -> &'static str {
        if self.stopped() {
            "stopped"
        } else if self.cursor == 0 {
            "entry"
        } else if self.cursor < self.report.events.len() {
            "running"
        } else if self.report.truncated {
            "truncated"
        } else {
            "completed"
        }
    }

    pub fn state_at(&self, step: usize) -> Result<State, String> {
        if step > self.report.events.len() {
            return Err("step is outside the retained trace".into());
        }
        let mut state = self.report.initial_state.clone();
        for e in &self.report.events[..step] {
            for d in &e.deltas {
                apply(&self.names, &mut state, d, true);
            }
        }
        Ok(state)
    }

    fn advance(&mut self, forward: bool, locations: &Locations<'_>, detect: bool) -> bool {
        let i = if forward {
            if self.cursor == self.report.events.len() {
                return false;
            }
            self.cursor
        } else {
            let Some(i) = self.cursor.checked_sub(1) else {
                return false;
            };
            i
        };
        let deltas = &self.report.events[i].deltas;
        if forward {
            for d in deltas {
                apply(&self.names, &mut self.state, d, true);
            }
            self.cursor += 1;
        } else {
            for d in deltas.iter().rev() {
                apply(&self.names, &mut self.state, d, false);
            }
            self.cursor -= 1;
        }
        if detect {
            self.detect(i, forward, locations);
        }
        true
    }

    fn detect(&mut self, i: usize, forward: bool, locations: &Locations<'_>) {
        let e = &self.report.events[i];
        let from = &self.report.frames[if forward { i } else { i + 1 }];
        let to = &self.report.frames[self.cursor];
        let boundary = from.len() != to.len();
        let hit = self.breaks.iter().find(|(_, b)| {
            let at = match &b.place {
                Place::Line(line) => locations
                    .at(e.site)
                    .is_some_and(|p| p.line as usize == *line),
                Place::Proc(name) => {
                    boundary
                        && if forward {
                            to.len() > from.len() && to.last().is_some_and(|f| &f.proc == name)
                        } else {
                            let longer = if to.len() > from.len() { to } else { from };
                            longer.last().is_some_and(|f| &f.proc == name)
                        }
                }
            };
            b.enabled && at && b.cond.as_ref().is_none_or(|c| c.holds(&self.state))
        });
        let mut hits = Vec::new();
        if let Some((id, _)) = hit {
            hits.push(format!("breakpoint {id}"));
        }
        for (name, w) in &self.watches {
            if w.enabled
                && e.deltas
                    .iter()
                    .any(|d| watch::touched(&w.targets, &d.target))
                && w.cond.as_ref().is_none_or(|c| c.holds(&self.state))
            {
                hits.push(format!("watch {}", watch::describe(name, w.cond.as_ref())));
            }
        }
        if !hits.is_empty() {
            self.hit = Some(hits.join(", "));
        }
    }

    pub fn jump(&mut self, dest: usize, locations: &Locations<'_>) -> Result<(), String> {
        if dest > self.report.events.len() {
            return Err("step is outside the retained trace".into());
        }
        let start = self.cursor;
        self.hit = None;
        while self.cursor != dest {
            self.advance(self.cursor < dest, locations, false);
        }
        self.moved_from(start);
        Ok(())
    }

    fn moved_from(&mut self, start: usize) {
        if self.cursor != start {
            self.prev_cursor = Some(start);
        }
    }

    pub fn resolve_step(&self, target: &StepRef) -> Result<usize, String> {
        match target {
            StepRef::Step(n) => Ok(*n),
            StepRef::Mark(name) => self
                .marks
                .get(name)
                .copied()
                .ok_or_else(|| format!("no mark `{name}`")),
            StepRef::Prev => self.prev_cursor.ok_or_else(|| "no previous step".into()),
            StepRef::Now => Ok(self.cursor),
        }
    }

    pub fn navigate(&mut self, nav: Nav, count: u64, locations: &Locations<'_>) {
        let start = self.cursor;
        self.walk(nav, count, locations);
        self.moved_from(start);
    }

    fn walk(&mut self, nav: Nav, count: u64, locations: &Locations<'_>) {
        self.hit = None;
        let forward = matches!(
            nav,
            Nav::Step
                | Nav::Next
                | Nav::Finish
                | Nav::Continue
                | Nav::Burn
                | Nav::Park
                | Nav::Io
                | Nav::Branch
                | Nav::Call
                | Nav::Memory
                | Nav::Swap
                | Nav::Update
                | Nav::Horizon
                | Nav::In
                | Nav::Out
                | Nav::Return
        );
        for _ in 0..count {
            let depth = self.depth();
            loop {
                if !self.advance(forward, locations, true) {
                    return;
                }
                let i = if forward {
                    self.cursor - 1
                } else {
                    self.cursor
                };
                if let Some(mark) = events::mark(nav, &self.report.events[i].op) {
                    self.hit = Some(match self.hit.take() {
                        Some(hit) => format!("{hit}, {mark}"),
                        None => mark.into(),
                    });
                }
                if self.hit.is_some() || (forward && self.stopped()) {
                    return;
                }
                let done = match nav {
                    Nav::Step | Nav::Back => true,
                    Nav::Next | Nav::Rnext => self.depth() <= depth,
                    Nav::Finish | Nav::Rfinish => self.depth() < depth,
                    Nav::Continue
                    | Nav::Rcontinue
                    | Nav::Burn
                    | Nav::Rburn
                    | Nav::Park
                    | Nav::Rpark
                    | Nav::Io
                    | Nav::Rio
                    | Nav::Branch
                    | Nav::Rbranch
                    | Nav::Call
                    | Nav::Rcall
                    | Nav::Memory
                    | Nav::Rmemory
                    | Nav::Swap
                    | Nav::Rswap
                    | Nav::Update
                    | Nav::Rupdate
                    | Nav::Horizon
                    | Nav::Rhorizon
                    | Nav::In
                    | Nav::Rin
                    | Nav::Out
                    | Nav::Rout
                    | Nav::Return
                    | Nav::Rreturn => false,
                };
                if done {
                    break;
                }
            }
        }
    }

    pub fn run_until(&mut self, forward: bool, cond: &Condition, locations: &Locations<'_>) {
        let start = self.cursor;
        self.hit = None;
        let verb = if forward { "until" } else { "runtil" };
        while self.advance(forward, locations, true) {
            self.moved_from(start);
            if cond.holds(&self.state) {
                let mark = format!("{verb} {}", cond.text);
                self.hit = Some(match self.hit.take() {
                    Some(hit) => format!("{hit}, {mark}"),
                    None => mark,
                });
            }
            if self.hit.is_some() || (forward && self.stopped()) {
                return;
            }
        }
    }

    pub fn add_break(
        &mut self,
        value: &str,
        cond: Option<Condition>,
        locations: &Locations<'_>,
        lines: usize,
    ) -> Result<u64, String> {
        let b = if value.bytes().all(|c| c.is_ascii_digit()) {
            let line = index(value)?;
            if line == 0 || line > lines {
                return Err("source line is out of range".into());
            }
            if locations.map.is_none() {
                return Err("source map is unavailable with --opt".into());
            }
            Place::Line(line)
        } else {
            if !self.procedures.iter().any(|p| p == value) {
                return Err(format!("unknown procedure `{value}`"));
            }
            Place::Proc(value.into())
        };
        let id = self.next_id;
        self.next_id = id.checked_add(1).ok_or("breakpoint IDs exhausted")?;
        self.breaks.insert(
            id,
            Breakpoint {
                place: b,
                cond,
                enabled: true,
            },
        );
        Ok(id)
    }
}
