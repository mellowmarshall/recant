//! What the code may touch, step by step ([`Trace`]): no `EXCH` or
//! `MXOR` runs with an address at or past `msize` but a spill move
//! (r29 in a spilled layout), the call stack (r30), or a trap stub's
//! `EXCH`, found by its position (`Compiled::stubs`). This sees a missing
//! stub whatever the address: a backward run without its stub that
//! exchanges with a frame word, then traps on the other stub, changes only
//! words the effect check below leaves out.
//!
//! What a stop leaves: at an `SMem` or `SParked` stop the compiled code
//! must not have done the access, so every data word but the frame's (the
//! program's memory, the unused word `msize` and the stack) is as it was
//! before the statement whose code the run stopped in, and at `SMem` so is
//! every variable register (the guard runs before the access, in both
//! directions). The stop code alone would not show a missing trap stub: a
//! backward run without its stub does the access, then traps on the other
//! stub with the same `TMem`.
//!
//! What a stop keeps ([`kept`], against
//! `recant_mir::interp::run_before_stop`): an R-MIR step stops before any
//! effect, so at a stop every variable holds the R-MIR state before the
//! stopping statement: in a register, its word and park flag; spilled, its
//! frame word. A spilled variable the statement reads or writes may have
//! been swapped out (a block's end counts every variable a condition of
//! `main` reads): its frame word holds its word, or that word is 0 and a
//! register that is no variable's home (r1..r28) holds it, as #334's
//! simulation certificates state it. A call that stops in its callee
//! may have written what the callee can write (its static footprint
//! through its own calls), so only the other variables are compared there.
//! Code moved across a statement that stops changes no stop code but shows
//! here (`moved.rs`).

use recant_backend::Compiled;
use recant_backend::regs::{Home, stack};
use recant_emu::encoding::decode;
use recant_emu::isa::{Instr, Reg};
use recant_emu::machine::Machine;
use recant_emu::trace::step_pc;
use recant_mir::interp::{self, Stop};
use std::collections::HashSet;

/// The program indices of the code of each step (statement or condition
/// code, `Compiled::steps`): from its label to the next label after it.
fn ranges(p: &Compiled) -> Vec<(u32, u32)> {
    let mut at: Vec<u32> = p.program.labels.values().copied().collect();
    at.sort_unstable();
    let mut out: Vec<(u32, u32)> = p
        .steps
        .iter()
        .filter_map(|s| p.program.labels.get(&s.target.step(s.block, s.at)).copied())
        .map(|start| {
            let end = at.iter().copied().find(|a| *a > start);
            (start, end.unwrap_or(u32::MAX))
        })
        .collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// The trace rule of the module doc, checked on the machine before each
/// step ([`Trace::see`]); the first access that breaks it is kept.
pub struct Trace<'p> {
    p: &'p Compiled,
    stubs: HashSet<u32>,
    pub broken: Option<String>,
}

impl<'p> Trace<'p> {
    pub fn new(p: &'p Compiled) -> Trace<'p> {
        Trace {
            p,
            stubs: p.stubs(),
            broken: None,
        }
    }

    /// The machine before a step.
    pub fn see(&mut self, m: &Machine) {
        let pc = step_pc(m);
        let Some(w) = m.prog.get(pc as usize) else {
            return;
        };
        let ins = decode(*w);
        let (Instr::Exch { a, .. } | Instr::Mxor { a, .. }) = ins else {
            return;
        };
        let l = self.p.layout;
        let spill = l.is_spilled() && a == l.addr();
        let allowed = spill || a == stack() || self.stubs.contains(&pc);
        if m.reg(a) >= l.msize() && !allowed && self.broken.is_none() {
            self.broken = Some(format!("{ins:?} at {pc} with address {}", m.reg(a)));
        }
    }
}

/// The machine before the code of each statement a run enters, the last
/// one kept: feed it the machine before each step ([`Before::see`]).
pub struct Before {
    ranges: Vec<(u32, u32)>,
    now: Option<(u32, u32)>,
    pub machine: Option<Machine>,
}

impl Before {
    pub fn new(p: &Compiled) -> Before {
        Before {
            ranges: ranges(p),
            now: None,
            machine: None,
        }
    }

    /// The machine before a step: kept when the step enters a statement's
    /// code from outside it.
    pub fn see(&mut self, m: &Machine) {
        let pc = step_pc(m);
        let r = self
            .ranges
            .iter()
            .rev()
            .find(|(s, e)| *s <= pc && pc < *e)
            .copied();
        if r != self.now {
            self.now = r;
            if r.is_some() {
                self.machine = Some(m.clone());
            }
        }
    }
}

/// The module doc's check of the machine `after` at a stop `why`, against
/// the machine before the statement.
pub fn untouched(p: &Compiled, why: Stop, before: Option<&Machine>, after: &Machine, name: &str) {
    if !matches!(why, Stop::Mem | Stop::Parked) {
        return;
    }
    let before = before.unwrap_or_else(|| panic!("{name}: {why} outside a statement's code"));
    let l = p.layout;
    let frame = l.msize() + 1..=l.stack_start();
    for (a, (w, v)) in before.mem.iter().zip(&after.mem).enumerate() {
        let a = a as u32;
        assert!(
            frame.contains(&a) || w == v,
            "{name}: {why}: data word {a} was {w}, is {v} at the stop\n{}",
            p.asm
        );
    }
    if why == Stop::Mem {
        for i in 0..l.vars() {
            if let Home::Reg(r) = l.home(i) {
                assert_eq!(
                    before.reg(r),
                    after.reg(r),
                    "{name}: SMem: variable {i} changed"
                );
            }
        }
    }
}

/// The check of [`kept`] (module doc): at a stop, every variable the
/// stopping statement cannot have written (`before.writes`, a call's
/// callee footprint) has its word and flag of `before.state`, the R-MIR
/// state before the statement; a spilled one its frame word, or, when the
/// statement touches it (`before.touches`), that word 0 and the word in
/// a register that is no variable's home ([`swapped_out`]).
pub fn kept(p: &Compiled, before: &interp::Before, at: &Machine, name: &str) {
    let state = before
        .state
        .as_ref()
        .unwrap_or_else(|| panic!("{name}: no R-MIR state before the stop"));
    let parks = p.parks(at);
    for (i, cell) in state.vars.iter().enumerate() {
        if before.writes.contains(&i) {
            continue;
        }
        let (got, want) = match p.layout.home(i) {
            Home::Reg(r) => ((at.reg(r), parks[i]), (cell.w, cell.park)),
            Home::Word(a) if before.touches.contains(&i) && swapped_out(p, at, a, cell.w) => {
                continue;
            }
            Home::Word(a) => ((at.mem[a as usize], None), (cell.w, cell.park)),
        };
        assert_eq!(
            got, want,
            "{name}: variable {i} at the stop is not R-MIR's before the stopping statement\n{}",
            p.asm
        );
    }
}

/// Is the frame word `a` 0 at `at`, with `w` in a register r1..r28 that
/// is no variable's home (where a statement's code swaps the word out)?
fn swapped_out(p: &Compiled, at: &Machine, a: u32, w: u32) -> bool {
    let l = p.layout;
    let homes: HashSet<Home> = (0..l.vars()).map(|i| l.home(i)).collect();
    let pool = (1..29u32).map(Reg::from_bits);
    let holds = |r: Reg| !homes.contains(&Home::Reg(r)) && at.reg(r) == w;
    at.mem[a as usize] == 0 && pool.into_iter().any(holds)
}
