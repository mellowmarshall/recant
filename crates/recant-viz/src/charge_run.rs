//! View 7's input: the register charge state of a real compiled Recant
//! program, step by step on the PISA-T emulator, forward and back.
//!
//! Each program is a committed `.rc` source, taken through the real
//! pipeline: `recant_syntax::parse`, `recant_mir::lower::lower`,
//! `recant_mir::wf::check`, `recant_backend::compile_mem` (the data memory
//! is the run line's store less the variables), then
//! `recant_backend::Compiled::run_seen` on `recant_emu`. The forward run
//! starts at the program's first run line and must end at that line's
//! stated store; the backward run starts at that end and must give back
//! the start, with every other register, BR and park flag 0.
//!
//! The state of a register at a step is read from the emulator's machine
//! before that step ([`Charge::of`]): its park flag
//! (`recant_emu::machine::PEAK` or `NULL_ZERO`), else whether its word
//! holds charge (not 0).

use recant_ast::runs::Outcome as Want;
use recant_ast::runs::runs;
use recant_backend::compile_mem;
use recant_backend::exec::Outcome;
use recant_backend::regs::Home;
use recant_emu::machine::{Dir, LIVE, Machine, NULL_ZERO, PEAK};

/// The most emulator steps of one run.
pub const LIMIT: u64 = 1_000_000;

/// A register's charge state at one step.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Charge {
    /// Live (park flag `LIVE`), word 0: no charge held.
    Zero,
    /// Live, word not 0.
    Live,
    /// Parked at the peak (`PARK`, flag `PEAK`).
    Peak,
    /// Parked NullZero (`PARKZ`, flag `NULL_ZERO`).
    NullZero,
}

impl Charge {
    /// Every state, in drawing order.
    pub const ALL: [Charge; 4] = [Charge::Zero, Charge::Live, Charge::Peak, Charge::NullZero];

    pub(crate) fn from_parts(r: usize, word: u32, park: u32) -> Result<Charge, String> {
        match park {
            LIVE if r == 0 || word == 0 => Ok(Charge::Zero),
            LIVE => Ok(Charge::Live),
            PEAK => Ok(Charge::Peak),
            NULL_ZERO => Ok(Charge::NullZero),
            f => Err(format!("r{r}: park flag {f} is no state")),
        }
    }

    /// The state of register `r` in `m`; refused for a park flag that is
    /// none of the three (it fails every emulator check).
    pub fn of(m: &Machine, r: usize) -> Result<Charge, String> {
        let word = m.regs.get(r).copied().unwrap_or(0);
        let park = m.park.get(r).copied().unwrap_or(LIVE);
        Charge::from_parts(r, word, park)
    }

    /// The position in [`Charge::ALL`].
    pub fn index(self) -> usize {
        self as usize
    }

    /// The short name, as `data-state` carries it.
    pub fn name(self) -> &'static str {
        match self {
            Charge::Zero => "zero",
            Charge::Live => "live",
            Charge::Peak => "peak",
            Charge::NullZero => "nullzero",
        }
    }

    /// The legend text.
    pub fn label(self) -> &'static str {
        match self {
            Charge::Zero => "word 0 (no charge)",
            Charge::Live => "live",
            Charge::Peak => "parked at peak (PARK)",
            Charge::NullZero => "parked NullZero (PARKZ)",
        }
    }

    /// Parked in either mode.
    pub fn parked(self) -> bool {
        matches!(self, Charge::Peak | Charge::NullZero)
    }
}

/// A committed program the view runs: its key, repository path and text.
#[derive(Clone, Copy, Debug)]
pub struct Source {
    /// The key (`data-program`).
    pub key: &'static str,
    /// The path from the repository root.
    pub path: &'static str,
    /// The source text.
    pub text: &'static str,
}

/// The programs of View 7: the #44 Stdlib v0 PID controller (32 closed
/// loop samples, `park`/`wake` on a gain), and #323's call that carries
/// both park modes.
pub const PROGRAMS: [Source; 2] = [
    Source {
        key: "pid_struct",
        path: "spec/lang/examples/scoped/pid_struct.rc",
        text: include_str!("../../../spec/lang/examples/scoped/pid_struct.rc"),
    },
    Source {
        key: "call_park",
        path: "spec/lang/examples/memory/call_park.rc",
        text: include_str!("../../../spec/lang/examples/memory/call_park.rc"),
    },
];

/// One direction's trace: per step, every register's state.
pub type Steps = Vec<Vec<Charge>>;

/// A program's run, forward and back.
#[derive(Clone, Debug, PartialEq)]
pub struct ChargeRun {
    /// The program's key.
    pub key: &'static str,
    /// Its repository path.
    pub path: &'static str,
    /// Per register, the store variable homed there.
    pub homes: Vec<Option<String>>,
    /// The start store (the first run line's).
    pub start: Vec<u32>,
    /// The forward run's end store.
    pub end: Vec<u32>,
    /// The forward run, one entry per step (machine before it).
    pub forward: Steps,
    /// The backward run from the forward end.
    pub backward: Steps,
}

/// The state of every register of `m`.
fn states(m: &Machine) -> Result<Vec<Charge>, String> {
    (0..m.regs.len()).map(|r| Charge::of(m, r)).collect()
}

/// Run `p` from `m`: its steps, and the store it finished with.
fn trace(p: &recant_backend::Compiled, m: Machine) -> Result<(Steps, Vec<u32>), String> {
    let mut steps = Vec::new();
    let mut bad = None;
    let out = p.run_seen(m, LIMIT, |m| match states(m) {
        Ok(s) => steps.push(s),
        Err(e) => bad = bad.take().or(Some(e)),
    });
    if let Some(e) = bad {
        return Err(e);
    }
    match out {
        Outcome::Done(store) => Ok((steps, store)),
        o => Err(format!("the run did not finish: {o:?}")),
    }
}

impl ChargeRun {
    /// Compile `s` and run it forward from its first run line and back;
    /// refused if a stage refuses it, a run does not finish, the forward
    /// end is not the line's stated store, or the backward end is not the
    /// start.
    pub fn of(s: &Source) -> Result<ChargeRun, String> {
        let at = |e: String| format!("{}: {e}", s.path);
        let ast = recant_syntax::parse(s.text).map_err(|d| at(format!("{d:?}")))?;
        let module = recant_mir::lower::lower(&ast).map_err(|d| at(format!("{d:?}")))?;
        let checked = recant_mir::wf::check(&module).map_err(|d| at(format!("{d:?}")))?;
        let line = runs(s.text).map_err(at)?.into_iter().next();
        let line = line.ok_or(at("no run line".into()))?;
        let words = line.start.len().checked_sub(module.vars.len());
        let msize = words.ok_or(at("the run line is shorter than the store".into()))?;
        let p = compile_mem(&checked, msize as u32).map_err(|e| at(e.to_string()))?;
        let m = p
            .try_load(&line.start, Dir::Forward)
            .map_err(|e| at(e.to_string()))?;
        let (forward, end) = trace(&p, m).map_err(at)?;
        if line.want != Want::Ok(end.clone()) {
            return Err(at(format!("forward end {end:?} is not {}", line.want)));
        }
        let (backward, back) = trace(&p, p.load(&end, Dir::Backward)).map_err(at)?;
        if back != line.start {
            return Err(at("the backward run does not give back the start".into()));
        }
        let mut homes = vec![None; p.program.machine.regs.len()];
        for (i, name) in module.vars.iter().enumerate() {
            if let Home::Reg(r) = p.layout.home(i) {
                homes[r.index()] = Some(name.clone());
            }
        }
        Ok(ChargeRun {
            key: s.key,
            path: s.path,
            homes,
            start: line.start,
            end,
            forward,
            backward,
        })
    }

    /// Every program of [`PROGRAMS`], run.
    pub fn committed() -> Result<Vec<ChargeRun>, String> {
        PROGRAMS.iter().map(ChargeRun::of).collect()
    }

    /// The registers that leave [`Charge::Zero`] at some step, either way.
    pub fn charged(&self) -> Vec<usize> {
        let all = self.forward.iter().chain(&self.backward);
        let n = self.homes.len();
        let mut hit = vec![false; n];
        for s in all {
            for (r, c) in s.iter().enumerate().take(n) {
                hit[r] |= *c != Charge::Zero;
            }
        }
        (0..n).filter(|r| hit[*r]).collect()
    }

    /// The most registers in a state matching `f` at one step, either way.
    pub fn peak(&self, f: impl Fn(Charge) -> bool) -> usize {
        let all = self.forward.iter().chain(&self.backward);
        all.map(|s| s.iter().filter(|c| f(**c)).count())
            .max()
            .unwrap_or(0)
    }

    /// The registers at [`Charge::Zero`] at the backward run's end.
    pub fn end_zero(&self) -> usize {
        let last = self.backward.last().map(Vec::as_slice).unwrap_or(&[]);
        last.iter().filter(|c| **c == Charge::Zero).count()
    }

    /// The steps per column for `columns` columns a direction: the longer
    /// run, split evenly, rounded up (at least 1).
    pub fn bin(&self, columns: usize) -> usize {
        let n = self.forward.len().max(self.backward.len());
        n.div_ceil(columns.max(1)).max(1)
    }
}

/// The steps register `r` spends in each state over `steps[from..to]`,
/// in [`Charge::ALL`] order.
pub fn counts(steps: &[Vec<Charge>], r: usize, from: usize, to: usize) -> [usize; 4] {
    let mut out = [0; 4];
    let lo = from.min(steps.len());
    let hi = to.min(steps.len()).max(lo);
    for s in &steps[lo..hi] {
        if let Some(&c) = s.get(r) {
            out[c.index()] += 1;
        }
    }
    out
}

/// The state a column is drawn in from its counts: a park in either mode
/// if the register is parked for any step of it (NullZero first), else
/// the state it holds for more steps (live on a tie).
pub fn drawn(c: &[usize; 4]) -> Charge {
    match c {
        [_, _, _, n] if *n > 0 => Charge::NullZero,
        [_, _, p, _] if *p > 0 => Charge::Peak,
        [z, l, _, _] if l >= z => Charge::Live,
        _ => Charge::Zero,
    }
}

#[cfg(test)]
mod tests {
    use recant_emu::machine::{LIVE, NULL_ZERO, PEAK};

    use super::{Charge, counts};

    #[test]
    fn counts_clamps_inverted_bounds_and_oob_register() {
        let steps = [
            vec![Charge::Zero, Charge::Live],
            vec![Charge::Peak],
            vec![Charge::Zero, Charge::NullZero],
        ];
        assert_eq!(counts(&steps, 1, 2, 1), [0, 0, 0, 0]);
        assert_eq!(counts(&steps, 1, 10, 2), [0, 0, 0, 0]);
        assert_eq!(counts(&steps, 5, 0, 3), [0, 0, 0, 0]);
        assert_eq!(counts(&steps, 1, 0, 3), [0, 1, 0, 1]);
        assert_eq!(counts(&[], 0, 4, 2), [0, 0, 0, 0]);
    }

    #[test]
    fn from_parts_matches_charge_states_and_rejects_bad_flag() {
        assert_eq!(Charge::from_parts(0, 9, LIVE), Ok(Charge::Zero));
        assert_eq!(Charge::from_parts(1, 0, LIVE), Ok(Charge::Zero));
        assert_eq!(Charge::from_parts(1, 7, LIVE), Ok(Charge::Live));
        assert_eq!(Charge::from_parts(1, 0, PEAK), Ok(Charge::Peak));
        assert_eq!(Charge::from_parts(1, 0, NULL_ZERO), Ok(Charge::NullZero));
        assert!(Charge::from_parts(1, 0, 99).is_err());
    }
}
