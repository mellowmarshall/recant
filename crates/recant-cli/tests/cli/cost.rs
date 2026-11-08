//! The worst-case event counts (#390; `recant_mir::cost`) against measured
//! runs: on every example's run lines and on seeded runs of every lifted
//! program `energy.lock` holds, each activation's events, counted from the
//! R-MIR interpreter's own steps, are at most its procedure's worst case,
//! the steps add up to the interpreter's meter, and a finished run of a
//! program with one path takes exactly the worst case.

use recant_cli::energy_programs::{Costed, LIFTED, examples, functions, ir, native};
use recant_mir::cost::{Events, ProcId};
use recant_mir::interp::{Ran, State, run_seen};
use recant_mir::ir::{Dir, Expr, Link};
use recant_mir::wf;
use std::path::Path;

/// The repository root.
fn root() -> &'static Path {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
}

/// What one run did: each activation's events (its callees' included),
/// in the order they ended (`main` last), and whether it finished.
struct Measured {
    activations: Vec<(ProcId, Events)>,
    finished: bool,
}

/// Run `c` forward from `start`, counting each step's events by the
/// activation it runs in (`Seen::depth`), and check that they add up to
/// the interpreter's own count (`recant_meter::Unit::Interp`).
fn measure(c: &Costed, start: State, fuel: u32, budget: u32) -> Measured {
    let checked = wf::check(&c.module).expect("well formed");
    let mut frames: Vec<(ProcId, Events)> = vec![(None, Events::default())];
    let mut done = Vec::new();
    let mut total = Events::default();
    let (r, work) = recant_meter::measure(|| {
        run_seen(&checked, Dir::Forward, fuel, budget, start, |s| {
            while frames.len() > s.depth + 1 {
                let f = frames.pop().expect("a frame");
                frames.last_mut().expect("its caller").1 =
                    frames.last().expect("caller").1.plus(f.1);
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
        finished: r.is_ok(),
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
/// `main`'s worst case exactly.
fn holds(c: &Costed, m: &Measured) -> bool {
    for (p, e) in &m.activations {
        if let Ok(w) = c.costs.of(*p) {
            assert!(
                e.within(*w),
                "{} {p:?}: measured {e:?} over the worst case {w:?}",
                c.id
            );
        }
    }
    let main = m.activations.last().expect("main").1;
    let exact = c.costs.main.as_ref().is_ok_and(|w| *w == main);
    if m.finished && one_path(c) && c.costs.main.is_ok() {
        assert!(
            exact,
            "{}: one path, and the run took {main:?}, not {:?}",
            c.id, c.costs.main
        );
    }
    exact
}

#[test]
fn worst_cases_cover_every_example_run() {
    let (mut runs, mut exact, mut bounded) = (0, 0, 0);
    for id in examples(root()).expect("the examples") {
        let Some(c) = native(&id, &root().join(&id)).expect("readable") else {
            continue;
        };
        bounded += usize::from(c.costs.main.is_ok());
        let src = &c.source.as_ref().expect("native").0;
        for run in recant_syntax::runs::runs(src).expect("run lines") {
            let start = State::flat(c.module.vars.len(), &run.start).expect("a store");
            exact += usize::from(holds(&c, &measure(&c, start, run.fuel, run.budget)));
            runs += 1;
        }
    }
    eprintln!("examples: {runs} runs, {exact} at main's worst case; {bounded} programs bounded");
    assert!(
        runs >= 39 && exact >= 17 && bounded >= 14,
        "{runs} {exact} {bounded}"
    );
}

/// Seeded argument words: the edges, then a fixed xorshift.
fn seeds(n: usize) -> Vec<Vec<u32>> {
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
    let _budget = recant_meter::budget!();
    let (mut programs, mut runs, mut exact) = (0, 0, 0);
    for (source, name) in LIFTED {
        let text = ir(root(), source, name).expect("rustc emits the IR");
        for f in functions(&text, name) {
            let Ok(l) = recant_lift::lift(&text, &f) else {
                continue;
            };
            let wrapped = l.memory.clone();
            let module = wrapped
                .as_ref()
                .map_or(l.module.clone(), |w| w.module.clone());
            let c = Costed::new(format!("{source}@{f}"), module, None);
            let ints = l.inputs.len() - wrapped.as_ref().map_or(0, |w| w.inputs.len());
            for args in seeds(ints) {
                let mut words = match &wrapped {
                    Some(w) => w.store(&l, &args),
                    None => l.store(&args),
                };
                if let Some(w) = &wrapped {
                    words.extend(args.iter().cycle().take(w.msize() as usize));
                    words.resize(c.module.vars.len() + w.msize() as usize, 7);
                }
                let start = State::flat(c.module.vars.len(), &words).expect("a store");
                let budget = recant_syntax::runs::DEFAULT_BUDGET;
                exact += usize::from(holds(&c, &measure(&c, start, recant_lift::FUEL, budget)));
                runs += 1;
            }
            programs += 1;
        }
    }
    eprintln!("lifted: {programs} programs, {runs} runs, {exact} at main's worst case");
    assert!(
        programs >= 80 && exact * 2 >= runs,
        "{programs} {runs} {exact}"
    );
}
