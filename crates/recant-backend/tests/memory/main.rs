//! The memory, park and burn statements on the emulator against R-MIR
//! (crate README, The data memory, Park and burn, Stops): every run line
//! of spec/lang/examples/memory forward and backward, the stop-by-stop
//! table, the bounds guard at its edges, the frame above `msize`, and
//! double-fault (b). Every emulator run has a hard step limit.

#[path = "../../../recant-mir/tests/support/mod.rs"]
#[allow(dead_code)]
mod support;

mod effect;
mod first;
mod guard;
mod moved;
mod pow2_guard;
mod stops;

use recant_backend::exec::Outcome;
use recant_backend::regs::Home;
use recant_backend::{Compiled, compile_mem};
use recant_emu::check::check;
use recant_emu::machine::{Dir as EmuDir, Machine, NULL_ZERO, PEAK, Trap};
use recant_mir::interp::{Before, State, Stop, run_before_stop};
use recant_mir::ir::{Dir, Module};
use recant_mir::wf::Checked;
use recant_mir::{lower::lower, wf};
use support::{memory_examples, outcome};

/// The hard step limit of every emulator run.
const LIMIT: u64 = 200_000;
/// Fuel and budget for the R-MIR runs the emulator is compared with
/// (PISA-T has neither: crate README, Stops).
const GENEROUS: u32 = 64;

fn module(name: &str, src: &str) -> Module {
    let p = recant_syntax::parse(src).unwrap_or_else(|d| panic!("{name}: {d:?}"));
    lower(&p).unwrap_or_else(|ds| panic!("{name}: {ds:?}"))
}

/// A compiled module with the checked module it came from.
struct Built<'m> {
    name: String,
    c: Checked<'m>,
    p: Compiled,
}

fn build<'m>(name: &str, m: &'m Module, msize: u32) -> Built<'m> {
    let c = wf::check(m).unwrap_or_else(|e| panic!("{name}: {e:?}"));
    let p = compile_mem(&c, msize).unwrap_or_else(|e| panic!("{name}: {e}"));
    Built {
        name: name.to_string(),
        c,
        p,
    }
}

fn emu(dir: Dir) -> EmuDir {
    match dir {
        Dir::Forward => EmuDir::Forward,
        Dir::Backward => EmuDir::Backward,
    }
}

/// What the emulator gave, in the terms R-MIR's run is compared in: the
/// end store and park flags, an assertion stop, or a core stop.
#[derive(Debug, PartialEq, Eq)]
enum Got {
    Done(Vec<u32>, Vec<Option<bool>>),
    Stop(Stop),
}

impl Built<'_> {
    /// The machine that runs `main` in direction `dir` from `s` (its words
    /// and its park flags).
    fn machine(&self, s: &State, dir: EmuDir) -> Machine {
        let mut m = self.p.load(&s.words(), dir);
        for (i, cell) in s.vars.iter().enumerate() {
            if let (Home::Reg(r), Some(z)) = (self.p.layout.home(i), cell.park) {
                m.set_park(r, if z { NULL_ZERO } else { PEAK });
            }
        }
        m
    }

    /// The emulator's run from `s` in direction `dir`, read as [`Got`];
    /// with the trap it stopped on. No access may pass `msize` outside a
    /// trap stub ([`effect::Trace`]), and at an `SMem` or `SParked` stop
    /// the statement must not have done its access ([`effect::untouched`]).
    /// At every stop, the variables the stopping statement does not write
    /// are R-MIR's before it (`kept`, [`effect::kept`]).
    fn emulate(&self, s: &State, dir: Dir, kept: Option<&Before>) -> (Got, Trap) {
        let m = self.machine(s, emu(dir));
        let mut last = None;
        let mut before = effect::Before::new(&self.p);
        let mut trace = effect::Trace::new(&self.p);
        let out = self.p.run_seen(m, LIMIT, |m| {
            last = Some(m.pc);
            before.see(m);
            trace.see(m);
        });
        let name = &self.name;
        if let Some(e) = trace.broken {
            panic!(
                "{name}: an access past msize outside a trap stub: {e}\n{}",
                self.p.asm
            );
        }
        match out {
            Outcome::Done(_) => {
                // run again to read the end machine's flags
                let end = recant_emu::step::run(
                    LIMIT,
                    recant_emu::machine::Res::Run(self.machine(s, emu(dir))),
                );
                let recant_emu::machine::Res::Stop(t, m) = end else {
                    panic!("{name}: no stop")
                };
                (Got::Done(self.p.store(&m), self.p.parks(&m)), t)
            }
            Outcome::Assert(m) => {
                if let Some(k) = kept {
                    effect::kept(&self.p, k, &m, name);
                }
                (Got::Stop(Stop::Assert), Trap::TCome)
            }
            Outcome::Trap(t, m) => match self.p.core_stop(t, &m) {
                Some(why) => {
                    effect::untouched(&self.p, why, before.machine.as_ref(), &m, name);
                    if let Some(k) = kept {
                        effect::kept(&self.p, k, &m, name);
                    }
                    (Got::Stop(why), t)
                }
                None => panic!("{name}: trap {t:?} stands for no core stop\n{}", self.p.asm),
            },
            other => panic!("{name}: {other:?} at {last:?}\n{}", self.p.asm),
        }
    }

    /// The emulator agrees with R-MIR from `s` in direction `dir`, and the
    /// emulator's run retraces step for step back to its start (or to a
    /// horizon it passed). Gives R-MIR's outcome.
    fn agrees(&self, s: &State, dir: Dir) -> Result<State, Stop> {
        let mir = run_before_stop(&self.c, dir, GENEROUS, GENEROUS, s.clone());
        let (want, kept) = match &mir {
            Ok(end) => (Got::Done(end.words(), end.parks()), None),
            Err((why, b)) => (Got::Stop(*why), Some(&**b)),
        };
        assert_ne!(want, Got::Stop(Stop::Fuel), "{}: SFuel", self.name);
        let (got, trap) = self.emulate(s, dir, kept);
        assert_eq!(
            got,
            want,
            "{}: {dir:?} from {:?} {:?}\n{}",
            self.name,
            s.words(),
            s.parks(),
            self.p.asm
        );
        self.retraces(s, dir, trap);
        mir.map_err(|(why, _)| why)
    }

    /// recant_emu's check: the run stops with `trap` and its back run
    /// retraces it step for step, to the start machine, or to a horizon
    /// (`THorizon`: the run passed a `BURN`).
    fn retraces(&self, s: &State, dir: Dir, trap: Trap) {
        let mut p = self.p.program.clone();
        p.machine = self.machine(s, emu(dir));
        let r = check(&p, LIMIT).unwrap_or_else(|e| panic!("{}: {e}", self.name));
        assert_eq!(r.run.0, trap, "{}: the run's stop", self.name);
        if r.back.0 == Trap::THorizon {
            return;
        }
        let at_start = [Trap::TPc, Trap::THalt][dir as usize];
        assert_eq!(
            r.back,
            (at_start, r.run.1),
            "{}: back to the start",
            self.name
        );
        assert_eq!(r.end, p.machine.with_dir(emu(dir).flip()), "{}", self.name);
    }

    /// [`Built::agrees`] from `s` in both directions, and from each
    /// finished run's end back the other way.
    fn agrees_both_ways(&self, s: &State) -> usize {
        let mut runs = 0;
        for dir in [Dir::Forward, Dir::Backward] {
            runs += 1;
            if let Ok(end) = self.agrees(s, dir) {
                runs += 1;
                let back = [Dir::Backward, Dir::Forward][dir as usize];
                _ = self.agrees(&end, back);
            }
        }
        runs
    }
}

/// The data memory's size of a run line's start: its words past the
/// variables.
fn msize(m: &Module, start: &[u32]) -> u32 {
    (start.len() - m.vars.len()) as u32
}

/// Every run line of every memory example: R-MIR gives the stated
/// outcome, and the program compiled with the line's `msize` runs as
/// R-MIR does from the start forward and backward, and from each finished
/// end back the other way, stops included.
#[test]
fn every_memory_example_runs_as_r_mir_both_ways() {
    let (mut lines, mut runs, mut procs) = (0, 0, 0);
    for ex in memory_examples() {
        let m = module(&ex.file, &ex.src);
        procs += 1 + m.procs.len();
        for r in &ex.runs {
            let name = format!("{} {:?}", ex.file, r.start);
            let b = build(&name, &m, msize(&m, &r.start));
            let mir = recant_mir::interp::run(&b.c, Dir::Forward, r.fuel, r.budget, &r.start);
            assert_eq!(outcome(mir), r.want, "{name}: R-MIR");
            let s = State::flat(m.vars.len(), &r.start).expect("a store");
            runs += b.agrees_both_ways(&s);
            lines += 1;
        }
    }
    println!("memory examples: {procs} procedures, {lines} run lines, {runs} runs compared");
    assert_eq!(procs, 11);
    // a finished line is three runs (forward, back from its end, backward
    // from its start), a stopped one at least two
    assert!(
        lines >= 13 && runs >= 2 * lines + 6,
        "{lines} lines, {runs} runs"
    );
}

/// The instruction count of each compiled memory example (the report's
/// code sizes), pinned; and every guarded access is exactly 15
/// instructions with its access.
#[test]
fn memory_example_sizes() {
    let want = [
        ("array_reverse.rc", 34, 3),
        ("burn.rc", 8, 0),
        ("call_memory.rc", 62, 3),
        ("call_park.rc", 13, 0),
        ("memory_xor.rc", 13, 0),
        ("park_cross.rc", 3, 0),
        ("park_stops.rc", 3, 0),
        ("park_wake.rc", 6, 0),
        ("parked_bounds.rc", 25, 1),
    ];
    let mut got = Vec::new();
    for ex in memory_examples() {
        let m = module(&ex.file, &ex.src);
        let r = &ex.runs[0];
        let mem_size = msize(&m, &r.start);
        let b = build(&ex.file, &m, mem_size);
        let n = b.p.program.lines.len();
        let insts = b.p.steps.iter().flat_map(|s| &s.insts);
        let guarded: Vec<_> = insts.filter(|i| i.rule.ends_with("-guarded")).collect();
        let pow2 = recant_backend::rules::is_pow2_msize(mem_size);
        let expected_lines = if pow2 { 7 } else { 15 };
        for i in &guarded {
            assert_eq!(i.k, mem_size, "{}: actual msize in Inst.k", ex.file);
            assert_eq!(i.rule.contains("-pow2-"), pow2, "{}: {}", ex.file, i.rule);
            let text = i.text().expect("a rule of the table");
            assert_eq!(text.lines().count(), expected_lines, "{}: {text}", ex.file);
        }
        println!(
            "{}: {n} instructions, {} guarded accesses",
            ex.file,
            guarded.len()
        );
        got.push((ex.file.clone(), n, guarded.len()));
    }
    let want: Vec<_> = want
        .iter()
        .map(|(f, n, g)| (f.to_string(), *n, *g))
        .collect();
    assert_eq!(got, want);
}

/// A leaf `main` omits `main-start` and `main-end` even when `stack_start > 0`
/// (memory-backed or spilled), while a calling `main` keeps both (#689).
#[test]
fn leaf_main_omits_stack_start_and_end_while_calling_main_keeps_them() {
    let flow_names = |c: &recant_backend::Compiled| -> Vec<String> {
        c.flows.iter().map(|f| f.inst.flow.clone()).collect()
    };
    // 1. Memory-backed leaf main (`memory_xor.rc`) vs calling main (`call_memory.rc`).
    let exs = memory_examples();
    let leaf_ex = exs
        .iter()
        .find(|e| e.file == "memory_xor.rc")
        .expect("leaf");
    let leaf_m = module(&leaf_ex.file, &leaf_ex.src);
    let leaf = build(
        &leaf_ex.file,
        &leaf_m,
        msize(&leaf_m, &leaf_ex.runs[0].start),
    );
    assert!(leaf.p.layout.stack_start() > 0);
    let leaf_flows = flow_names(&leaf.p);
    assert!(
        !leaf_flows
            .iter()
            .any(|n| n == "main-start" || n == "main-end")
    );
    assert!(leaf_flows.iter().any(|n| n == "main-halt"));
    assert_eq!(leaf.p.program.labels["main_b0"], 0);

    let call_ex = exs
        .iter()
        .find(|e| e.file == "call_memory.rc")
        .expect("call");
    let call_m = module(&call_ex.file, &call_ex.src);
    let call = build(
        &call_ex.file,
        &call_m,
        msize(&call_m, &call_ex.runs[0].start),
    );
    assert!(call.p.layout.stack_start() > 0);
    let call_flows = flow_names(&call.p);
    assert!(call_flows.iter().any(|n| n == "main-start"));
    assert!(call_flows.iter().any(|n| n == "main-end"));
    assert!(!call_flows.iter().any(|n| n == "main-halt"));
    assert_eq!(call.p.program.labels["main_b0"], 1);

    // 2. Spilled leaf main (no memory array, frame > 0) vs spilled calling main.
    let vars: Vec<String> = (0..30).map(|i| format!("v{i}")).collect();
    let spilled_leaf_src = format!("{}\n\nprocedure main\n  v29 += 1\n", vars.join(" "));
    let spilled_leaf_m = module("spilled_leaf.rc", &spilled_leaf_src);
    let spilled_leaf = build("spilled_leaf.rc", &spilled_leaf_m, 0);
    assert!(spilled_leaf.p.layout.is_spilled() && spilled_leaf.p.layout.stack_start() > 0);
    let sl_flows = flow_names(&spilled_leaf.p);
    assert!(
        !sl_flows
            .iter()
            .any(|n| n == "main-start" || n == "main-end")
    );
    assert!(sl_flows.iter().any(|n| n == "main-halt"));
    assert_eq!(spilled_leaf.p.program.labels["main_b0"], 0);

    let spilled_call_src = format!(
        "{}\n\nprocedure helper\n  v29 += 1\n\nprocedure main\n  call helper\n",
        vars.join(" ")
    );
    let spilled_call_m = module("spilled_call.rc", &spilled_call_src);
    let spilled_call = build("spilled_call.rc", &spilled_call_m, 0);
    assert!(spilled_call.p.layout.is_spilled() && spilled_call.p.layout.stack_start() > 0);
    let sc_flows = flow_names(&spilled_call.p);
    assert!(sc_flows.iter().any(|n| n == "main-start"));
    assert!(sc_flows.iter().any(|n| n == "main-end"));
    assert!(!sc_flows.iter().any(|n| n == "main-halt"));
    assert_eq!(spilled_call.p.program.labels["main_b0"], 1);
}
