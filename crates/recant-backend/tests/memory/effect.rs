//! What a stop leaves: at an `SMem` or `SParked` stop the compiled code
//! must not have done the access, so every data word but the frame's (the
//! program's memory, the unused word `msize` and the stack) is as it was
//! before the statement whose code the run stopped in, and at `SMem` so is
//! every variable register (the guard runs before the access, in both
//! directions). The stop code alone would not show a missing trap stub: a
//! backward run without its stub does the access, then traps on the other
//! stub with the same `TMem`.

use recant_backend::Compiled;
use recant_backend::regs::Home;
use recant_emu::machine::Machine;
use recant_emu::trace::step_pc;
use recant_mir::interp::Stop;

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
