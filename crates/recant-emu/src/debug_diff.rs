//! The per-step diff a debugger step command reports: the values an
//! instruction can change, read before the step and compared after it.

use crate::code::Code;
use crate::debug::{Change, StepDiff, Watch};
use crate::disasm::word_text;
use crate::isa::Instr;
use crate::machine::{Dir, Machine, Trap};

pub(crate) struct StepSnapshot {
    word: Option<u32>,
    regs: [(usize, u32); 2],
    park: Option<(usize, u32)>,
    mem: Option<(u32, u32)>,
    br: u32,
    input: (usize, Option<u32>),
    output_len: usize,
}

impl StepSnapshot {
    pub(crate) fn new(machine: &Machine, pc: u32, code: &Code) -> Self {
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

    pub(crate) fn diff(
        self,
        machine: &Machine,
        pc: u32,
        direction: Dir,
        trap: Option<Trap>,
    ) -> StepDiff {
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
