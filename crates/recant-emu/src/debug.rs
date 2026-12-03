use std::collections::BTreeSet;
use std::convert::Infallible;

use crate::asm::Program;
use crate::asm_operand::Labels;
use crate::code::Code;
use crate::disasm::word_text;
use crate::isa::{Instr, Reg};
use crate::machine::{Dir, Machine, Trap};
use crate::step::{bstep_by, delta, fstep_by};

pub use crate::debug_cmd::run_commands;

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
    fn new(target: Watch, before: u32, after: u32) -> Option<Self> {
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

#[doc = "A reversible debugger over the native PISA-T machine, with an initial snapshot for reset."]
pub struct Session {
    machine: Machine,
    initial: Machine,
    code: Code,
    labels: Labels,
    breaks: BTreeSet<u32>,
    watches: Vec<Watch>,
    position: i128,
    max_steps: u64,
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
            watches: Vec::new(),
            position: 0,
            max_steps,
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

    #[doc = "Restore the initial machine and step position. Keep breakpoints and watchpoints."]
    pub fn reset(&mut self) {
        self.machine.clone_from(&self.initial);
        self.position = 0;
    }

    #[doc = "Set a breakpoint at a program word. Return whether it was newly inserted."]
    pub fn add_break(&mut self, pc: u32) -> Result<bool, String> {
        if self.machine.prog.get(pc as usize).is_none() {
            return Err(format!("PC {pc} is outside program memory"));
        }
        Ok(self.breaks.insert(pc))
    }

    #[doc = "Remove a breakpoint. Return whether it existed."]
    pub fn delete_break(&mut self, pc: u32) -> bool {
        self.breaks.remove(&pc)
    }

    #[doc = "Add a watchpoint and return its zero-based index. Reuse the index of an existing watch."]
    pub fn add_watch(&mut self, watch: Watch) -> Result<usize, String> {
        if watch.read(&self.machine).is_none() {
            return Err(format!("{watch} is outside the machine's state"));
        }
        if let Some(index) = self.watches.iter().position(|&w| w == watch) {
            return Ok(index);
        }
        let index = self.watches.len();
        self.watches.push(watch);
        Ok(index)
    }

    #[doc = "Remove a watchpoint by zero-based index. Later indices shift down by one."]
    pub fn unwatch(&mut self, index: usize) -> Option<Watch> {
        (index < self.watches.len()).then(|| self.watches.remove(index))
    }

    #[doc = "Step forward up to the requested count and report each attempt, including traps. Stop early on a breakpoint, watchpoint, trap, limit or observer error."]
    pub fn step<E>(
        &mut self,
        count: u64,
        each: impl FnMut(StepDiff) -> Result<(), E>,
    ) -> Result<RunReport, E> {
        self.run(Dir::Forward, Some(count), each)
    }

    #[doc = "Step backward with the same reporting and stop rules as forward stepping."]
    pub fn step_back<E>(
        &mut self,
        count: u64,
        each: impl FnMut(StepDiff) -> Result<(), E>,
    ) -> Result<RunReport, E> {
        self.run(Dir::Backward, Some(count), each)
    }

    #[doc = "Continue forward to a breakpoint, watchpoint, trap or limit."]
    pub fn cont(&mut self) -> RunReport {
        self.run(Dir::Forward, None, |_| Ok::<_, Infallible>(()))
            .unwrap()
    }

    #[doc = "Continue backward to a breakpoint, watchpoint, trap, limit or return to the initial step position."]
    pub fn rcont(&mut self) -> RunReport {
        self.run(Dir::Backward, None, |_| Ok::<_, Infallible>(()))
            .unwrap()
    }

    fn run<E>(
        &mut self,
        direction: Dir,
        count: Option<u64>,
        mut each: impl FnMut(StepDiff) -> Result<(), E>,
    ) -> Result<RunReport, E> {
        let limit = count.unwrap_or(self.max_steps).min(self.max_steps);
        let undo_to_start = direction == Dir::Backward && count.is_none() && self.position > 0;
        let offset = match direction {
            Dir::Forward => 1,
            Dir::Backward => -1,
        };
        let mut watched = Vec::with_capacity(self.watches.len());
        for steps in 0..limit {
            let pc = match direction {
                Dir::Forward => self.machine.pc,
                Dir::Backward => self.machine.pc.wrapping_sub(delta(self.machine.br)),
            };
            let snapshot = count.map(|_| StepSnapshot::new(&self.machine, pc, &self.code));
            if !self.watches.is_empty() {
                watched.clear();
                watched.extend(self.watches.iter().map(|w| w.read(&self.machine)));
            }
            let trap = match direction {
                Dir::Forward => fstep_by(&mut self.machine, &self.code),
                Dir::Backward => bstep_by(&mut self.machine, &self.code),
            }
            .err();
            if trap.is_none() {
                self.position += offset;
            }
            if let Some(snapshot) = snapshot {
                each(snapshot.diff(&self.machine, pc, direction, trap))?;
            }
            if let Some(trap) = trap {
                return Ok(RunReport {
                    steps,
                    stop: Stop::Trap { pc, trap },
                });
            }
            let hits: Vec<_> = if self.watches.is_empty() {
                Vec::new()
            } else {
                self.watches
                    .iter()
                    .zip(&watched)
                    .enumerate()
                    .filter_map(|(index, (&watch, &before))| {
                        let change = Change::new(watch, before?, watch.read(&self.machine)?)?;
                        Some((index, change))
                    })
                    .collect()
            };
            let pc = self.machine.pc;
            let stop = if !hits.is_empty() {
                Stop::Watchpoint(hits)
            } else if !self.breaks.is_empty() && self.breaks.contains(&pc) {
                Stop::Breakpoint(pc)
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
}

struct StepSnapshot {
    word: Option<u32>,
    regs: [(usize, u32); 2],
    park: Option<(usize, u32)>,
    mem: Option<(u32, u32)>,
    br: u32,
    input: (usize, Option<u32>),
    output_len: usize,
}

impl StepSnapshot {
    fn new(machine: &Machine, pc: u32, code: &Code) -> Self {
        let word = machine.prog.get(pc as usize).copied();
        let decoded = code.at(pc);
        let mem = match decoded.map(|(i, _)| i) {
            Some(Instr::Exch { a, .. }) => {
                let addr = machine.reg(a);
                machine.mem.get(addr as usize).map(|&value| (addr, value))
            }
            _ => None,
        };
        let (registers, flag) = match decoded.map(|(i, _)| i) {
            Some(Instr::Swap { a, b } | Instr::Cswap { a, b, .. }) => {
                let mut indices = [a.index(), b.index()];
                indices.sort_unstable();
                if indices[0] == indices[1] {
                    indices[1] = usize::MAX;
                }
                (indices, None)
            }
            Some(
                Instr::Park { d } | Instr::Wake { d } | Instr::Parkz { d } | Instr::Wakez { d },
            ) => ([usize::MAX; 2], Some(d.index())),
            Some(
                Instr::Add { d, .. }
                | Instr::Sub { d, .. }
                | Instr::Xor { d, .. }
                | Instr::Neg { d }
                | Instr::Addi { d, .. }
                | Instr::Xori { d, .. }
                | Instr::Andx { d, .. }
                | Instr::Orx { d, .. }
                | Instr::Mac { d, .. }
                | Instr::Sllx { d, .. }
                | Instr::Srlx { d, .. }
                | Instr::Rotl { d, .. }
                | Instr::Rotr { d, .. }
                | Instr::Sltux { d, .. }
                | Instr::Exch { d, .. }
                | Instr::Mxor { d, .. }
                | Instr::Swapbr { d }
                | Instr::Burn { d }
                | Instr::In { d },
            ) => ([d.index(), usize::MAX], None),
            Some(
                Instr::Halt
                | Instr::Illegal
                | Instr::Bnz { .. }
                | Instr::Cbnz { .. }
                | Instr::Bgtz { .. }
                | Instr::Cbgtz { .. }
                | Instr::Bra { .. }
                | Instr::Cbra { .. }
                | Instr::Out { .. },
            )
            | None => ([usize::MAX; 2], None),
        };
        Self {
            word,
            regs: registers.map(|i| (i, machine.regs.get(i).copied().unwrap_or(0))),
            park: flag.and_then(|i| machine.park.get(i).map(|&value| (i, value))),
            mem,
            br: machine.br,
            input: (machine.input.len(), machine.input.front().copied()),
            output_len: machine.output.len(),
        }
    }

    fn diff(self, machine: &Machine, pc: u32, direction: Dir, trap: Option<Trap>) -> StepDiff {
        let mut changes = Vec::new();
        changes.extend(self.regs.into_iter().filter_map(|(i, before)| {
            Change::new(Watch::Reg(i as u8), before, *machine.regs.get(i)?)
        }));
        changes.extend(self.park.into_iter().filter_map(|(i, before)| {
            Change::new(Watch::Park(i as u8), before, *machine.park.get(i)?)
        }));
        if let Some((addr, before)) = self.mem {
            changes.extend(Change::new(
                Watch::Mem(addr),
                before,
                machine.mem[addr as usize],
            ));
        }
        StepDiff {
            direction,
            pc,
            next_pc: machine.pc,
            instruction: self.word.map(word_text),
            changes,
            br: (self.br != machine.br).then_some((self.br, machine.br)),
            input: self.input.1.filter(|_| self.input.0 > machine.input.len()),
            output: machine.output.get(self.output_len).copied(),
            trap,
        }
    }
}
