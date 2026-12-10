use std::collections::{BTreeMap, BTreeSet};
use std::convert::Infallible;

use crate::asm::Program;
use crate::asm_operand::Labels;
use crate::code::Code;
use crate::debug_cond::Cond;
use crate::debug_diff::StepSnapshot;
use crate::debug_display::DisplayEntry;
use crate::debug_marks::Mark;
use crate::family::{FAMILIES, Family};
use crate::isa::{Instr, Reg};
use crate::machine::{Dir, Machine, Trap};
use crate::step::{bstep_by, delta, fstep_by};

pub use crate::debug_cmd::{HELP, run_command_string, run_commands};

#[path = "debug_nav.rs"]
mod nav;
#[path = "debug_points.rs"]
mod points;

#[doc = "An addressable machine value that can trigger a watchpoint."]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Watch {
    #[doc = "A register number."]
    Reg(u8),
    #[doc = "A data memory word address."]
    Mem(u32),
    #[doc = "The park flag of a register."]
    Park(u8),
}

impl Watch {
    fn read(self, machine: &Machine) -> Option<u32> {
        match self {
            Self::Reg(reg) => Reg::new(reg.into())
                .filter(|r| r.index() < machine.regs.len())
                .map(|r| machine.reg(r)),
            Self::Mem(addr) => machine.mem.get(addr as usize).copied(),
            Self::Park(reg) => {
                Reg::new(reg.into()).and_then(|r| machine.park.get(r.index()).copied())
            }
        }
    }
}

#[doc = "The old and new values of a changed register, data word, or park flag."]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Change {
    #[doc = "The value's location."]
    pub target: Watch,
    #[doc = "The old value."]
    pub before: u32,
    #[doc = "The new value."]
    pub after: u32,
}

impl Change {
    pub(crate) fn new(target: Watch, before: u32, after: u32) -> Option<Self> {
        (before != after).then_some(Self {
            target,
            before,
            after,
        })
    }
}

#[doc = "One attempted step. A trapping step leaves the machine unchanged."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StepDiff {
    #[doc = "The direction used for this step."]
    pub direction: Dir,
    #[doc = "The PC of the instruction this step fetched or tried to fetch."]
    pub pc: u32,
    #[doc = "The machine PC after the attempt."]
    pub next_pc: u32,
    #[doc = "Disassembly of the fetched word, if there was a word at this PC."]
    pub instruction: Option<String>,
    #[doc = "Changes to registers, park flags and data memory."]
    pub changes: Vec<Change>,
    #[doc = "The old and new BR when it changed."]
    pub br: Option<(u32, u32)>,
    #[doc = "The input word consumed, if any."]
    pub input: Option<u32>,
    #[doc = "The output word committed, if any."]
    pub output: Option<u32>,
    #[doc = "The trap if the step could not complete."]
    pub trap: Option<Trap>,
}

#[doc = "The condition that ended an execution command."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stop {
    #[doc = "The requested number of steps completed."]
    Completed,
    #[doc = "The session's per-command step limit was reached."]
    Limit,
    #[doc = "Reverse continue finished undoing the steps taken from the initial state."]
    Start,
    #[doc = "A step landed at a breakpoint at this machine PC."]
    Breakpoint(u32),
    #[doc = "A step changed watched values. Each pair gives the watch index and change."]
    Watchpoint(Vec<(usize, Change)>),
    #[doc = "Forward, a `BURN` at this PC completed. Backward, the `BURN` at this PC is the horizon: the step trapped with `THorizon` and left the machine unchanged."]
    Burn(u32),
    #[doc = "A `PARK`, `WAKE`, `PARKZ` or `WAKEZ` at this PC completed in the command's direction."]
    Park(u32),
    #[doc = "A branch or jump (`BNZ`, `CBNZ`, `BGTZ`, `CBGTZ`, `BRA`, `CBRA` or `SWAPBR`) at this PC completed in the command's direction."]
    Branch(u32),
    #[doc = "An `EXCH` or `MXOR` at this PC completed in the command's direction."]
    Memory(u32),
    #[doc = "A `SWAP` or `CSWAP` at this PC completed in the command's direction, taken or not."]
    Swap(u32),
    #[doc = "A step landed at this one-shot `until` or `runtil` target PC."]
    Until(u32),
    #[doc = "A step made this one-shot `until` or `runtil` condition hold. The text is the condition's canonical form."]
    UntilCond(String),
    #[doc = "The instruction PC and trap of an unsuccessful step."]
    Trap {
        #[doc = "The attempted instruction's PC."]
        pc: u32,
        #[doc = "The emulator trap."]
        trap: Trap,
    },
}

#[doc = "The outcome of stepping or continuing."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunReport {
    #[doc = "The number of completed steps in this command."]
    pub steps: u64,
    #[doc = "The reason execution stopped."]
    pub stop: Stop,
}

#[doc = "Cumulative counts of the steps a session executed since it started or was reset. Trapping steps do not execute and are not counted."]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Totals {
    #[doc = "Completed forward steps."]
    pub forward: u64,
    #[doc = "Completed backward steps."]
    pub backward: u64,
    ops: [u64; FAMILIES.len()],
}

impl Totals {
    #[doc = "All completed steps in both directions."]
    pub fn executed(&self) -> u64 {
        self.forward + self.backward
    }

    #[doc = "Completed steps whose instruction is in `family`, in both directions."]
    pub fn count(&self, family: Family) -> u64 {
        self.ops[family as usize]
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Goal<'a> {
    Any,
    Burn,
    Park,
    Branch,
    Memory,
    Swap,
    Until(u32),
    Cond(&'a Cond),
}

#[doc = "A reversible debugger over the native PISA-T machine, with an initial snapshot for reset."]
pub struct Session {
    machine: Machine,
    initial: Machine,
    code: Code,
    labels: Labels,
    breaks: BTreeSet<u32>,
    break_conds: BTreeMap<u32, Cond>,
    breaks_off: BTreeSet<u32>,
    watches: Vec<Watch>,
    watch_conds: Vec<Option<Cond>>,
    watches_on: Vec<bool>,
    pub(crate) displays: BTreeMap<u64, DisplayEntry>,
    pub(crate) next_display: u64,
    pub(crate) marks: BTreeMap<String, Mark>,
    pub(crate) previous: Option<Mark>,
    position: i128,
    pub(crate) max_steps: u64,
    pub(crate) initial_max_steps: u64,
    totals: Totals,
}

impl Session {
    #[doc = "Start a session with a limit on step attempts per command. Direction commands use the ISA's forward or backward step and preserve the machine's direction field."]
    pub fn new(machine: Machine, labels: Labels, max_steps: u64) -> Self {
        Self {
            code: Code::new(&machine.prog),
            initial: machine.clone(),
            machine,
            labels,
            breaks: BTreeSet::new(),
            break_conds: BTreeMap::new(),
            breaks_off: BTreeSet::new(),
            watches: Vec::new(),
            watch_conds: Vec::new(),
            watches_on: Vec::new(),
            displays: BTreeMap::new(),
            next_display: 1,
            marks: BTreeMap::new(),
            previous: None,
            position: 0,
            max_steps,
            initial_max_steps: max_steps,
            totals: Totals::default(),
        }
    }

    #[doc = "Start a session from the machine and labels of an assembled program."]
    pub fn from_program(program: Program, max_steps: u64) -> Self {
        Self::new(program.machine, program.labels, max_steps)
    }

    #[doc = "The current machine."]
    pub fn machine(&self) -> &Machine {
        &self.machine
    }

    #[doc = "The machine the session started from, restored by `reset`."]
    pub fn initial(&self) -> &Machine {
        &self.initial
    }

    #[doc = "The net completed steps from the initial state: forward steps add one and backward steps subtract one."]
    pub fn position(&self) -> i128 {
        self.position
    }

    #[doc = "The assembly label map."]
    pub fn labels(&self) -> &Labels {
        &self.labels
    }

    #[doc = "The current breakpoints, sorted by PC."]
    pub fn breaks(&self) -> &BTreeSet<u32> {
        &self.breaks
    }

    #[doc = "The current watchpoints in index order."]
    pub fn watches(&self) -> &[Watch] {
        &self.watches
    }

    #[doc = "The steps executed since the session started or was last reset."]
    pub fn totals(&self) -> &Totals {
        &self.totals
    }

    #[doc = "Restore the initial machine and step position, and clear the step totals. Keep breakpoints, watchpoints and displays and whether each is enabled, and keep marks and the live step limit."]
    pub fn reset(&mut self) {
        self.machine.clone_from(&self.initial);
        self.position = 0;
        self.totals = Totals::default();
    }

    #[doc = "Step forward up to the requested count and report each attempt, including traps. Stop early on a breakpoint, watchpoint, trap, limit or observer error."]
    pub fn step<E>(
        &mut self,
        count: u64,
        each: impl FnMut(StepDiff) -> Result<(), E>,
    ) -> Result<RunReport, E> {
        self.run(Dir::Forward, Some(count), Goal::Any, each)
    }

    #[doc = "Step backward with the same reporting and stop rules as forward stepping."]
    pub fn step_back<E>(
        &mut self,
        count: u64,
        each: impl FnMut(StepDiff) -> Result<(), E>,
    ) -> Result<RunReport, E> {
        self.run(Dir::Backward, Some(count), Goal::Any, each)
    }

    #[doc = "Continue forward to a breakpoint, watchpoint, trap or limit."]
    pub fn cont(&mut self) -> RunReport {
        self.go(Dir::Forward, Goal::Any)
    }

    #[doc = "Continue backward to a breakpoint, watchpoint, trap, limit or return to the initial step position."]
    pub fn rcont(&mut self) -> RunReport {
        self.go(Dir::Backward, Goal::Any)
    }

    #[doc = "Continue forward until a `BURN` completes. A watchpoint or breakpoint hit by the same step wins, as in `cont`."]
    pub fn run_to_burn(&mut self) -> RunReport {
        self.go(Dir::Forward, Goal::Burn)
    }

    #[doc = "Continue backward until the `BURN` horizon, where PISA-T cannot invert the erasure. Stop earlier like `rcont`."]
    pub fn run_to_rburn(&mut self) -> RunReport {
        self.go(Dir::Backward, Goal::Burn)
    }

    #[doc = "Continue forward until a `PARK`, `WAKE`, `PARKZ` or `WAKEZ` completes. A watchpoint or breakpoint hit by the same step wins."]
    pub fn run_to_park(&mut self) -> RunReport {
        self.go(Dir::Forward, Goal::Park)
    }

    #[doc = "Continue backward until a `PARK`, `WAKE`, `PARKZ` or `WAKEZ` is undone. Stop earlier like `rcont`."]
    pub fn run_to_rpark(&mut self) -> RunReport {
        self.go(Dir::Backward, Goal::Park)
    }

    #[doc = "Continue forward until a `BNZ`, `CBNZ`, `BGTZ`, `CBGTZ`, `BRA`, `CBRA` or `SWAPBR` completes, taken or not. A watchpoint or breakpoint hit by the same step wins."]
    pub fn run_to_branch(&mut self) -> RunReport {
        self.go(Dir::Forward, Goal::Branch)
    }

    #[doc = "Continue backward until a `BNZ`, `CBNZ`, `BGTZ`, `CBGTZ`, `BRA`, `CBRA` or `SWAPBR` is undone. Stop earlier like `rcont`."]
    pub fn run_to_rbranch(&mut self) -> RunReport {
        self.go(Dir::Backward, Goal::Branch)
    }

    #[doc = "Continue forward until an `EXCH` or `MXOR` completes. A watchpoint or breakpoint hit by the same step wins."]
    pub fn run_to_memory(&mut self) -> RunReport {
        self.go(Dir::Forward, Goal::Memory)
    }

    #[doc = "Continue backward until an `EXCH` or `MXOR` is undone. Stop earlier like `rcont`."]
    pub fn run_to_rmemory(&mut self) -> RunReport {
        self.go(Dir::Backward, Goal::Memory)
    }

    #[doc = "Continue forward until a `SWAP` or `CSWAP` completes, taken or not. A watchpoint or breakpoint hit by the same step wins."]
    pub fn run_to_swap(&mut self) -> RunReport {
        self.go(Dir::Forward, Goal::Swap)
    }

    #[doc = "Continue backward until a `SWAP` or `CSWAP` is undone. Stop earlier like `rcont`."]
    pub fn run_to_rswap(&mut self) -> RunReport {
        self.go(Dir::Backward, Goal::Swap)
    }

    #[doc = "Continue forward until a step lands at `target`, without a permanent breakpoint. The starting PC does not match."]
    pub fn run_until(&mut self, target: u32) -> RunReport {
        self.go(Dir::Forward, Goal::Until(target))
    }

    #[doc = "Continue backward until a step lands at `target`. Stop earlier like `rcont`."]
    pub fn run_runtil(&mut self, target: u32) -> RunReport {
        self.go(Dir::Backward, Goal::Until(target))
    }

    #[doc = "Continue forward until a step makes `cond` hold. Other stops win on the same step, as in `run_until`."]
    pub fn run_until_cond(&mut self, cond: &Cond) -> RunReport {
        self.go(Dir::Forward, Goal::Cond(cond))
    }

    #[doc = "Continue backward until a step makes `cond` hold. Stop earlier like `rcont`."]
    pub fn run_runtil_cond(&mut self, cond: &Cond) -> RunReport {
        self.go(Dir::Backward, Goal::Cond(cond))
    }

    fn go(&mut self, direction: Dir, goal: Goal) -> RunReport {
        self.run(direction, None, goal, |_| Ok::<_, Infallible>(()))
            .unwrap()
    }

    fn run<E>(
        &mut self,
        direction: Dir,
        count: Option<u64>,
        goal: Goal,
        mut each: impl FnMut(StepDiff) -> Result<(), E>,
    ) -> Result<RunReport, E> {
        let limit = count.unwrap_or(self.max_steps).min(self.max_steps);
        let undo_to_start = direction == Dir::Backward && count.is_none() && self.position > 0;
        let mut watched = Vec::with_capacity(self.watches.len());
        for steps in 0..limit {
            let (pc, instr) = self.fetch(direction);
            let snapshot = count.map(|_| StepSnapshot::new(&self.machine, pc, &self.code));
            if !self.watches.is_empty() {
                watched.clear();
                watched.extend(self.watches.iter().map(|w| w.read(&self.machine)));
            }
            let trap = self.exec(direction, instr);
            if let Some(snapshot) = snapshot {
                each(snapshot.diff(&self.machine, pc, direction, trap))?;
            }
            if let Some(trap) = trap {
                let horizon = goal == Goal::Burn
                    && trap == Trap::THorizon
                    && matches!(instr, Instr::Burn { .. });
                let stop = if horizon {
                    Stop::Burn(pc)
                } else {
                    Stop::Trap { pc, trap }
                };
                return Ok(RunReport { steps, stop });
            }
            let hits: Vec<_> = if self.watches.is_empty() {
                Vec::new()
            } else {
                self.watches
                    .iter()
                    .zip(&watched)
                    .enumerate()
                    .filter(|&(index, _)| {
                        self.watches_on[index]
                            && self.watch_conds[index]
                                .as_ref()
                                .is_none_or(|c| c.holds(&self.machine))
                    })
                    .filter_map(|(index, (&watch, &before))| {
                        let change = Change::new(watch, before?, watch.read(&self.machine)?)?;
                        Some((index, change))
                    })
                    .collect()
            };
            let at = self.machine.pc;
            let stop = if !hits.is_empty() {
                Stop::Watchpoint(hits)
            } else if self.breaks.contains(&at)
                && !self.breaks_off.contains(&at)
                && self.break_cond(at).is_none_or(|c| c.holds(&self.machine))
            {
                Stop::Breakpoint(at)
            } else if let Some(stop) = goal.reached(instr, pc, &self.machine) {
                stop
            } else if undo_to_start && self.position == 0 {
                Stop::Start
            } else {
                continue;
            };
            return Ok(RunReport {
                steps: steps + 1,
                stop,
            });
        }
        Ok(RunReport {
            steps: limit,
            stop: if count == Some(limit) {
                Stop::Completed
            } else {
                Stop::Limit
            },
        })
    }

    fn fetch(&self, direction: Dir) -> (u32, Instr) {
        let pc = match direction {
            Dir::Forward => self.machine.pc,
            Dir::Backward => self.machine.pc.wrapping_sub(delta(self.machine.br)),
        };
        (pc, self.code.at(pc).map_or(Instr::Illegal, |(i, _)| i))
    }

    fn exec(&mut self, direction: Dir, instr: Instr) -> Option<Trap> {
        let trap = match direction {
            Dir::Forward => fstep_by(&mut self.machine, &self.code),
            Dir::Backward => bstep_by(&mut self.machine, &self.code),
        }
        .err();
        if trap.is_none() {
            if direction == Dir::Forward {
                self.position += 1;
                self.totals.forward += 1;
            } else {
                self.position -= 1;
                self.totals.backward += 1;
            }
            self.totals.ops[Family::of(instr) as usize] += 1;
        }
        trap
    }
}

impl Goal<'_> {
    fn reached(self, instr: Instr, pc: u32, machine: &Machine) -> Option<Stop> {
        let at = machine.pc;
        match (self, instr) {
            (Self::Burn, Instr::Burn { .. }) => Some(Stop::Burn(pc)),
            (
                Self::Park,
                Instr::Park { .. } | Instr::Wake { .. } | Instr::Parkz { .. } | Instr::Wakez { .. },
            ) => Some(Stop::Park(pc)),
            (
                Self::Branch,
                Instr::Bnz { .. }
                | Instr::Cbnz { .. }
                | Instr::Bgtz { .. }
                | Instr::Cbgtz { .. }
                | Instr::Bra { .. }
                | Instr::Cbra { .. }
                | Instr::Swapbr { .. },
            ) => Some(Stop::Branch(pc)),
            (Self::Memory, Instr::Exch { .. } | Instr::Mxor { .. }) => Some(Stop::Memory(pc)),
            (Self::Swap, Instr::Swap { .. } | Instr::Cswap { .. }) => Some(Stop::Swap(pc)),
            (Self::Until(target), _) if at == target => Some(Stop::Until(target)),
            (Self::Cond(cond), _) if cond.holds(machine) => Some(Stop::UntilCond(cond.to_string())),
            _ => None,
        }
    }
}
