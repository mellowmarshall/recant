//! The worst-case event counts (#390; `recant_mir::cost`) against measured
//! runs: on every example's run lines and on seeded runs of every lifted
//! program `energy.lock` holds, each run forward, then backward from the
//! store it ends with and backward from a seeded store, each activation's
//! events, counted from the R-MIR interpreter's own steps, are at most its
//! procedure's worst case, the steps add up to the interpreter's meter,
//! and a finished forward run of a program with one path takes exactly
//! the worst case. The loops among them are bounded by the loop rules
//! (#394; `cost_loops` meets each rule's bound and refutes a near miss of
//! each).

use recant_cli::energy_programs::{Costed, LIFTED, examples, functions, ir, native};
use recant_mir::cost::{Events, ProcId, worst_in};
use recant_mir::interp::{Ran, State, run_seen};
use recant_mir::ir::{Dir, Expr, Link};
use recant_mir::wf;
use std::path::Path;

/// The repository root.
pub(crate) fn root() -> &'static Path {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
}

/// What one run did: each activation's events (its callees' included),
/// in the order they ended (`main` last), and the store it ended with.
pub(crate) struct Measured {
    pub(crate) activations: Vec<(ProcId, Events)>,
    pub(crate) end: Option<State>,
}

/// Run `c` in direction `dir` from `start`, counting each step's events
/// by the activation it runs in (`Seen::depth`), and check that they add
/// up to the interpreter's own count (`recant_meter::Unit::Interp`).
pub(crate) fn measure(c: &Costed, dir: Dir, start: State, fuel: u32, budget: u32) -> Measured {
    let checked = wf::check(&c.module).expect("well formed");
    let mut frames: Vec<(ProcId, Events)> = vec![(None, Events::default())];
    let mut done = Vec::new();
    let mut total = Events::default();
    let (r, work) = recant_meter::measure(|| {
        run_seen(&checked, dir, fuel, budget, start, |s| {
            while frames.len() > s.depth + 1 {
                let f = frames.pop().expect("a frame");
                let caller = frames.last_mut().expect("its caller");
                caller.1 = caller.1.plus(f.1);
                done.push(f);
            }
            if frames.len() < s.depth + 1 {
                frames.push((s.proc, Events::default()));
            }
            let e = match s.ran {
                Ran::Instr(i) => Events::of(i),
                Ran::End(_) => Events::end(),
            };
            total = total.plus(e);
            let top = frames.last_mut().expect("a frame");
            top.1 = top.1.plus(e);
        })
    });
    while let Some(f) = frames.pop() {
        if let Some(caller) = frames.last_mut() {
            caller.1 = caller.1.plus(f.1);
        }
        done.push(f);
    }
    assert_eq!(
        total.steps(),
        work.get(recant_meter::Unit::Interp),
        "{}: the steps add up",
        c.id
    );
    Measured {
        activations: done,
        end: r.ok(),
    }
}

/// Does every procedure of `c` have one path (no conditional jump on
/// anything but a literal)?
fn one_path(c: &Costed) -> bool {
    let m = &c.module;
    std::iter::once(&m.main).chain(&m.procs).all(|p| {
        p.blocks
            .iter()
            .all(|b| !matches!(&b.tail, Link::Fork(f) if !matches!(f.cond, Expr::Lit(_))))
    })
}

/// Check one run against `c`'s worst cases; `true` when the run took
/// `main`'s worst case exactly. A finished forward run of a program with
/// one path must.
fn holds(c: &Costed, m: &Measured, dir: Dir) -> bool {
    for (p, e) in &m.activations {
        if let Ok(w) = c.costs.of(*p) {
            assert!(
                e.within(*w),
                "{} {p:?} {dir:?}: measured {e:?} over the worst case {w:?}",
                c.id
            );
        }
    }
    let main = m.activations.last().expect("main").1;
    // main runs in `dir`: within that direction's own worst case too
    if let Ok(w) = worst_in(&c.module, &c.costs, None, dir) {
        assert!(
            main.within(w),
            "{} {dir:?}: measured {main:?} over the {dir:?} worst case {w:?}",
            c.id
        );
    }
    let exact = c.costs.main.as_ref().is_ok_and(|w| *w == main);
    if dir == Dir::Forward && m.end.is_some() && one_path(c) && c.costs.main.is_ok() {
        assert!(
            exact,
            "{}: one path, and the run took {main:?}, not {:?}",
            c.id, c.costs.main
        );
    }
    exact
}

/// The forward runs checked, the backward ones, and the runs (either way)
/// at main's worst case.
#[derive(Default, Debug)]
struct Tally {
    runs: usize,
    exact: usize,
    backward: usize,
}

impl Tally {
    /// Check `c` forward from `start`, backward from where that run ends
    /// (when it finishes), and backward from `seeded`.
    fn check(&mut self, c: &Costed, start: State, seeded: State, fuel: u32, budget: u32) {
        let fwd = measure(c, Dir::Forward, start, fuel, budget);
        self.exact += usize::from(holds(c, &fwd, Dir::Forward));
        let mut back = vec![seeded];
        back.extend(fwd.end.clone());
        for s in back {
            let m = measure(c, Dir::Backward, s, fuel, budget);
            self.exact += usize::from(holds(c, &m, Dir::Backward));
            self.backward += 1;
        }
        self.runs += 1;
    }
}

/// Programs of this test's own: a backward run that passes blocks a
/// literal cuts off forward (an uncall of an `if 1`), the loop rules'
/// bounds and near misses (`cost_loops`), and the recursion rule's
/// (`cost_recur`, `cost_recur_tight`).
pub(crate) const FIXTURES: [&str; 15] = [
    "crates/recant-cli/tests/cost/uncall_literal_if.rc",
    "crates/recant-cli/tests/cost/step_order.rc",
    "crates/recant-cli/tests/cost/count_to.rc",
    "crates/recant-cli/tests/cost/count_late.rc",
    "crates/recant-cli/tests/cost/step_split.rc",
    "crates/recant-cli/tests/cost/step_even.rc",
    "crates/recant-cli/tests/cost/step_moving.rc",
    "crates/recant-cli/tests/cost/call_bump.rc",
    "crates/recant-cli/tests/cost/uncall_bump.rc",
    "crates/recant-cli/tests/cost/step_exch.rc",
    "crates/recant-cli/tests/cost/count_call.rc",
    "crates/recant-cli/tests/cost/rec_down.rc",
    "crates/recant-cli/tests/cost/base_heavy.rc",
    "crates/recant-cli/tests/cost/arm_heavy.rc",
    "crates/recant-cli/tests/cost/rec_back_heavy.rc",
];

#[test]
fn worst_cases_cover_every_example_run() {
    let (mut t, mut bounded) = (Tally::default(), 0);
    let mut seed = seeds(1).into_iter().flatten().cycle();
    let mut ids = examples(root()).expect("the examples");
    ids.extend(FIXTURES.map(String::from));
    for id in ids {
        let Some(c) = native(&id, &root().join(&id)).expect("readable") else {
            continue;
        };
        bounded += usize::from(c.costs.main.is_ok());
        if id == FIXTURES[0] {
            // the else arm's six updates, which only the backward run takes
            assert_eq!(c.costs.main.as_ref().map(|e| e.0[0]), Ok(6), "{id}");
        }
        let src = &c.source.as_ref().expect("native").0;
        let n = c.module.vars.len();
        for run in recant_syntax::runs::runs(src).expect("run lines") {
            let start = State::flat(n, &run.start).expect("a store");
            let words: Vec<u32> = run.start.iter().map(|_| seed.next().unwrap_or(0)).collect();
            let seeded = State::flat(n, &words).expect("a store");
            t.check(&c, start, seeded, run.fuel, run.budget);
        }
    }
    eprintln!("examples: {t:?}; {bounded} programs bounded");
    assert!(
        t.runs >= 46 && t.backward >= 75 && t.exact >= 51 && bounded >= 24,
        "{t:?} {bounded}"
    );
}

/// Seeded argument words: the edges, then a fixed xorshift.
pub(crate) fn seeds(n: usize) -> Vec<Vec<u32>> {
    let mut x = 0x9e37_79b9u32;
    let mut word = || {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        x
    };
    let mut out = vec![vec![0; n], vec![u32::MAX; n], vec![1; n]];
    out.extend((0..5).map(|_| (0..n).map(|_| word()).collect()));
    out
}

#[test]
#[ignore = "tier2"]
fn tier2_worst_cases_cover_seeded_runs_of_every_lifted_program() {
    let _budget = recant_meter_budgets::budget!();
    let (mut programs, mut bounded, mut t) = (0, 0, Tally::default());
    for (source, name) in LIFTED {
        let text = ir(root(), source, name).expect("rustc emits the IR");
        let Ok(gated) = recant_lift::gate(&text) else {
            continue;
        };
        for f in functions(&text, name) {
            let Ok(l) = recant_lift::lift_gated(&gated, &f) else {
                continue;
            };
            let wrapped = l.memory.clone();
            let module = wrapped
                .as_ref()
                .map_or(l.module.clone(), |w| w.module.clone());
            let c = Costed::new(format!("{source}@{f}"), module, None);
            let n = c.module.vars.len();
            let ints = l.inputs.len() - wrapped.as_ref().map_or(0, |w| w.inputs.len());
            let all = seeds(ints);
            for (k, args) in all.iter().enumerate() {
                let mut words = match &wrapped {
                    Some(w) => w.store(&l, args),
                    None => l.store(args),
                };
                if let Some(w) = &wrapped {
                    words.extend(args.iter().cycle().take(w.msize() as usize));
                    words.resize(n + w.msize() as usize, 7);
                }
                // a seeded store for the backward run: another seed's
                // words in every variable
                let other = &all[(k + 3) % all.len()];
                let back: Vec<u32> = (0..words.len())
                    .map(|i| other.get(i % other.len().max(1)).copied().unwrap_or(5))
                    .collect();
                let start = State::flat(n, &words).expect("a store");
                let seeded = State::flat(n, &back).expect("a store");
                t.check(
                    &c,
                    start,
                    seeded,
                    recant_lift::FUEL,
                    recant_syntax::runs::DEFAULT_BUDGET,
                );
            }
            programs += 1;
            bounded += usize::from(c.costs.main.is_ok());
        }
    }
    eprintln!("lifted: {programs} programs, {bounded} bounded; {t:?}");
    // the lifter's unrolled loops and iteration marks are bounded, and so
    // are its in-place loops, by their iteration counters (the loop rules)
    assert!(
        programs >= 85 && bounded >= 85 && t.exact * 2 >= t.runs,
        "{programs} {bounded} {t:?}"
    );
}
