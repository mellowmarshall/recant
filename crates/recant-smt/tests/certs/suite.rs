//! The differential suite (issue #154) under the solver: every algorithm
//! the suite's table says lifts (`crates/recant-lift/tests/support/
//! suite.rs`, the one table) gets its lift certificate (`lift` when its IR
//! is loop-free, `lift-sim` when it has a loop) and its backend
//! certificates (`backend` and `backend-back`, or `backend-sim` and
//! `backend-back-sim` with a loop), proved by Z3 and checked again from
//! the kept files. `--opt` on the suite: the op counts before and after
//! (printed for the record), each optimized program proved against its
//! original by the `rewrite` certificate, and run against native code on
//! the published vectors and the sweep. The counts come from the table,
//! not from constants here. Needs Z3 for the proofs
//! (scripts/smt/setup.sh).

use crate::rewrite::certs;
use crate::support::suite::{self, ALGOS, Algo, Expect, algo, sweep};
use crate::support::suite_vectors::vectors;
use crate::support::{LIMIT, cert_dir, demangled, z3};
use recant_backend::Compiled;
use recant_backend::exec::Outcome as Emu;
use recant_emu::machine::Dir as EmuDir;
use recant_lift::{FUEL, Lifted};
use recant_mir::interp::run;
use recant_mir::ir::{Dir, Module};
use recant_mir::wf;
use recant_opt::{cost, pipeline};
use recant_smt::cert::{self, Certificate, Outcome};
use recant_smt::solver::Z3;
use recant_smt::{backend_cert, llvm_ir, sim_backend, sim_lift};
use std::path::Path;

/// The iteration budget of an interpreter run.
const BUDGET: u32 = 1 << 12;

/// An accepted algorithm: its row, its LLVM function, lifted, compiled.
struct Accepted {
    algo: &'static Algo,
    func: llvm_ir::Func,
    lifted: Lifted,
    compiled: Compiled,
}

/// Every algorithm the table says lifts, found by its symbol in the
/// suite's IR.
fn accepted() -> Vec<Accepted> {
    let ir = suite::ir();
    let out: Vec<Accepted> = llvm_ir::defines(ir)
        .into_iter()
        .filter_map(|sym| {
            let a = ALGOS.iter().find(|a| a.path == demangled(&sym))?;
            (a.expect == Expect::Lifts).then_some((sym, a))
        })
        .map(|(sym, a)| {
            let lifted = recant_lift::lift(ir, &sym).unwrap_or_else(|e| panic!("{e}"));
            let c = lifted.checked().expect("checked");
            Accepted {
                algo: a,
                func: llvm_ir::read(ir, &sym).unwrap_or_else(|e| panic!("{}: {e}", a.path)),
                compiled: recant_backend::compile(&c).unwrap_or_else(|e| panic!("{e}")),
                lifted,
            }
        })
        .collect();
    let lifts = ALGOS.iter().filter(|a| a.expect == Expect::Lifts).count();
    assert_eq!(out.len(), lifts, "every accepted algorithm, once");
    out
}

/// The certificate name of an algorithm.
fn name(a: &Algo) -> String {
    format!("suite {}", a.path)
}

/// One claim about an accepted algorithm, in its two forms: the whole-run
/// certificate (only for loop-free IR and R-MIR) and the simulation
/// certificate (any program). The whole-run form is tried first; the
/// simulation form when it has none or Z3 does not decide it.
struct Forms {
    whole: Option<Certificate>,
    sim: Certificate,
}

/// The claims of every accepted algorithm: lift (`lift`, `lift-sim`),
/// backend forward (`backend`, `backend-sim`) and backward
/// (`backend-back`, `backend-back-sim`); and how many have a loop.
fn claims(all: &[Accepted]) -> (Vec<Forms>, usize) {
    let (mut out, mut looped) = (Vec::new(), 0);
    for x in all {
        let (l, p, n) = (&x.lifted, &x.compiled, name(x.algo));
        let c = l.checked().expect("checked");
        let free = l.headers.is_empty();
        looped += usize::from(!free);
        let or = |r: Result<Certificate, String>| r.unwrap_or_else(|e| panic!("{n}: {e}"));
        let whole = |r: Result<Certificate, String>| free.then(|| or(r));
        let widths = (l.out(), l.out_width);
        let s = |e: &dyn std::fmt::Display| e.to_string();
        out.push(Forms {
            whole: whole(cert::lift(&x.func, &c, &l.inputs, widths, &n).map_err(|e| s(&e))),
            sim: or(sim_lift::lift(&x.func, l, &n).map_err(|e| s(&e))),
        });
        out.push(Forms {
            whole: whole(backend_cert::backend(&c, p, &n).map_err(|e| s(&e))),
            sim: or(sim_backend::backend(&c, p, &n).map_err(|e| s(&e))),
        });
        out.push(Forms {
            whole: whole(backend_cert::backend_back(p, &n).map_err(|e| s(&e))),
            sim: or(sim_backend::backend_back(&c, p, &n).map_err(|e| s(&e))),
        });
    }
    (out, looped)
}

/// The first sweep tuple of the algorithm named by a refuted certificate
/// where the interpreter or the emulator does not give native code's
/// result, for the failure message.
fn confirm(all: &[Accepted], name: &str) -> String {
    let Some(x) = all.iter().find(|x| self::name(x.algo) == name) else {
        return format!("no accepted algorithm {name}");
    };
    let (l, p) = (&x.lifted, &x.compiled);
    let ch = l.checked().expect("checked");
    for args in sweep(x.algo.native.arity(), 7) {
        let start = l.store(&args);
        let mut end = start.clone();
        end[l.out()] = x.algo.native.call(&start[..l.inputs.len()]);
        let mir = run(&ch, Dir::Forward, FUEL, BUDGET, &start);
        let emu = p.run(p.load(&start, EmuDir::Forward), LIMIT);
        if mir.as_ref() != Ok(&end) || emu != Emu::Done(end.clone()) {
            return format!("from {args:x?}: native {end:x?}, R-MIR {mir:x?}, recant-emu {emu:x?}");
        }
    }
    "the sweep agrees".to_string()
}

/// Is `c` proved (kept, and the kept file checked again)? `false` when Z3
/// does not decide it within its limits; a refuted or vacuous claim fails
/// the test.
fn proved(z3: &Z3, dir: &Path, c: &Certificate, all: &[Accepted]) -> bool {
    let v = cert::prove(z3, c).unwrap_or_else(|e| panic!("{}: {e}", c.name));
    let form = if v.abstracted { "abstract" } else { "exact" };
    match &v.outcome {
        Outcome::Proved => {}
        Outcome::Unknown(why) => {
            println!("suite: {:<40} undecided ({why}) in {:.3} s", c.name, v.secs);
            return false;
        }
        Outcome::Refuted(cex) => {
            panic!("{}: refuted; {cex:x?}\n{}", c.name, confirm(all, &c.name))
        }
        Outcome::Vacuous => panic!("{}: the premises contradict each other", c.name),
    }
    let path = cert::write(c, &v, dir).unwrap_or_else(|e| panic!("{e}"));
    let again = cert::recheck(z3, &path).unwrap_or_else(|e| panic!("{e}"));
    println!(
        "suite: {:<40} proved ({form:<8}) in {:>7.3} s (recheck {again:>7.3} s)",
        c.name, v.secs
    );
    true
}

/// Every certificate of the suite is built, twice with the same text (no
/// solver): per accepted algorithm, three claims in the simulation form,
/// and in the whole-run form when it has no loop. The refusals are
/// printed for the record.
#[test]
fn suite_certificate_queries_are_built_and_the_same_on_every_build() {
    let all = accepted();
    let (a, looped) = claims(&all);
    let (b, _) = claims(&all);
    assert_eq!(a.len(), 3 * all.len());
    assert_eq!(
        a.iter().filter(|c| c.whole.is_some()).count(),
        3 * (all.len() - looped)
    );
    for (x, y) in a.iter().zip(&b) {
        assert_eq!(x.sim.query, y.sim.query, "{}", x.sim.name);
        let q = |c: &Forms| c.whole.as_ref().map(|w| w.query.clone());
        assert_eq!(q(x), q(y), "{}", x.sim.name);
    }
    println!("suite: {} accepted, {looped} with a loop", all.len());
    for r in ALGOS {
        match r.expect {
            Expect::Lifts => {}
            Expect::Unsupported(w) | Expect::NotInPlace(w) | Expect::Unstructured(w) => {
                println!("suite: refused: {}: {w}", r.path)
            }
        }
    }
}

/// Every claim of every accepted algorithm is proved, in the whole-run
/// form or, when Z3 does not decide that one (or there is none), in the
/// simulation form. The claims that needed the simulation form are
/// printed.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn suite_lift_and_backend_certificates() {
    let all = accepted();
    let (claims, _) = claims(&all);
    let (z3, dir) = (z3(), cert_dir("suite"));
    let mut by_sim = Vec::new();
    for c in &claims {
        if c.whole.as_ref().is_some_and(|w| proved(&z3, &dir, w, &all)) {
            continue;
        }
        assert!(
            proved(&z3, &dir, &c.sim, &all),
            "{}: neither form proved",
            c.sim.name
        );
        by_sim.push(c.sim.name.clone());
    }
    std::fs::remove_dir_all(&dir).ok();
    println!(
        "suite: {} claims proved, {} of them in the simulation form: {by_sim:?}",
        claims.len(),
        by_sim.len()
    );
}

/// `m`, the program of `x` (or its optimized form), agrees with native
/// code on the vectors' steps and on the sweep, on the interpreter and
/// the emulator, forward and backward; and its outputs meet the
/// algorithm's independent check.
fn runs_as_native(x: &Accepted, m: &Module) {
    let (c, l) = (wf::check(m).expect("checked"), &x.lifted);
    let p = recant_backend::compile(&c).unwrap_or_else(|e| panic!("{e}"));
    let mut tuples = sweep(x.algo.native.arity(), 41);
    for v in vectors() {
        let got = (v.run)(&mut |path, args| {
            if path == x.algo.path {
                tuples.push(args.to_vec());
            }
            algo(path).native.call(args)
        });
        assert_eq!(got, v.want, "{}", v.source);
    }
    for args in tuples {
        let start = l.store(&args);
        let out = x.algo.native.call(&start[..l.inputs.len()]);
        if let Some(holds) = x.algo.holds {
            assert!(
                holds(&start[..l.inputs.len()], out),
                "{}{args:x?}",
                x.algo.path
            );
        }
        let mut end = start.clone();
        end[l.out()] = out;
        let what = format!("{}{args:x?}", x.algo.path);
        assert_eq!(
            run(&c, Dir::Forward, FUEL, BUDGET, &start).as_ref(),
            Ok(&end),
            "{what}"
        );
        assert_eq!(
            run(&c, Dir::Backward, FUEL, BUDGET, &end).as_ref(),
            Ok(&start),
            "{what}"
        );
        assert_eq!(
            p.run(p.load(&start, EmuDir::Forward), LIMIT),
            Emu::Done(end.clone()),
            "{what}"
        );
        assert_eq!(
            p.run(p.load(&end, EmuDir::Backward), LIMIT),
            Emu::Done(start),
            "{what}"
        );
    }
}

/// `--opt` on the suite: R-MIR word operations and PISA-T instructions
/// before and after both passes, printed as a table; every changed block
/// proved against its original (`rewrite`) or, when Z3 does not decide it
/// within its limits, listed (`--opt` with Z3 would refuse that rewrite);
/// never refuted. Both programs run as native code.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn suite_op_counts_with_and_without_opt() {
    let all = accepted();
    let (z3, dir) = (z3(), cert_dir("suite-opt"));
    let (mut sums, mut undecided) = ([0usize; 4], Vec::new());
    println!("| algorithm | R-MIR ops | PISA-T instructions |");
    println!("|---|---|---|");
    for x in &all {
        let m = &x.lifted.module;
        let (o, _) = pipeline::optimize(m);
        let (before, after) = (cost::of(m).expect("costed"), cost::of(&o).expect("costed"));
        assert!(o == *m || after.improves(&before), "{}", x.algo.path);
        let (bp, ap) = (
            before.pisa.expect("compiles"),
            after.pisa.expect("compiles"),
        );
        println!(
            "| {} | {} → {} | {bp} → {ap} |",
            x.algo.path, before.rmir, after.rmir
        );
        for (s, v) in sums.iter_mut().zip([before.rmir, after.rmir, bp, ap]) {
            *s += v;
        }
        runs_as_native(x, m);
        if o != *m {
            runs_as_native(x, &o);
            for c in certs(m, &o, &name(x.algo)) {
                if !proved(&z3, &dir, &c, &all) {
                    undecided.push(c.name);
                }
            }
        }
    }
    std::fs::remove_dir_all(&dir).ok();
    println!(
        "| all | {} → {} | {} → {} |",
        sums[0], sums[1], sums[2], sums[3]
    );
    println!("suite-opt: undecided: {undecided:?}");
}
