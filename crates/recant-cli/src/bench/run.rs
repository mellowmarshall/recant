use super::args::Args;
use crate::args::Engine;
use crate::stages;
use recant_backend::Compiled;
use recant_backend::exec::Outcome;
use recant_backend::regs::Home;
use recant_emu::encoding::decode;
use recant_emu::isa::Instr;
use recant_emu::machine::{Dir as EmuDir, Machine};
use recant_emu::trace::step_pc;
use recant_meter::{Unit, measure};
use recant_mir::interp::{Ran, State, Streams, run_seen_io};
use recant_mir::invert::Oriented;
use recant_mir::ir::{Dir, FlagOp};
use recant_mir::wf::Checked;

#[doc = "The deterministic counts of one verified execution."]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    #[doc = "Forward steps (R-MIR) or cycles (PISA-T)."]
    pub forward: u64,
    #[doc = "Backward steps or cycles; 0 without `--round-trip`."]
    pub backward: u64,
    #[doc = "Burn steps executed."]
    pub burns: u64,
    #[doc = "PISA-T program words."]
    pub code_words: u64,
    #[doc = "Most temporary registers named at once."]
    pub ancillas: u32,
    #[doc = "Frame words: spilled variables and temporary slots."]
    pub spills: u32,
}

impl Counts {
    #[doc = "Forward plus backward."]
    pub fn total(&self) -> u64 {
        self.forward + self.backward
    }
}

#[doc = "One execution's final forward store, output and counts."]
pub struct Pass {
    pub forward: Vec<u32>,
    pub output: Vec<u32>,
    pub counts: Counts,
}

struct Leg {
    end: Result<State, String>,
    output: Vec<u32>,
    steps: u64,
    burns: u64,
    ancillas: u32,
}

#[doc = "One variant of the program on one engine, compiled once."]
pub struct Bench<'a, 'm> {
    c: &'a Checked<'m>,
    emu: Option<Compiled>,
    a: &'a Args,
    start: Vec<u32>,
}

impl<'a, 'm> Bench<'a, 'm> {
    pub fn new(
        c: &'a Checked<'m>,
        engine: Engine,
        a: &'a Args,
        start: Vec<u32>,
    ) -> Result<Self, crate::exit::Exit> {
        let emu = match engine {
            Engine::Mir | Engine::Native => None,
            Engine::Emu => {
                let msize = (start.len() - c.module().vars.len()) as u32;
                Some(stages::build_mem(c, msize)?)
            }
        };
        Ok(Bench { c, emu, a, start })
    }

    #[doc = "Run once forward, then backward with `--round-trip`; `Err` says why the run fails."]
    pub fn exec(&self) -> Result<Pass, String> {
        let n = self.c.module().vars.len();
        let start = State::flat(n, &self.start).ok_or("the store is narrower than the program")?;
        let fwd = self.leg(start, Dir::Forward, &self.a.input);
        let end = fwd.end.map_err(|s| format!("forward: {s}"))?;
        let mut counts = Counts {
            forward: fwd.steps,
            burns: fwd.burns,
            ancillas: fwd.ancillas,
            ..Counts::default()
        };
        if let Some(b) = &self.emu {
            counts.code_words = b.program.machine.prog.len() as u64;
            counts.spills = b.layout.frame();
        }
        let forward = end.words();
        if self.a.round_trip {
            let back = self.leg(end, Dir::Backward, &[]);
            let restored = back.end.map_err(|s| format!("backward: {s}"))?.words();
            if restored != self.start {
                return Err(format!(
                    "round-trip: backward ends at {restored:?}, not the start store {:?}",
                    self.start
                ));
            }
            counts.backward = back.steps;
            counts.burns += back.burns;
            counts.ancillas = counts.ancillas.max(back.ancillas);
        }
        Ok(Pass {
            forward,
            output: fwd.output,
            counts,
        })
    }

    fn leg(&self, start: State, dir: Dir, input: &[u32]) -> Leg {
        match &self.emu {
            None => self.mir(start, dir, input),
            Some(b) => emu(b, &start, dir, input, self.a.steps),
        }
    }

    fn mir(&self, start: State, dir: Dir, input: &[u32]) -> Leg {
        let mut streams = Streams {
            input: input.iter().copied().collect(),
            output: Vec::new(),
        };
        let mut burns = 0;
        let budget = (self.a.fuel, self.a.budget);
        let (end, work) = measure(|| {
            run_seen_io(self.c, dir, budget, start, &mut streams, |s| {
                if matches!(
                    s.ran,
                    Ran::Instr(Oriented::Flag {
                        op: FlagOp::Burn | FlagOp::Unburn,
                        ..
                    })
                ) {
                    burns += 1;
                }
            })
        });
        Leg {
            end: end.map_err(|s| format!("stop {}", s.name())),
            output: streams.output,
            steps: work.get(Unit::Interp),
            burns,
            ancillas: 0,
        }
    }
}

fn emu(b: &Compiled, start: &State, dir: Dir, input: &[u32], limit: u64) -> Leg {
    let mut leg = Leg {
        end: Err(String::new()),
        output: Vec::new(),
        steps: 0,
        burns: 0,
        ancillas: 0,
    };
    let machine = match load(b, start, dir) {
        Ok(mut m) => {
            m.input.extend(input);
            m
        }
        Err(why) => {
            leg.end = Err(why);
            return leg;
        }
    };
    let l = b.layout;
    let temps = l.first_temp()..l.first_temp() + l.temp_regs();
    let mut parks = Vec::new();
    let (out, work) = measure(|| {
        b.run_observed(
            machine,
            limit,
            |m| {
                let i = m.prog.get(step_pc(m) as usize).map(|w| decode(*w));
                let Some(i) = i else { return };
                leg.burns += u64::from(matches!(i, Instr::Burn { .. }));
                for r in i.operands().into_iter().map(|r| r.bits()) {
                    if temps.contains(&r) {
                        leg.ancillas = leg.ancillas.max(r - temps.start + 1);
                    }
                }
            },
            |m| {
                leg.output.clone_from(&m.output);
                parks = b.parks(m);
            },
        )
    });
    leg.steps = work.get(Unit::Emu);
    leg.end = match out {
        Outcome::Done(ws) => State::flat(start.vars.len(), &ws)
            .map(|mut s| {
                for (cell, park) in s.vars.iter_mut().zip(parks) {
                    cell.park = park;
                }
                s
            })
            .ok_or_else(|| "the emulator store is narrower than the program".into()),
        other => Err(stages::emulated(b, other, limit).0),
    };
    leg
}

fn load(b: &Compiled, start: &State, dir: Dir) -> Result<Machine, String> {
    let d = match dir {
        Dir::Forward => EmuDir::Forward,
        Dir::Backward => EmuDir::Backward,
    };
    let mut m = b
        .try_load(&start.words(), d)
        .map_err(|e| format!("the start store breaks the entry contract: {e}"))?;
    for (i, cell) in start.vars.iter().enumerate() {
        if let Home::Reg(r) = b.layout.home(i) {
            m.set_park(r, cell.park.map_or(0, |z| if z { 2 } else { 1 }));
        }
    }
    Ok(m)
}
