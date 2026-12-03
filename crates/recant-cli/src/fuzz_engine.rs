use super::{Args, store, words};
use crate::args_test::Engines;
use recant_backend::Compiled;
use recant_backend::exec::Outcome;
use recant_backend::regs::Home;
use recant_emu::encoding::decode;
use recant_emu::isa::Instr;
use recant_emu::machine::Dir as EmuDir;
use recant_emu::trace::step_pc;
use recant_mir::interp::{Ran, State, Stop, Streams, run_bounded_io};
use recant_mir::invert::Oriented;
use recant_mir::ir::{Dir, FlagOp};
use recant_mir::wf::Checked;
use recant_syntax::contracts::{Side, Subject};

pub(super) struct Fault {
    pub property: &'static str,
    pub detail: String,
    pub result: String,
    pub horizon: bool,
    pub replay_only: bool,
}

pub(super) struct Runner<'a, 'm> {
    pub checked: &'a Checked<'m>,
    pub compiled: Option<&'a Compiled>,
    pub sub: &'a Subject,
    pub args: &'a Args,
    pub uses_memory: bool,
}

struct Execution {
    outcome: Result<State, String>,
    output: Vec<u32>,
    detail: String,
    success: Option<(Dir, Option<Vec<u32>>)>,
    horizon: bool,
}

fn is_core_stop(stop: &str) -> bool {
    matches!(
        stop,
        "SCheck" | "SAssert" | "SMem" | "SParked" | "SNull" | "SIn" | "SHorizon"
    )
}

fn is_resource_stop(outcome: &Result<State, String>) -> bool {
    matches!(outcome, Err(s) if matches!(s.as_str(), "SFuel" | "step_limit" | "TMem"))
}

fn is_run_line_outcome(outcome: &Result<State, String>) -> bool {
    match outcome {
        Ok(_) => true,
        Err(stop) => is_core_stop(stop),
    }
}

impl Execution {
    fn detail(&self, n: usize) -> String {
        if let Some((dir, words)) = &self.success {
            match words {
                Some(ws) => format!("emu {dir:?}: {}", store(ws, n)),
                None => format!(
                    "mir {dir:?}: {}",
                    store(&self.outcome.as_ref().unwrap().words(), n)
                ),
            }
        } else {
            self.detail.clone()
        }
    }

    fn result(&self, n: usize, uses_memory: bool) -> String {
        match &self.outcome {
            Ok(state) => {
                let ws = state.words();
                let slice = if uses_memory { &ws[..] } else { &ws[..n] };
                store(slice, n)
            }
            Err(stop) => format!("stop {stop}"),
        }
    }
}

impl Runner<'_, '_> {
    fn mir(&self, start: State, dir: Dir) -> Execution {
        let mut horizon = false;
        let mut pending_horizon = false;
        let mut streams = Streams::default();
        let out = run_bounded_io(
            self.checked,
            dir,
            self.args.max_steps,
            start,
            &mut streams,
            |s| {
                if pending_horizon {
                    horizon = true;
                }
                pending_horizon = matches!(
                    s.ran,
                    Ran::Instr(Oriented::Flag {
                        op: FlagOp::Burn | FlagOp::InExch | FlagOp::OutCommit,
                        ..
                    })
                );
            },
        );
        if out.is_ok() {
            horizon |= pending_horizon;
        }
        let detail = match &out {
            Ok(_) => String::new(),
            Err(s) => format!("mir {dir:?}: {s} (max_steps={})", self.args.max_steps),
        };
        Execution {
            success: out.is_ok().then_some((dir, None)),
            outcome: out.map_err(|s| s.to_string()),
            output: streams.output,
            detail,
            horizon,
        }
    }

    fn emu(&self, start: &State, dir: Dir) -> Execution {
        let b = self.compiled.expect("the selected emulator is compiled");
        let direction = if dir == Dir::Forward {
            EmuDir::Forward
        } else {
            EmuDir::Backward
        };
        let mut machine = b.load(&start.words(), direction);
        for (i, cell) in start.vars.iter().enumerate() {
            if let Home::Reg(r) = b.layout.home(i) {
                machine.set_park(r, cell.park.map_or(0, |z| if z { 2 } else { 1 }));
            }
        }
        let mut horizon = false;
        let mut pending_horizon = false;
        let mut parks = start.parks();
        let mut output = Vec::new();
        let out = b.run_observed(
            machine,
            u64::from(self.args.max_steps),
            |m| {
                if pending_horizon {
                    horizon = true;
                }
                let at = m.prog.get(step_pc(m) as usize).copied().map(decode);
                pending_horizon = at.is_some_and(Instr::is_horizon) && m.dir == EmuDir::Forward;
                if matches!(at, Some(Instr::Halt)) || m.pc == 0 {
                    parks = b.parks(m);
                }
            },
            |m| output = m.output.clone(),
        );
        if matches!(out, Outcome::Done(_)) {
            horizon |= pending_horizon;
        }
        let mut detail = String::new();
        let mut success = None;
        let outcome = match out {
            Outcome::Done(ws) => {
                let mut state =
                    State::flat(self.sub.program.vars.len(), &ws).expect("compiled store width");
                for (cell, park) in state.vars.iter_mut().zip(parks) {
                    cell.park = park;
                }
                success = Some((dir, Some(ws)));
                Ok(state)
            }
            Outcome::Assert(at) => {
                detail += &format!("TCome/SAssert at program index {}", step_pc(&at));
                Err(Stop::Assert.to_string())
            }
            Outcome::Trap(trap, at) => {
                detail += &format!("{trap} at program index {}", step_pc(&at));
                Err(b
                    .core_stop(trap, &at)
                    .map_or_else(|| trap.to_string(), |s| s.to_string()))
            }
            Outcome::Limit => {
                detail += &format!("step limit {}", self.args.max_steps);
                Err("step_limit".into())
            }
            Outcome::Contract(_) => {
                detail += "entry-zero contract violation";
                Err("entry_contract".into())
            }
            Outcome::Unclean(at) => {
                detail += &format!(
                    "unclean {}",
                    store(&b.store(&at), self.sub.program.vars.len())
                );
                Err("unclean".into())
            }
        };
        if success.is_none() {
            detail = format!("emu {dir:?}: {detail}");
        }
        Execution {
            success,
            outcome,
            output,
            detail,
            horizon,
        }
    }

    fn forward(&self, start: &State) -> Vec<Execution> {
        let mut runs = Vec::new();
        if self.args.engine != Engines::Emu {
            runs.push(self.mir(start.clone(), Dir::Forward));
        }
        if self.args.engine != Engines::Mir {
            runs.push(self.emu(start, Dir::Forward));
        }
        runs
    }

    pub fn check(&self, input: &[u32]) -> Option<Fault> {
        let n = self.sub.program.vars.len();
        let start = State::flat(n, input).expect("generated store width");
        let runs = self.forward(&start);
        let horizon = runs.iter().any(|r| r.horizon);
        let fault = |property, detail, replay_only| {
            Some(Fault {
                property,
                detail,
                result: runs[0].result(n, self.uses_memory),
                horizon,
                replay_only,
            })
        };
        if runs.iter().any(|r| is_resource_stop(&r.outcome)) {
            return fault(
                "stop",
                runs.iter()
                    .map(|r| r.detail(n))
                    .collect::<Vec<_>>()
                    .join("; "),
                true,
            );
        }
        if runs.len() == 2
            && (runs[0].outcome != runs[1].outcome
                || runs[0].output != runs[1].output
                || runs[0].horizon != runs[1].horizon)
        {
            return fault(
                "engine_mismatch",
                format!("forward: {}; {}", runs[0].detail(n), runs[1].detail(n)),
                true,
            );
        }
        if runs.iter().any(|r| r.outcome.is_err()) {
            let replay_only = runs.iter().any(|r| !is_run_line_outcome(&r.outcome));
            return fault(
                "stop",
                runs.iter()
                    .map(|r| r.detail(n))
                    .collect::<Vec<_>>()
                    .join("; "),
                replay_only,
            );
        }
        let entry = words(self.sub, input);
        for run in &runs {
            let end = run.outcome.as_ref().expect("forward completed").words();
            let exit = words(self.sub, &end);
            for clause in self.sub.clauses.iter().filter(|c| c.side == Side::Ensures) {
                if clause.holds(&entry, &exit) != Some(true) {
                    return fault(
                        "ensures",
                        format!("ensures {:?} failed; {}", clause.term, run.detail(n)),
                        false,
                    );
                }
            }
        }
        let mut backwards = Vec::new();
        for (i, forward) in runs.iter().enumerate() {
            let end = forward.outcome.as_ref().expect("forward completed");
            let backward = if self.args.engine == Engines::Emu || i == 1 {
                self.emu(end, Dir::Backward)
            } else {
                self.mir(end.clone(), Dir::Backward)
            };
            backwards.push(backward);
        }
        if backwards.iter().any(|r| is_resource_stop(&r.outcome)) {
            return fault(
                "stop",
                format!(
                    "backward: {}; forward: {}",
                    backwards
                        .iter()
                        .map(|r| r.detail(n))
                        .collect::<Vec<_>>()
                        .join("; "),
                    runs[0].detail(n)
                ),
                true,
            );
        }
        if backwards.len() == 2 && backwards[0].outcome != backwards[1].outcome {
            return fault(
                "engine_mismatch",
                format!(
                    "backward: {}; {}; forward: {}",
                    backwards[0].detail(n),
                    backwards[1].detail(n),
                    runs[0].detail(n)
                ),
                true,
            );
        }
        if !horizon {
            for backward in &backwards {
                if backward.outcome.as_ref() != Ok(&start) {
                    return fault(
                        "backward_identity",
                        format!(
                            "{}; expected {}; forward: {}",
                            backward.detail(n),
                            store(input, n),
                            runs[0].detail(n)
                        ),
                        false,
                    );
                }
            }
        } else {
            let want = Stop::Horizon.to_string();
            for backward in &backwards {
                if backward.outcome.as_ref().err().map(String::as_str) != Some(want.as_str()) {
                    return fault(
                        "horizon_backward",
                        format!(
                            "{}; expected stop {want}; forward: {}",
                            backward.detail(n),
                            runs[0].detail(n)
                        ),
                        true,
                    );
                }
            }
        }
        None
    }
}
