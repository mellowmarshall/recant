use super::exec::Limits;
use crate::args::Engine;
use recant_backend::Compiled;
use recant_backend::exec::Outcome;
use recant_emu::isa::Instr as Pisa;
use recant_emu::machine::Dir as EmuDir;
use recant_emu::trace::step_pc;
use recant_mir::interp::{Ran, State, Streams, run_seen_io};
use recant_mir::invert::Oriented;
use recant_mir::ir::{Dir, FlagOp};
use recant_mir::wf::Checked;

pub(super) struct Went {
    pub(super) words: Vec<u32>,
    pub(super) output: Vec<u32>,
    pub(super) steps: u64,
    pub(super) burns: u64,
}

pub(super) fn name(e: Engine) -> &'static str {
    match e {
        Engine::Mir => "mir",
        Engine::Emu => "emu",
        Engine::Native => "native",
    }
}

pub(super) fn parse(text: &str) -> Option<Engine> {
    match text {
        "mir" => Some(Engine::Mir),
        "emu" => Some(Engine::Emu),
        _ => None,
    }
}

pub(super) fn unit(e: Engine) -> &'static str {
    match e {
        Engine::Mir | Engine::Native => "steps",
        Engine::Emu => "instructions",
    }
}

pub(super) fn compile(c: &Checked, msize: usize) -> Result<Compiled, String> {
    recant_backend::compile_mem(c, msize as u32).map_err(|e| format!("compile: {e}"))
}

pub(super) struct Runner<'a> {
    checked: &'a Checked<'a>,
    compiled: Option<Compiled>,
    limits: Limits,
}

impl<'a> Runner<'a> {
    pub(super) fn new(
        checked: &'a Checked<'a>,
        msize: usize,
        limits: Limits,
    ) -> Result<Runner<'a>, String> {
        let compiled = match limits.engine {
            Engine::Mir | Engine::Native => None,
            Engine::Emu => Some(compile(checked, msize)?),
        };
        Ok(Runner {
            checked,
            compiled,
            limits,
        })
    }

    pub(super) fn go(&self, words: &[u32], dir: Dir) -> Result<Went, String> {
        match &self.compiled {
            None => self.mir(words, dir),
            Some(b) => self.emu(b, words, dir),
        }
    }

    fn mir(&self, words: &[u32], dir: Dir) -> Result<Went, String> {
        let vars = self.checked.module().vars.len();
        let start = State::flat(vars, words).ok_or("the store does not fit")?;
        let mut streams = Streams {
            input: Default::default(),
            output: Vec::new(),
        };
        let (mut steps, mut burns) = (0u64, 0u64);
        let budget = (self.limits.fuel, self.limits.budget);
        let end = run_seen_io(self.checked, dir, budget, start, &mut streams, |s| {
            steps += 1;
            if let Ran::Instr(Oriented::Flag {
                op: FlagOp::Burn, ..
            }) = s.ran
            {
                burns += 1;
            }
        })
        .map_err(|stop| format!("stop {}", stop.name()))?;
        Ok(Went {
            words: end.words(),
            output: streams.output,
            steps,
            burns,
        })
    }

    fn emu(&self, b: &Compiled, words: &[u32], dir: Dir) -> Result<Went, String> {
        let edir = match dir {
            Dir::Forward => EmuDir::Forward,
            Dir::Backward => EmuDir::Backward,
        };
        let start = b
            .try_load(words, edir)
            .map_err(|e| format!("the store breaks the entry contract: {e}"))?;
        let (mut steps, mut burns, mut output) = (0u64, 0u64, Vec::new());
        let seen = |m: &recant_emu::machine::Machine| {
            steps += 1;
            let at = m.prog.get(step_pc(m) as usize).copied();
            if let Some(Pisa::Burn { .. }) = at.map(recant_emu::encoding::decode) {
                burns += 1;
            }
        };
        let limit = self.limits.steps;
        let run = b.run_observed(start, limit, seen, |m| output.clone_from(&m.output));
        let words = match run {
            Outcome::Done(ws) => ws,
            Outcome::Assert(_) => return Err("stop SAssert".into()),
            Outcome::Trap(t, m) => {
                return Err(match b.core_stop(t, &m) {
                    Some(why) => format!("stop {}", why.name()),
                    None => format!("trap {t} at program index {}", step_pc(&m)),
                });
            }
            Outcome::Contract(_) => return Err("the backward run broke the entry contract".into()),
            Outcome::Unclean(_) => return Err("unclean finish (a compiler bug)".into()),
            Outcome::Limit => return Err(format!("limit {limit} steps")),
        };
        Ok(Went {
            words,
            output,
            steps,
            burns,
        })
    }
}
