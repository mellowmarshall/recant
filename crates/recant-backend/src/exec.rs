//! Running a compiled program on the recant-emu emulator, with a hard step
//! limit, and reading the outcome in R-MIR terms (crate README, Stops).

use crate::Compiled;
use crate::regs::var;
use recant_emu::encoding::decode;
use recant_emu::isa::Instr;
use recant_emu::machine::{Dir, Machine, Res, Trap};
use recant_emu::step::run as emu_run;
use recant_emu::trace::step_pc;

/// How an emulator run of a compiled program ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// It finished with this store, and every other register, BR and the
    /// data memory are 0: forward at `main`'s `HALT` (`THalt`), backward
    /// at program index 0 (`TPc` on the step before it).
    Done(Vec<u32>),
    /// It finished as [`Outcome::Done`] but left a register other than the
    /// variables, BR or a data word nonzero: a compiler bug.
    Unclean(Machine),
    /// It stopped with `TCome` on a `CBNZ` on the condition register
    /// (forward) or on a `BNZ` on it (backward): an `if` exit assertion or
    /// a loop entry assertion was false (R-MIR's `SAssert`; forward, the
    /// conditional entry's `CBNZ`; backward, the `BNZ` of the conditional
    /// jump that the inverse program has as its entry). The machine is as
    /// it was before the step.
    Assert(Machine),
    /// It stopped with another trap (`TMem`: the call stack passed the data
    /// memory; anything else is a compiler bug).
    Trap(Trap, Machine),
    /// It did not stop within the step limit.
    Limit,
}

impl Compiled {
    /// The machine that runs `main` in direction `dir` on `store`: forward
    /// from program index 0, backward from `main`'s `HALT`. Every register
    /// but the variables is 0.
    pub fn load(&self, store: &[u32], dir: Dir) -> Machine {
        let p = &self.program;
        let mut m = p.machine.clone();
        for (i, w) in store.iter().enumerate().take(self.vars) {
            m.set_reg(var(i), *w);
        }
        m.dir = dir;
        m.pc = match dir {
            Dir::Forward => 0,
            Dir::Backward => p.labels.get("main_halt").copied().unwrap_or(0),
        };
        m
    }

    /// The store the variable registers of `m` hold.
    pub fn store(&self, m: &Machine) -> Vec<u32> {
        (0..self.vars).map(|i| m.reg(var(i))).collect()
    }

    /// Is every register other than the variables 0, and BR and the data
    /// memory?
    pub fn clean(&self, m: &Machine) -> bool {
        let others = (self.vars + 1..m.regs.len()).all(|i| m.regs[i] == 0);
        others && m.br == 0 && m.mem.iter().all(|w| *w == 0)
    }

    /// Run `m` for at most `limit` steps and read the outcome.
    pub fn run(&self, m: Machine, limit: u64) -> Outcome {
        let halt = self.program.labels.get("main_halt").copied();
        let (trap, m) = match emu_run(limit, Res::Run(m)) {
            Res::Run(_) => return Outcome::Limit,
            Res::Stop(t, m) => (t, m),
        };
        let done = match (m.dir, trap) {
            (Dir::Forward, Trap::THalt) => Some(m.pc) == halt,
            (Dir::Backward, Trap::TPc) => m.pc == 0,
            _ => false,
        };
        let at = m.prog.get(step_pc(&m) as usize).map(|w| decode(*w));
        let cond = var(self.vars);
        let check = match (m.dir, at) {
            (Dir::Forward, Some(Instr::Cbnz { s, .. })) => s == cond,
            (Dir::Backward, Some(Instr::Bnz { s, .. })) => s == cond,
            _ => false,
        };
        match (done, trap) {
            (true, _) if self.clean(&m) => Outcome::Done(self.store(&m)),
            (true, _) => Outcome::Unclean(m),
            (false, Trap::TCome) if check => Outcome::Assert(m),
            _ => Outcome::Trap(trap, m),
        }
    }
}
