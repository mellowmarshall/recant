//! The core segments chained into whole runs, against the examples' stated
//! results and the R-MIR interpreter. `lower-sim` proves one segment at a
//! time and argues the rest (crate README, Slice 5: the composition, and
//! how fuel and budget agree). This test runs that argument: a driver goes
//! from cut point to cut point, the solver evaluates each segment
//! (`core_seg`) on the words the run has there, and the driver keeps the
//! loop frames, the fuel and the budgets as core.bend's `exec` defines
//! them: a loop's body and return body run with one unit of fuel less, a
//! loop's budget is the run's for a loop of the body outside every loop,
//! else the fuel there; a call runs its callee with one unit less and a
//! budget equal to that fuel; `SFuel` stops a body that starts with no fuel
//! and a loop that must return to its top with no budget left. Needs Z3.

use crate::support::{EXAMPLE_PROCEDURES, RUN_LINES, as_main, examples, solved, targets};
use recant_mir::interp::run;
use recant_mir::ir::Dir;
use recant_mir::wf;
use recant_smt::core_exec::Out;
use recant_smt::core_seg::{Called, Calls, Cut, Exit, Role, Start};
use recant_smt::core_terms::{self, Core, Stmt, inv};
use recant_smt::machine::{self, Code, first};
use recant_smt::model::{Response, Val, responses};
use recant_smt::smtlib::{Script, Sort, lit};
use recant_syntax::runs::Outcome as Run;

/// The solver's values of `names` in `s`.
fn values(s: &Script, names: &[String]) -> Vec<Val> {
    let q = format!(
        "{}(check-sat)\n(get-value ({}))\n",
        s.text(),
        names.join(" ")
    );
    let ans = solved(&q).unwrap_or_else(|e| panic!("{e}"));
    match responses(&ans.stdout).expect("answers").as_slice() {
        [Response::Status(sat), Response::Values(v)] if sat == "sat" => {
            v.iter().map(|(_, x)| *x).collect()
        }
        other => panic!("{other:?}"),
    }
}

fn word(v: Val) -> u32 {
    match v {
        Val::Bv(w) => w as u32,
        Val::Bool(_) => panic!("a word"),
    }
}

/// A call made while a segment is encoded: its words are evaluated, the
/// callee runs whole (by the driver), and its outcome is a constant.
struct Driver<'c> {
    core: &'c Core,
    /// The fuel and budget a call made here runs its callee with.
    fuel: u32,
}

impl Calls for Driver<'_> {
    fn call(&mut self, s: &mut Script, uncall: bool, proc: usize, args: &Out) -> Called {
        let names: Vec<String> = args
            .store
            .iter()
            .map(|a| s.define("a", Sort::Bv(32), a))
            .collect();
        let ws: Vec<u32> = values(s, &names).into_iter().map(word).collect();
        let body = match uncall {
            true => inv(&self.core.procs[proc]),
            false => self.core.procs[proc].clone(),
        };
        let r = drive(self.core, &body, (self.fuel, self.fuel), ws.clone());
        let (ok, stop, store) = match &r {
            Run::Ok(end) => (true, Code::Assert, end.clone()),
            Run::Stop(why) => (
                false,
                *Code::ALL.iter().find(|c| c.name() == why).expect("a stop"),
                ws,
            ),
        };
        let out = Out::start(store.iter().map(|w| lit(32, u64::from(*w))).collect());
        Called {
            out: Out {
                ok: ok.to_string(),
                stop: stop.lit(),
                ..out
            },
        }
    }
}

/// A loop the run is in: its budget left.
struct Frame {
    left: u32,
}

/// The run of `term` of `core` with fuel and budget `(fuel, budget)` from
/// `start`, segment by segment.
fn drive(core: &Core, term: &Stmt, (fuel, budget): (u32, u32), start: Vec<u32>) -> Run {
    if fuel == 0 {
        return Run::Stop("SFuel".to_string());
    }
    let cut = Cut::of(term);
    let mut frames: Vec<Frame> = Vec::new();
    let (mut at, mut words) = (Start::Begin, start);
    loop {
        let entering = matches!(&at, Start::Top(_, first) if first == "true");
        let inside = frames.len() as u32 + u32::from(entering);
        let here = fuel.saturating_sub(inside);
        let mut s = Script::new();
        let ws: Vec<String> = words.iter().map(|w| lit(32, u64::from(*w))).collect();
        let mut calls = Driver {
            core,
            fuel: here.saturating_sub(1),
        };
        let ran = cut
            .run(&mut s, &mut calls, &at, &Out::start(ws))
            .expect("a segment");
        // a join's or a top's checks come first, before the fuel check
        let k = match &at {
            Start::Join(..) | Start::Top(..) => 2,
            _ => 0,
        };
        let mut names = Vec::new();
        for evs in [&ran.events[..k], &ran.events[k..]] {
            let (stop, code) = first(evs);
            names.push(s.define("e", Sort::Bool, &stop));
            names.push(s.define("e", machine::CODE, &code));
        }
        for (g, _, w) in &ran.exits {
            names.push(s.define("e", Sort::Bool, g));
            names.extend(w.store.iter().map(|x| s.define("e", Sort::Bv(32), x)));
        }
        let v = values(&s, &names);
        let stopped = |i: usize| match (v[i], v[i + 1]) {
            (Val::Bool(true), Val::Bv(c)) => Some(
                Code::of(u64::try_from(c).expect("a code"))
                    .expect("a code")
                    .name()
                    .to_string(),
            ),
            _ => None,
        };
        if let Some(why) = stopped(0) {
            return Run::Stop(why);
        }
        if entering {
            let budget = match frames.is_empty() {
                true => budget,
                false => fuel - frames.len() as u32,
            };
            frames.push(Frame { left: budget });
            if here == 0 {
                return Run::Stop("SFuel".to_string());
            }
        }
        if let Some(why) = stopped(2) {
            return Run::Stop(why);
        }
        let mut i = 4;
        let mut next = None;
        for (_, exit, w) in &ran.exits {
            if v[i] == Val::Bool(true) {
                next = Some((
                    *exit,
                    v[i + 1..i + 1 + w.store.len()]
                        .iter()
                        .map(|x| word(*x))
                        .collect(),
                ));
            }
            i += 1 + w.store.len();
        }
        let (exit, ws): (Exit, Vec<u32>) = next.expect("one exit is taken");
        words = ws;
        at = match exit {
            Exit::End => return Run::Ok(words),
            Exit::At(f, Role::ThenIn) => Start::Arm(f.k, true),
            Exit::At(f, Role::ElseIn) => Start::Arm(f.k, false),
            Exit::At(f, Role::ThenOut) => Start::Join(f.k, "true".to_string()),
            Exit::At(f, Role::ElseOut) => Start::Join(f.k, "false".to_string()),
            Exit::At(f, Role::Entry) => Start::Top(f.k, "true".to_string()),
            Exit::At(f, Role::Back) => Start::Top(f.k, "false".to_string()),
            Exit::At(f, Role::Out) => {
                frames.pop();
                Start::Out(f.k)
            }
            Exit::At(f, Role::Ret) => match frames.last_mut() {
                Some(l) if l.left > 0 => {
                    l.left -= 1;
                    Start::Ret(f.k)
                }
                _ => return Run::Stop("SFuel".to_string()),
            },
        };
    }
}

/// Chained segments give every example's stated result (which Bend 2
/// checks), and the inverse after each finished run gives its start back.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn chained_segments_give_the_stated_results() {
    // every run line, then the runs at once (#222)
    let mut lines = Vec::new();
    for ex in examples() {
        let t = recant_syntax::lower::lower(&ex.program).expect("lowered");
        let core = core_terms::read(&t).expect("read");
        lines.extend(
            ex.runs
                .iter()
                .map(|r| (ex.file.clone(), core.clone(), r.clone())),
        );
    }
    let got = recant_smt::cert_par::each(&lines, |(file, core, r)| {
        let fb = (r.fuel, r.budget);
        let got = drive(core, &core.main, fb, r.start.clone());
        assert_eq!(got, r.want, "{file} from {:?}", r.start);
        if let Run::Ok(end) = &got {
            let back = drive(core, &inv(&core.main), fb, end.clone());
            assert_eq!(back, Run::Ok(r.start.clone()), "{file}: the inverse");
        }
        got
    });
    for ((file, _, r), got) in lines.iter().zip(&got) {
        println!(
            "segments chained: {file} from {:?} -> {got:?}, as stated",
            r.start
        );
    }
    assert_eq!(lines.len(), RUN_LINES, "the run lines");
}

/// Chained segments agree with the R-MIR interpreter on every procedure as
/// `main`, forward and backward, from small starts with little fuel and
/// budget (so loops end, stop with `SAssert`, or run out).
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn chained_segments_agree_with_the_interpreter() {
    // every run, then the runs at once (#222)
    let (mut runs, mut procs) = (Vec::new(), 0);
    let mut cores = Vec::new();
    for ex in examples() {
        let t = recant_syntax::lower::lower(&ex.program).expect("lowered");
        cores.push((ex, core_terms::read(&t).expect("read")));
    }
    for (ex, core) in &cores {
        let c = wf::check(&ex.module).expect("checked");
        for (name, target) in targets(&c) {
            procs += 1;
            let alone = as_main(&ex.module, target);
            let ci = wf::check(&alone).expect("checked");
            let body = match target {
                recant_smt::rmir::Target::Main => core.main.clone(),
                recant_smt::rmir::Target::Proc(i) => core.procs[i].clone(),
            };
            let n = core.vars as u32;
            let starts = [
                (0..n).map(|i| i % 3).collect::<Vec<u32>>(),
                (0..n).map(|i| (i + 1) % 4).collect(),
            ];
            for (dir, term) in [(Dir::Forward, body.clone()), (Dir::Backward, inv(&body))] {
                for fb in [(3, 2), (2, 0)] {
                    for st in &starts {
                        let want = match run(&ci, dir, fb.0, fb.1, st) {
                            Ok(ws) => Run::Ok(ws),
                            Err(why) => Run::Stop(why.name().to_string()),
                        };
                        let what = format!("{} {name} {dir:?} {fb:?} from {st:?}", ex.file);
                        runs.push((core, term.clone(), fb, st.clone(), want, what));
                    }
                }
            }
        }
    }
    let got = recant_smt::cert_par::each(&runs, |(core, term, fb, st, want, what)| {
        let got = drive(core, term, *fb, st.clone());
        assert_eq!(&got, want, "{what}");
        got
    });
    let seen: std::collections::BTreeSet<String> = got
        .iter()
        .map(|g| match g {
            Run::Ok(_) => "ends".to_string(),
            Run::Stop(why) => why.clone(),
        })
        .collect();
    println!(
        "segments chained against the interpreter: {} runs of {procs} procedures agree; outcomes {seen:?}",
        runs.len()
    );
    assert_eq!(procs, EXAMPLE_PROCEDURES);
    assert_eq!(seen.len(), 3, "ends, SAssert and SFuel all occur");
}
