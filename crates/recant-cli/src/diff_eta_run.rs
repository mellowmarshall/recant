//! The runs of the differential η report ([`crate::diff_eta`]): each
//! algorithm lifted from its suite's IR (rustc's through the lifter's
//! gate, once per suite; clang's through `recant_lift::lift_clang`), and
//! each golden call run four times and profiled once more:
//!
//! - the R-MIR interpreter forward from the start store must end at the
//!   expected store (the native result in the output, every other
//!   variable as the lift's contract says, the stored words in memory),
//!   and backward from it must give the start back;
//! - the emulator, on the compiled PISA-T program, the same both ways;
//! - `recant profile`'s two counted runs (`crate::profile::watched_input`)
//!   must both reach their ends; their class counts are the call's.
//!
//! A call that breaks any of these fails the algorithm with its reason (a
//! lifter, backend or report bug: never a figure).

use crate::args::{Engine, RunOpts};
use crate::diff_eta::{Call, Entry, Form, Source};
use crate::exit::Exit;
use crate::profile::{self, Level};
use crate::profile_input::prepare_lifted;
use crate::profile_lifted::lifted_store;
use recant_backend::exec::Outcome;
use recant_emu::machine::Dir as EmuDir;
use recant_lift::clang_golden_rows::{scalar_start_and_expect, wrapped_start_and_expect};
use recant_lift::{Contract, Lifted};
use recant_mir::interp::run;
use recant_mir::ir::Dir;

/// The R-MIR fuel of a run (the lifter's: a lifted program calls no
/// procedure deeper).
pub const FUEL: u32 = recant_lift::wrap::FUEL;
/// The R-MIR loop budget of a run.
pub const BUDGET: u32 = 1 << 20;
/// The emulator's step limit of a run.
pub const STEPS: u64 = 4_000_000;

/// What the runs of one algorithm measured: its calls' counts, summed.
#[derive(Clone, Debug)]
pub struct Measured {
    /// The lift's contract.
    pub contract: Contract,
    /// The calls of each [`Source`], in its order.
    pub by_source: [usize; 3],
    /// The R-MIR counts, summed over the calls.
    pub rmir: Level,
    /// The PISA-T counts, summed over the calls.
    pub pisa: Level,
    /// The fewest and most PISA-T steps of one call.
    pub pisa_range: (u64, u64),
}

impl Measured {
    /// The number of calls.
    pub fn calls(&self) -> usize {
        self.by_source.iter().sum()
    }
}

/// What became of one algorithm.
#[derive(Clone, Debug)]
pub enum Fate {
    /// Lifted, and every call checked and counted.
    Ran(Box<Measured>),
    /// The lifter refused it, with its reason.
    Refused(String),
    /// A check failed: a bug, with its reason.
    Failed(String),
}

/// One algorithm and what became of it.
pub struct Row {
    /// The suite's name.
    pub suite: &'static str,
    /// Its language.
    pub lang: crate::diff_eta::Lang,
    /// The algorithm's name.
    pub name: String,
    /// What became of it.
    pub outcome: Fate,
}

/// The start and expected end stores of call `c` of `l`.
fn stores(form: Form, l: &Lifted, name: &str, c: &Call) -> Result<(Vec<u32>, Vec<u32>), String> {
    let wrap = |mem: &[u32]| wrapped_start_and_expect(l, name, &c.args, mem, &c.rets, &c.stored);
    match (form, c.rets.as_slice(), &l.memory) {
        (Form::Memory, _, _) => wrap(&c.mem),
        // `recant profile --store`'s reading: the arguments, then the
        // parameter arrays' words
        (Form::Params, _, Some(w)) => {
            let given = [c.args.as_slice(), &c.mem].concat();
            let start =
                lifted_store(l, name, Some(&given)).map_err(|x| format!("store: exit {x:?}"))?;
            wrap(&start[w.module.vars.len()..])
        }
        (_, [want], _) if c.mem.is_empty() && c.stored.is_empty() => {
            scalar_start_and_expect(l, name, &c.args, *want)
        }
        _ => Err(format!("{name}: a golden row the lift does not read")),
    }
}

/// Add `l`'s counts to `sum`.
fn add(sum: &mut Level, l: &Level) {
    for (s, n) in sum.classes.iter_mut().zip(l.classes) {
        *s += n;
    }
    sum.steps += l.steps;
}

/// The emulator's end of `b` from `store` in direction `dir`.
fn emulated(b: &recant_backend::Compiled, store: &[u32], dir: EmuDir) -> Result<Vec<u32>, String> {
    let m = b.try_load(store, dir).map_err(|e| format!("{e:?}"))?;
    match b.run(m, STEPS) {
        Outcome::Done(end) => Ok(end),
        other => Err(format!("{other:?}")),
    }
}

/// Run every call of `e`, lifted as `l`.
fn measure(e: &Entry, l: &Lifted) -> Result<Measured, String> {
    let (file, name) = (e.suite.file, e.name.as_str());
    let prepared = prepare_lifted(file, e.suite.ir, name, l, false)
        .map_err(|x| format!("prepare: exit {x:?}"))?;
    let checked = recant_mir::wf::check(&prepared.module).map_err(|es| format!("{es:?}"))?;
    let o = RunOpts {
        store: None,
        backward: false,
        engine: Engine::Mir,
        fuel: FUEL,
        budget: BUDGET,
        steps: STEPS,
    };
    let (mut rmir, mut pisa) = (Level::default(), Level::default());
    let (mut by_source, mut lo, mut hi) = ([0; 3], u64::MAX, 0);
    let mut cache = None;
    for (k, c) in e.calls.iter().enumerate() {
        let at = |why: String| format!("call {k} {:x?}: {why}", c.args);
        let (start, end) = stores(e.suite.form, l, name, c).map_err(at)?;
        let (p, code) = profile::watched_input(
            file,
            Some(name),
            &prepared,
            (&start, &[]),
            &[],
            &o,
            &mut (),
            &mut cache,
        )
        .map_err(|x| at(format!("profile: exit {x:?}")))?;
        if code != Exit::Ok || !p.rmir.finished() || !p.pisa.finished() {
            let why = format!("profile: {} / {}", p.rmir.outcome, p.pisa.outcome);
            return Err(at(why));
        }
        let mir = |d: Dir, from: &[u32]| {
            run(&checked, d, FUEL, BUDGET, from).map_err(|s| format!("stopped: {s}"))
        };
        let b = &cache.as_ref().expect("profiled above").1;
        let checks = [
            ("interpreter forward", mir(Dir::Forward, &start), &end),
            ("interpreter backward", mir(Dir::Backward, &end), &start),
            (
                "emulator forward",
                emulated(b, &start, EmuDir::Forward),
                &end,
            ),
            (
                "emulator backward",
                emulated(b, &end, EmuDir::Backward),
                &start,
            ),
        ];
        for (what, got, want) in checks {
            if got.as_ref() != Ok(want) {
                return Err(at(format!("{what}: {got:x?}, want {want:x?}")));
            }
        }
        add(&mut rmir, &p.rmir);
        add(&mut pisa, &p.pisa);
        lo = lo.min(p.pisa.steps);
        hi = hi.max(p.pisa.steps);
        by_source[c.source as usize] += 1;
    }
    Ok(Measured {
        contract: l.contract,
        by_source,
        rmir,
        pisa,
        pisa_range: (lo, hi),
    })
}

/// Lift and run every algorithm of `entries`, each on one helper of
/// `recant_meter::par`, in their order. A suite whose rustc IR the gate
/// refuses fails every algorithm of it.
pub fn rows(entries: &[Entry]) -> Vec<Row> {
    let rust = entries
        .iter()
        .find(|e| e.suite.form == Form::Rust)
        .map(|e| recant_lift::gate(e.suite.ir).map_err(|(l, why)| format!("line {l}: {why}")));
    recant_meter::par::each(entries, |e| {
        let lifted = match (e.suite.form, &rust) {
            (Form::Rust, Some(Ok(g))) => recant_lift::lift_gated(g, &e.name),
            (Form::Rust, Some(Err(why))) => {
                return row(e, Fate::Failed(format!("the gate: {why}")));
            }
            _ => recant_lift::lift_clang(e.suite.ir, &e.name),
        };
        let outcome = match lifted {
            Err(why) => Fate::Refused(why.to_string()),
            Ok(l) => match measure(e, &l) {
                Ok(m) => Fate::Ran(Box::new(m)),
                Err(why) => Fate::Failed(why),
            },
        };
        row(e, outcome)
    })
}

/// The row of `e`.
fn row(e: &Entry, outcome: Fate) -> Row {
    Row {
        suite: e.suite.name,
        lang: e.suite.lang,
        name: e.name.clone(),
        outcome,
    }
}

/// The source of each index of [`Measured::by_source`].
pub const SOURCES: [Source; 3] = [Source::Published, Source::Edge, Source::Golden];
