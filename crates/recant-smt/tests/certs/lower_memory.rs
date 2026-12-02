//! The `lower` certificates with the data memory and park flags (#323, Core
//! v0d), on the examples of spec/lang/examples/memory, and the core reading
//! they rest on.
//!
//! - The core reading (`core_exec` with park flags and memory) against the
//!   R-MIR interpreter (`interp::run_state`, the semantic reference, which
//!   agrees with core.bend on 2600 programs): every run line, and each
//!   run line's start with each variable parked in each mode, forward and
//!   backward; the stated results too. Ends, `SMem`, `SParked`, `SNull`
//!   and `SHorizon` all occur.
//! - `lower` for every loop-free procedure, `lower-sim` for every
//!   procedure, built twice to the same text (no solver), then proved.
//! - Near misses of the R-MIR, each refuted: a wrong stop order (two
//!   instructions whose only difference is which stop comes first), an
//!   EXCH without its write-back, a dropped park flag, a burn whose
//!   inverse does not stop, and a different memory handed to a call.

use crate::proofs::prove_all;
use crate::support::z3;
use crate::support::{
    Example, MEMORY_PROCEDURES, MEMORY_RUN_LINES, memory_examples, solved, targets,
};
use recant_mir::interp::{Cell, State, Stop, run_state};
use recant_mir::ir::{Dir, Expr, FlagOp, Instr, MemOp, Module, UpdateOp};
use recant_mir::wf;
use recant_smt::cert::{self, Certificate, Outcome};
use recant_smt::core_exec::{self, Out};
use recant_smt::core_terms::{self, Core, Stmt, inv};
use recant_smt::lower_cert::lower;
use recant_smt::machine::{self, Code, Mem};
use recant_smt::model::{Response, Val, responses};
use recant_smt::rmir::{EncodeError, Target};
use recant_smt::sim_lower::{LowerError, lower_sim};
use recant_smt::smtlib::{Script, Sort, app, eq, lit};
use recant_syntax::lower::CoreTerms;
use recant_syntax::runs::Outcome as Run;
use std::sync::Arc;

/// An example's core terms.
fn terms(ex: &Example) -> CoreTerms {
    recant_syntax::lower::lower(&ex.program).unwrap_or_else(|d| panic!("{}: {d:?}", ex.file))
}

/// An outcome with the whole store: the end state, or the stop's name.
type Got = Result<State, String>;

/// The core reading's outcomes of `term` of `core` with fuel and budget
/// `fb` from each whole start, one query.
fn read_states(what: &str, core: &Core, term: &Stmt, fb: (u32, u32), starts: &[State]) -> Vec<Got> {
    let mut s = Script::new();
    let x: Vec<String> = (0..core.vars)
        .map(|i| s.declare(&format!("x{i}"), Sort::Bv(32)))
        .collect();
    let p: Vec<String> = (0..core.vars)
        .map(|i| s.declare(&format!("p{i}"), machine::PARK))
        .collect();
    let mem = Mem {
        array: s.declare("m", Sort::Mem),
        size: s.declare("msize", Sort::Bv(32)),
    };
    let start = Out::with(x.clone(), p.clone(), Some(mem.clone()));
    let o = core_exec::run(&mut s, core, fb, term, start).unwrap_or_else(|e| panic!("{what}: {e}"));
    let width = starts.iter().map(|st| st.mem.len()).max().unwrap_or(0);
    let end = o.mem.clone().expect("a memory");
    let mut names = vec![
        s.define("ok", Sort::Bool, &o.ok),
        s.define("stop", machine::CODE, &o.stop),
    ];
    names.extend(o.store.iter().map(|w| s.define("o", Sort::Bv(32), w)));
    names.extend(o.parks.iter().map(|f| s.define("o", machine::PARK, f)));
    for i in 0..width {
        let at = app("select", &[&end.array, &lit(32, i as u64)]);
        names.push(s.define("o", Sort::Bv(32), &at));
    }
    let mut q = s.text().to_string();
    for st in starts {
        q.push_str("(push 1)\n");
        let mut fix = |a: &str, b: &str| q.push_str(&format!("(assert {})\n", eq(a, b)));
        for (i, c) in st.vars.iter().enumerate() {
            fix(&x[i], &lit(32, u64::from(c.w)));
            fix(&p[i], &machine::flag(c.park));
        }
        fix(&mem.size, &lit(32, st.mem.len() as u64));
        for (i, w) in st.mem.iter().enumerate() {
            let at = app("select", &[&mem.array, &lit(32, i as u64)]);
            fix(&at, &lit(32, u64::from(*w)));
        }
        q.push_str(&format!(
            "(check-sat)\n(get-value ({}))\n(pop 1)\n",
            names.join(" ")
        ));
    }
    let ans = solved(&q).unwrap_or_else(|e| panic!("{what}: {e}"));
    let rs = responses(&ans.stdout).unwrap_or_else(|e| panic!("{what}: {e}"));
    assert_eq!(rs.len(), 2 * starts.len(), "{what}: {}", ans.stdout);
    let n = core.vars;
    rs.chunks(2)
        .zip(starts)
        .map(|(pair, st)| {
            let [Response::Status(sat), Response::Values(v)] = pair else {
                panic!("{what}: {pair:?}");
            };
            assert_eq!(sat, "sat", "{what}");
            let bv = |i: usize| match v[i].1 {
                Val::Bv(w) => u64::try_from(w).expect("a 64-bit word"),
                Val::Bool(_) => panic!("{what}: a word"),
            };
            if v[0].1 != Val::Bool(true) {
                let c = Code::of(bv(1)).unwrap_or_else(|| panic!("{what}: a stop code"));
                return Err(c.name().to_string());
            }
            let park = |f: u64| match f {
                0 => None,
                1 => Some(false),
                2 => Some(true),
                f => panic!("{what}: park flag {f}"),
            };
            Ok(State {
                vars: (0..n)
                    .map(|i| Cell {
                        w: bv(2 + i) as u32,
                        park: park(bv(2 + n + i)),
                    })
                    .collect(),
                mem: (0..st.mem.len())
                    .map(|i| bv(2 + 2 * n + i) as u32)
                    .collect(),
            })
        })
        .collect()
}

/// An interpreter outcome.
fn got(r: Result<State, Stop>) -> Got {
    r.map_err(|why| why.name().to_string())
}

/// The starts of an example: each run line's and its stated end, and the
/// start with each variable parked at the peak and NullZero.
fn starts(ex: &Example) -> Vec<State> {
    let n = ex.module.vars.len();
    let mut out = Vec::new();
    for r in &ex.runs {
        let st = State::flat(n, &r.start).expect("a start");
        out.push(st.clone());
        // the end, for the backward runs (a burn's inverse stops)
        if let Run::Ok(end) = &r.want {
            out.push(State::flat(n, end).expect("an end"));
        }
        for i in 0..n {
            for z in [false, true] {
                let mut p = st.clone();
                p.vars[i].park = Some(z);
                out.push(p);
            }
        }
    }
    out
}

/// The core reading gives each run line's stated result, and agrees with
/// the interpreter, park flags and memory included, forward and backward.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn the_core_reading_with_memory_agrees_with_the_interpreter() {
    let (mut lines, mut runs) = (0, 0);
    let mut seen = std::collections::BTreeSet::new();
    for ex in memory_examples() {
        let core = core_terms::read(&terms(&ex)).unwrap_or_else(|e| panic!("{}: {e}", ex.file));
        let c = wf::check(&ex.module).expect("checked");
        let st = starts(&ex);
        let fb = ex
            .runs
            .iter()
            .map(|r| (r.fuel, r.budget))
            .max()
            .expect("a run line");
        for (dir, term) in [
            (Dir::Forward, core.main.clone()),
            (Dir::Backward, inv(&core.main)),
        ] {
            let what = format!("{} {dir:?}", ex.file);
            let read = read_states(&what, &core, &term, fb, &st);
            for (s, g) in st.iter().zip(&read) {
                let want = got(run_state(&c, dir, fb.0, fb.1, s.clone()));
                assert_eq!(g, &want, "{what} from {s:?}");
                seen.insert(match g {
                    Ok(_) => "ends".to_string(),
                    Err(why) => why.clone(),
                });
                runs += 1;
            }
        }
        for r in &ex.runs {
            let s = State::flat(core.vars, &r.start).expect("a start");
            let what = format!("{} from {:?}", ex.file, r.start);
            let g = read_states(&what, &core, &core.main, (r.fuel, r.budget), &[s]);
            let flat = match &g[0] {
                Ok(end) => Run::Ok(end.words()),
                Err(why) => Run::Stop(why.clone()),
            };
            assert_eq!(flat, r.want, "{what}: the stated result");
            lines += 1;
        }
    }
    println!("core reading with memory: {runs} runs agree with the interpreter; outcomes {seen:?}");
    assert_eq!(lines, MEMORY_RUN_LINES);
    for o in ["ends", "SMem", "SParked", "SNull", "SHorizon"] {
        assert!(seen.contains(o), "{o} occurs: {seen:?}");
    }
}

/// The `lower` certificates (loop-free procedures) and the `lower-sim`
/// ones (every procedure) of the memory examples, and how many `lower`
/// refuses (a loop).
fn certificates() -> (Vec<Certificate>, Vec<Certificate>, usize) {
    let (mut whole, mut sim, mut refused) = (Vec::new(), Vec::new(), 0);
    for ex in memory_examples() {
        let t = terms(&ex);
        let c = wf::check(&ex.module).expect("checked");
        for (name, target) in targets(&c) {
            let what = format!("{} {name}", ex.file);
            match lower(&t, &c, target, &what) {
                Ok(cert) => whole.push(cert),
                Err(LowerError::Rmir(EncodeError::Loop { .. })) => refused += 1,
                Err(e) => panic!("{what}: {e}"),
            }
            sim.push(lower_sim(&t, &c, target, &what).unwrap_or_else(|e| panic!("{what}: {e}")));
        }
    }
    (whole, sim, refused)
}

/// Every certificate of the memory examples is built, with the same text
/// when built twice (no solver), in `QF_ABV`; `lower` refuses only the
/// loop (`array_reverse.rc`).
#[test]
fn lower_memory_queries_are_built_and_the_same_on_every_build() {
    let (a, b, refused) = certificates();
    let (x, y, _) = certificates();
    assert_eq!(refused, 1, "lower refuses array_reverse's loop");
    assert_eq!(a.len(), MEMORY_PROCEDURES - 1, "lower");
    assert_eq!(b.len(), MEMORY_PROCEDURES, "lower-sim");
    for (p, q) in a.iter().chain(&b).zip(x.iter().chain(&y)) {
        assert_eq!(p.query, q.query, "{}", p.name);
        assert!(p.query.contains("(set-logic QF_ABV)"), "{}: arrays", p.name);
    }
}

/// No confirmation runs here: Bend 2 is not needed for a proof.
fn no_confirm(_: &Certificate, _: &[(String, Val)]) -> String {
    "a memory example is confirmed by the core reading test".to_string()
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn lower_certificates_on_the_memory_examples() {
    let (whole, _, _) = certificates();
    let n = prove_all("lower-memory", &whole, &no_confirm);
    assert_eq!(n, MEMORY_PROCEDURES - 1);
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn lower_simulation_certificates_on_the_memory_examples() {
    let (_, sim, _) = certificates();
    let n = prove_all("lower-sim-memory", &sim, &no_confirm);
    assert_eq!(n, MEMORY_PROCEDURES);
}

/// The source `src` lowered: its core terms and its R-MIR.
fn program(src: &str) -> (CoreTerms, Module) {
    let p = recant_syntax::parse(src).unwrap_or_else(|d| panic!("{d:?}"));
    let t = recant_syntax::lower::lower(&p).unwrap_or_else(|d| panic!("{d:?}"));
    let m = recant_mir::lower::lower(&p).unwrap_or_else(|d| panic!("{d:?}"));
    (t, m)
}

/// The memory example `file`'s core terms and R-MIR.
fn example(file: &str) -> (CoreTerms, Module) {
    let ex = memory_examples()
        .into_iter()
        .find(|e| e.file == file)
        .expect(file);
    (terms(&ex), ex.module)
}

/// `m` with `main`'s instructions changed by `f` (true: one changed).
fn change(m: &Module, mut f: impl FnMut(&mut Vec<Instr>) -> bool) -> Module {
    let mut out = m.clone();
    let changed = out
        .main
        .blocks
        .iter_mut()
        .any(|b| f(&mut Arc::make_mut(b).body));
    assert!(changed, "the near miss changes the program");
    out
}

/// Both certificates of `main` of the R-MIR `m` against `t`, which must be
/// refuted (`lower` only when `whole`: a loop-free program).
fn refuted(what: &str, t: &CoreTerms, m: &Module, whole: bool) {
    let c = wf::check(m).unwrap_or_else(|e| panic!("{what}: the near miss is checked: {e:?}"));
    let mut certs = vec![lower_sim(t, &c, Target::Main, what).expect("built")];
    if whole {
        certs.push(lower(t, &c, Target::Main, what).expect("built"));
    }
    for cert in certs {
        let o = cert::prove(&z3(), &cert).expect("decided").outcome;
        assert!(
            matches!(o, Outcome::Refuted(_)),
            "{what} ({:?}): {o:?}",
            cert.claim
        );
        println!("near miss refuted: {what} ({:?})", cert.claim);
    }
}

/// A wrong stop order: `parkz b; x ^= m[a]` lowered with the two
/// instructions swapped. Every run of the two ends alike but one: b
/// nonzero and a past the memory, where the core stops with `SNull` and
/// the swapped R-MIR with `SMem`. The words, flags and memory agree on
/// every other start, so only the stop's reason refutes it.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_wrong_stop_order_is_refuted() {
    let (t, m) = program("x a b\n\nprocedure main\n  parkz b;\n  x ^= m[a]\n");
    let swapped = change(&m, |body| {
        let at = body.iter().position(|i| matches!(i, Instr::Flag { .. }));
        match at {
            Some(k) if k + 1 < body.len() => {
                body.swap(k, k + 1);
                true
            }
            _ => false,
        }
    });
    refuted("parkz b; x ^= m[a], swapped", &t, &swapped, true);
}

/// A different memory handed to a call: between two calls of `p`, the
/// core exchanges t with m[a], m[a+1], m[a] (m[a] and m[a+1] swap through
/// t), and the near miss exchanges with m[a] twice and m[a+1] twice (memory
/// unchanged). Words, stop codes and bounds checks agree; only the memory
/// the second call reads differs, so `lower-sim` must compare the memory a
/// call summary is given (#323 re-review: dropping that comparison proved
/// this program). A call on both sides of the difference is needed: with
/// one call, the inverse block shows the difference after the `uncall`.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_call_given_a_different_memory_is_refuted() {
    let callee = "x a t\n\nprocedure p\n  x ^= m[a]\n\nprocedure main\n  call p;\n";
    let (t, _) = program(&format!(
        "{callee}  t <=> m[a];\n  t <=> m[a + 1];\n  t <=> m[a];\n  call p\n"
    ));
    let (_, m) = program(&format!(
        "{callee}  t <=> m[a];\n  t <=> m[a];\n  t <=> m[a + 1];\n  t <=> m[a + 1];\n  call p\n"
    ));
    refuted(
        "two calls of p, a different memory between them",
        &t,
        &m,
        true,
    );
}

/// An EXCH without its write-back: `array_reverse.rc`'s exchanges read
/// memory with MXOR instead, so memory never changes (`lower-sim`: the
/// program has a loop).
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn an_exchange_without_write_back_is_refuted() {
    let (t, m) = example("array_reverse.rc");
    let read_only = change(&m, |body| {
        let mut n = 0;
        for i in body.iter_mut() {
            if let Instr::Mem { op, .. } = i {
                *op = MemOp::Xor;
                n += 1;
            }
        }
        n > 0
    });
    refuted("array_reverse main, EXCH as MXOR", &t, &read_only, false);
}

/// A dropped park flag: `park_wake.rc`'s `park b` as `b ^= 0`, the same
/// word with no flag.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_dropped_park_flag_is_refuted() {
    let (t, m) = example("park_wake.rc");
    let dropped = change(&m, |body| {
        let at = body.iter().position(|i| {
            matches!(
                i,
                Instr::Flag {
                    op: FlagOp::Park { z: false },
                    ..
                }
            )
        });
        let Some(k) = at else { return false };
        let Instr::Flag { dst, src, .. } = body[k] else {
            return false;
        };
        body[k] = Instr::Update {
            op: UpdateOp::Xor,
            dst,
            src,
            e: Expr::Lit(0),
        };
        true
    });
    refuted("park_wake main, park b dropped", &t, &dropped, true);
}

/// A burn whose inverse does not stop: `burn.rc`'s `burn a` written as
/// `unburn a` in the R-MIR, so its inverse is a `burn` that passes where
/// core.bend's `SUnburn` stops with `SHorizon`.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn an_unburn_that_does_not_stop_is_refuted() {
    let (t, m) = example("burn.rc");
    let flipped = change(&m, |body| {
        let mut n = 0;
        for i in body.iter_mut() {
            if let Instr::Flag { op, .. } = i
                && *op == FlagOp::Burn
            {
                *op = FlagOp::Unburn;
                n += 1;
            }
        }
        n > 0
    });
    refuted("burn main, burn as unburn", &t, &flipped, true);
}

/// The lifter's checker inverts no burn: core.bend's inverse of a burn
/// stops with `SHorizon` and has no statement, so `lift_cfg::inv` of a
/// list that burns is an error, not the burn (#319 re-review).
#[test]
fn the_checkers_inverse_of_a_burn_is_an_error() {
    let p = recant_syntax::parse("a\n\nprocedure main\n  burn a\n").expect("parses");
    let e = recant_smt::lift_cfg::inv(&p.procs[0].body).expect_err("a burn has no inverse");
    assert!(e.contains("SHorizon"), "{e}");
}

/// The runs and blocks whose premise is the weaker one (they must stop,
/// with a park or horizon stop) are exactly the ones a program makes stop:
/// `park_cross.rc`'s runs both ways (a wake after a park in the other
/// mode), `park_stops.rc`'s runs both ways (`parkz b; a += b` reads the
/// parked b or stops at the zero check; its inverse `a -= b; wakez b`
/// reads b, so b is live at the wake), and `burn.rc`'s `unburn` block.
/// Every other run and block must be able to end, so an encoding that
/// made every memory access stop fails a premise.
#[test]
fn only_the_runs_that_must_stop_have_the_weaker_premise() {
    let (a, b, _) = certificates();
    let mut weak = Vec::new();
    for c in a.iter().chain(&b) {
        let named = c
            .query
            .lines()
            .find_map(|l| l.split_once("must stop: ").map(|(_, w)| w.to_string()));
        let strong = c.query.contains(":named each_run_can_end)")
            || c.query.contains(":named each_block_can_run)");
        assert_eq!(
            named.is_none(),
            strong,
            "{}: the premise and its names",
            c.name
        );
        if let Some(w) = named {
            weak.push(format!("{:?} {}: {w}", c.claim, c.name));
        }
    }
    println!("the weaker premise: {weak:?}");
    let want = [
        "Lower park_cross.rc main: Forward, Backward",
        "Lower park_stops.rc main: Forward, Backward",
        "LowerSim burn.rc main: b1",
        "LowerSim park_cross.rc main: f0, b0",
        "LowerSim park_stops.rc main: f0, b0",
    ];
    assert_eq!(weak, want);
}

#[test]
fn dropping_all_park_ops_still_models_machine_state() {
    let (t, _) = program("x\nprocedure main\n  park x; wake x\n");
    let (_, skip) = program("x\nprocedure main\n  skip\n");
    let c = wf::check(&skip).expect("wf");
    let whole = lower(&t, &c, Target::Main, "park dropped").expect("lower cert");
    let sim = lower_sim(&t, &c, Target::Main, "park dropped sim").expect("lower-sim cert");
    assert!(
        whole.query.contains("(set-logic QF_ABV)"),
        "{}",
        whole.query
    );
    assert!(whole.query.contains("xp0"), "{}", whole.query);
    assert!(sim.query.contains("(set-logic QF_ABV)"), "{}", sim.query);
    assert!(sim.query.contains("msize"), "{}", sim.query);
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn dropping_all_park_ops_to_skip_is_refuted() {
    let (t, _) = program("x\nprocedure main\n  park x; wake x\n");
    let (_, skip) = program("x\nprocedure main\n  skip\n");
    refuted("park+wake lowered to skip", &t, &skip, true);
}
