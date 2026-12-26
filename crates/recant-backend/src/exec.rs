//! Running a compiled program on the recant-emu emulator, with a hard step
//! limit, and reading the outcome in R-MIR terms (crate README, Stops).
//!
//! **Entry-zero contract** (#782). A program compiled under a contract
//! ([`crate::compile_mem_under`]) runs forward only from a store whose
//! [`Compiled::zero`] variables are 0 ([`Compiled::try_load`]). A run
//! backward on it is defined only from an image store, one a forward run
//! from such a store ends with. From any other store it may end as
//! [`Outcome::Contract`] (a clean end whose store breaks the contract)
//! or as [`Outcome::Unclean`] (a written contract variable that is not 0
//! where its load was skipped leaves its word in a pool register).
//! Exit-zero cancels (#786, [`Compiled::cancels`]) skip stores too: a
//! backward run under a contract is defined only from an image store, and
//! from a non-image store it may end as [`Outcome::Contract`],
//! [`Outcome::Unclean`] or a trap ([`Outcome::Trap`]).
//! The range contract (#793) adds its masks ([`Compiled::bits`]): a
//! store must have their bits 0 too, both ways. A backward run from a
//! non-image store may also run an unmasked access
//! ([`Compiled::unmasked`]) at or above `msize`, which reads or writes a
//! frame or stack word with no trap.

use crate::Compiled;
use crate::regs::Home;
use recant_emu::encoding::decode;
use recant_emu::isa::Instr;
use recant_emu::machine::{Dir, Machine, Res, Trap};
use recant_emu::step::{run_code, run_code_quiet};
use recant_emu::trace::step_pc;
use recant_mir::interp::Stop;
use std::collections::HashSet;

/// How an emulator run of a compiled program ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// It finished with this store, and every other register, BR and every
    /// data word but the frame's variable words are 0: forward at `main`'s `HALT` (`THalt`), backward
    /// at program index 0 (`TPc` on the step before it).
    Done(Vec<u32>),
    /// It finished as [`Outcome::Done`] but left a register other than the
    /// variables' homes, BR or a data word nonzero: a compiler bug.
    Unclean(Machine),
    /// It stopped with `TCome` on a `CBNZ` on a branch condition register
    /// (forward) or on a `BNZ` on one (backward) — `Layout::cond`, or a
    /// resident variable register (`Layout::is_cond_reg`, #692, #784): an
    /// `if` exit assertion or a loop entry assertion was false
    /// (R-MIR's `SAssert`; forward, the conditional entry's `CBNZ`; backward,
    /// the `BNZ` of the conditional jump that the inverse program has as its
    /// entry). The machine is as it was before the step.
    Assert(Machine),
    /// It stopped with another trap: one that stands for a core stop
    /// ([`Compiled::core_stop`]), `TMem` when the call stack passed the
    /// data memory, or a compiler bug.
    Trap(Trap, Machine),
    /// It did not stop within the step limit.
    Limit,
    /// A backward run finished as [`Outcome::Done`], but its store breaks
    /// the entry-zero contract ([`Compiled::zero`]): it did not start from
    /// an image store (module doc).
    Contract(Machine),
}

/// A store that breaks a program's entry-zero contract
/// ([`Compiled::zero`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContractError {
    /// The first contract variable that is not 0.
    pub var: usize,
    /// Its word in the store.
    pub word: u32,
}

impl std::fmt::Display for ContractError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "variable {} is {:#x}, but the entry contract makes its bits 0",
            self.var, self.word
        )
    }
}

impl std::error::Error for ContractError {}

impl Compiled {
    /// The machine that runs `main` in direction `dir` on `store`: forward
    /// from program index 0, backward from `main`'s `HALT`. The store is
    /// R-MIR's flat words (`recant_mir::interp::run`): the variables, in
    /// their homes (a register, or a frame word), then the program's data
    /// memory, in words 0 .. `msize`; every other register and data word
    /// is 0. Panics where [`Compiled::try_load`] refuses the store.
    pub fn load(&self, store: &[u32], dir: Dir) -> Machine {
        self.try_load(store, dir)
            .expect("the store meets the entry-zero contract")
    }

    /// [`Compiled::load`], refusing a forward store whose
    /// [`Compiled::zero`] variables are not all 0 (module doc). A backward
    /// store is never refused here: its run checks the contract at its
    /// end ([`Outcome::Contract`]).
    pub fn try_load(&self, store: &[u32], dir: Dir) -> Result<Machine, ContractError> {
        if dir == Dir::Forward {
            self.meets(store)?;
        }
        let p = &self.program;
        let mut m = p.machine.clone();
        let n = self.layout.vars();
        for (i, w) in store.iter().enumerate().take(n) {
            match self.layout.home(i) {
                Home::Reg(r) => m.set_reg(r, *w),
                Home::Word(a) => m.mem[a as usize] = *w,
            }
        }
        let msize = self.layout.msize() as usize;
        for (a, w) in store.iter().skip(n).take(msize).enumerate() {
            m.mem[a] = *w;
        }
        m.dir = dir;
        m.pc = match dir {
            Dir::Forward => 0,
            Dir::Backward => p.labels.get("main_halt").copied().unwrap_or(0),
        };
        Ok(m)
    }

    /// Does `store` meet the entry-zero contract ([`Compiled::zero`])
    /// and the range contract's masks ([`Compiled::bits`])?
    pub fn meets(&self, store: &[u32]) -> Result<(), ContractError> {
        let full = self.zero.iter().map(|v| (*v, u32::MAX));
        for (var, mask) in full.chain(self.bits.iter().copied()) {
            let word = store.get(var).copied().unwrap_or(0);
            if word & mask != 0 {
                return Err(ContractError { var, word });
            }
        }
        Ok(())
    }

    /// The flat store `m` holds: the variables' homes, then the program's
    /// data memory.
    pub fn store(&self, m: &Machine) -> Vec<u32> {
        let word = |a: u32| m.mem.get(a as usize).copied().unwrap_or(0);
        (0..self.layout.vars())
            .map(|i| match self.layout.home(i) {
                Home::Reg(r) => m.reg(r),
                Home::Word(a) => word(a),
            })
            .chain((0..self.layout.msize()).map(word))
            .collect()
    }

    #[doc = "Check that every register, park flag, BR, and data word outside variable homes and program memory is 0."]
    pub fn clean(&self, m: &Machine) -> bool {
        if m.br != 0 {
            return false;
        }
        let resident = self.layout.resident_vars();
        let regs_ok = m
            .regs
            .iter()
            .enumerate()
            .skip(1)
            .all(|(r, &w)| w == 0 || r <= resident);
        if !regs_ok {
            return false;
        }
        let flags_ok = m
            .park
            .iter()
            .enumerate()
            .all(|(r, &f)| f == 0 || (r >= 1 && r <= resident));
        if !flags_ok {
            return false;
        }
        let msize = self.layout.msize() as usize;
        let frame_vars = self.layout.vars() - resident;
        let frame_end = msize + frame_vars;
        if let Some(&w) = m.mem.get(msize)
            && w != 0
        {
            return false;
        }
        m.mem
            .get(frame_end + 1..)
            .is_none_or(|tail| tail.iter().all(|&w| w == 0))
    }

    /// The park flag of each variable's home in `m`, as R-MIR's
    /// (`recant_mir::interp::State::parks`): `None` live, `Some(false)` at
    /// the peak, `Some(true)` NullZero (a frame variable is never parked).
    pub fn parks(&self, m: &Machine) -> Vec<Option<bool>> {
        (0..self.layout.vars())
            .map(|i| match self.layout.home(i) {
                Home::Reg(r) => match m.park_flag(r) {
                    0 => None,
                    f => Some(f == recant_emu::machine::NULL_ZERO),
                },
                Home::Word(_) => None,
            })
            .collect()
    }

    /// The program indices of every trap stub's `EXCH` (the bounds guard,
    /// crate README, The data memory), found by position: each guarded
    /// rule instance of a step, at its offset from the step's label, and
    /// its rule's stub lines ([`crate::rules::Rule::stub_lines`]).
    pub fn stubs(&self) -> HashSet<u32> {
        let mut out = HashSet::new();
        for s in &self.steps {
            let label = s.target.step(s.block, s.at);
            let Some(&start) = self.program.labels.get(&label) else {
                continue;
            };
            let mut at = start;
            for i in &s.insts {
                let Some(r) = crate::rules::rule(&i.rule) else {
                    break;
                };
                out.extend(r.stub_lines().into_iter().map(|k| at + k as u32));
                at += r.code.iter().flat_map(|c| c.lines()).count() as u32;
            }
        }
        for (label, &pc) in &self.program.labels {
            if crate::bounds_guard::is_shared_trap_label(label) {
                out.insert(pc);
            }
        }
        out
    }

    /// The core stop that the trap `t`, with the machine `m` before the
    /// trapping step, stands for (crate README, Stops): `TPark` is
    /// `SParked`, `TNull` `SNull` and `THorizon` `SHorizon`; `TMem` is
    /// `SMem` only on a trap stub's `EXCH` of the bounds guard, by its
    /// position ([`Compiled::stubs`]). Any other `TMem` (the call stack
    /// past the data memory) and any other trap stand for none. (`TCome`
    /// on a branch condition register is `SAssert`: [`Outcome::Assert`].)
    pub fn core_stop(&self, t: Trap, m: &Machine) -> Option<Stop> {
        match t {
            Trap::TPark => Some(Stop::Parked),
            Trap::TNull => Some(Stop::Null),
            Trap::TIn => Some(Stop::In),
            Trap::THorizon => Some(Stop::Horizon),
            Trap::TMem => self.stubs().contains(&step_pc(m)).then_some(Stop::Mem),
            _ => None,
        }
    }

    /// Run `m` for at most `limit` steps and read the outcome.
    pub fn run(&self, m: Machine, limit: u64) -> Outcome {
        let result = run_code_quiet(limit, Res::Run(m), self.program.code());
        self.finish(result, |_| {})
    }

    /// [`Compiled::run`], showing `seen` the machine before each step
    /// (`recant_emu::step::run_seen`); the program words are fetched from
    /// their decoded table (`recant_emu::step::run_code`).
    pub fn run_seen(&self, m: Machine, limit: u64, seen: impl FnMut(&Machine)) -> Outcome {
        self.run_observed(m, limit, seen, |_| {})
    }

    /// The program indices of every `AssertZero` trap (the rule
    /// `assert-zero`, `BNZ a, 2; BRA 1; CBRA 1`), found by position as
    /// [`Compiled::stubs`]: forward its `CBRA`, backward its `BNZ`. A
    /// `TCome` there is `SAssert` ([`Outcome::Assert`]).
    pub fn assert_traps(&self, dir: Dir) -> HashSet<u32> {
        let trap = if dir == Dir::Forward { 2 } else { 0 };
        let mut out = HashSet::new();
        for s in &self.steps {
            let Some(&start) = self.program.labels.get(&s.target.step(s.block, s.at)) else {
                continue;
            };
            let mut at = start;
            for i in &s.insts {
                let Some(rule) = crate::rules::rule(&i.rule) else {
                    break;
                };
                if i.rule == "assert-zero" {
                    out.insert(at + trap);
                }
                at += rule.code.iter().flat_map(|c| c.lines()).count() as u32;
            }
        }
        out
    }

    #[doc = "Run with callbacks before each step and on the final machine, including on a stop or limit."]
    pub fn run_observed(
        &self,
        m: Machine,
        limit: u64,
        seen: impl FnMut(&Machine),
        finished: impl FnOnce(&Machine),
    ) -> Outcome {
        let result = run_code(limit, Res::Run(m), self.program.code(), seen);
        self.finish(result, finished)
    }

    fn finish(&self, result: Res, finished: impl FnOnce(&Machine)) -> Outcome {
        let halt = self.program.labels.get("main_halt").copied();
        finished(result.machine());
        let (trap, m) = match result {
            Res::Run(_) => return Outcome::Limit,
            Res::Stop(t, m) => (t, m),
        };
        let done = match (m.dir, trap) {
            (Dir::Forward, Trap::THalt) => Some(m.pc) == halt,
            (Dir::Backward, Trap::TPc) => m.pc == 0,
            _ => false,
        };
        let at = m.prog.get(step_pc(&m) as usize).map(|w| decode(*w));
        let check = match (m.dir, at) {
            (Dir::Forward, Some(Instr::Cbnz { s, .. })) => self.layout.is_cond_reg(s),
            (Dir::Backward, Some(Instr::Bnz { s, .. })) => self.layout.is_cond_reg(s),
            _ => false,
        };
        match (done, trap) {
            (true, _) if self.clean(&m) => {
                let store = self.store(&m);
                match m.dir == Dir::Backward && self.meets(&store).is_err() {
                    true => Outcome::Contract(m),
                    false => Outcome::Done(store),
                }
            }
            (true, _) => Outcome::Unclean(m),
            (false, Trap::TCome) if check || self.assert_traps(m.dir).contains(&step_pc(&m)) => {
                Outcome::Assert(m)
            }
            _ => Outcome::Trap(trap, m),
        }
    }
}
