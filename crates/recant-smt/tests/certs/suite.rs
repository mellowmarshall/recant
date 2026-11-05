//! The differential suite (issue #154) under the solver: every algorithm
//! the suite's table says lifts (`crates/recant-lift/tests/support/
//! suite.rs`, the one table) gets its lift certificate (`lift` when its IR
//! is loop-free, `lift-sim` when it has a loop) and its backend
//! certificates (`backend` and `backend-back`, or `backend-sim` and
//! `backend-back-sim` with a loop), proved by Z3 and checked again from
//! the kept files. `--opt` on the suite: the op counts before and after
//! (printed for the record), each optimized program proved against its
//! original by the `rewrite` certificate, and run against native code on
//! the vectors and the sweep. The counts come from the table,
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
use recant_smt::cert::{self, Certificate, Claim, Outcome};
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

/// The start of the PISA-T encoder's refusal of a run with too many paths
/// (an unrolled loop's nested branches): such a claim has its simulation
/// form only.
const TOO_MANY_PATHS: &str = "PISA-T: the run is too long to encode";

/// The PISA-T length (in instruction words) up to which routine
/// `cargo test` builds an algorithm's backend queries twice
/// ([`suite_certificate_queries_are_built_and_the_same_on_every_build`]);
/// a longer program's are built twice by the ignored
/// [`the_largest_programs_backend_queries_are_the_same_on_every_build`]
/// (minutes each; PLAYBOOK §15's Tier 1 bound). Its lift queries stay in
/// the routine test.
const ROUTINE_WORDS: usize = 1 << 16;

/// Are `x`'s backend queries built in the routine test ([`ROUTINE_WORDS`])?
fn routine(x: &Accepted) -> bool {
    x.compiled.program.machine.prog.len() <= ROUTINE_WORDS
}

/// The claims of every accepted algorithm: lift (`lift`, `lift-sim`),
/// and, when `backend`, backend forward (`backend`, `backend-sim`) and
/// backward (`backend-back`, `backend-back-sim`); how many have a loop;
/// and how many loop-free claims have no whole-run form
/// ([`TOO_MANY_PATHS`]).
fn claims(all: &[&Accepted], backend: bool) -> (Vec<Forms>, usize, usize) {
    let (mut out, mut looped, big) = (Vec::new(), 0, std::cell::Cell::new(0));
    for &x in all {
        let (l, p, n) = (&x.lifted, &x.compiled, name(x.algo));
        let c = l.checked().expect("checked");
        let free = l.headers.is_empty();
        looped += usize::from(!free);
        let or = |r: Result<Certificate, String>| r.unwrap_or_else(|e| panic!("{n}: {e}"));
        // the whole-run forms only for a loop-free program (built lazily:
        // the PISA-T path encoding of a program with loops is not refused
        // at once)
        let whole = |r: &dyn Fn() -> Result<Certificate, String>| match free {
            false => None,
            true => match r() {
                Ok(c) => Some(c),
                Err(e) if e.starts_with(TOO_MANY_PATHS) => {
                    big.set(big.get() + 1);
                    None
                }
                Err(e) => panic!("{n}: {e}"),
            },
        };
        let widths = (l.out(), l.out_width);
        let s = |e: &dyn std::fmt::Display| e.to_string();
        out.push(Forms {
            whole: whole(&|| cert::lift(&x.func, &c, &l.inputs, widths, &n).map_err(|e| s(&e))),
            sim: or(sim_lift::lift(&x.func, l, &n).map_err(|e| s(&e))),
        });
        if !backend {
            continue;
        }
        out.push(Forms {
            whole: whole(&|| backend_cert::backend(&c, p, &n).map_err(|e| s(&e))),
            sim: or(sim_backend::backend(&c, p, &n).map_err(|e| s(&e))),
        });
        out.push(Forms {
            whole: whole(&|| backend_cert::backend_back(p, &n).map_err(|e| s(&e))),
            sim: or(sim_backend::backend_back(&c, p, &n).map_err(|e| s(&e))),
        });
    }
    (out, looped, big.get())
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
        end[l.out()] = x.algo.native.call(&args);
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
    let v = match cert::prove(z3, c) {
        Ok(v) => v,
        // Z3's exit status at its `-memory:` limit (ERR_MEMOUT)
        Err(e) if e.contains("exit status: 101") => {
            println!("suite: {:<40} undecided (the memory limit)", c.name);
            return false;
        }
        Err(e) => panic!("{}: {e}", c.name),
    };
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

/// The texts' hashes of certificates, so one build at a time is held.
fn digest(fs: &[Forms]) -> Vec<u64> {
    use std::hash::{Hash, Hasher};
    fs.iter()
        .map(|c| {
            let mut h = std::collections::hash_map::DefaultHasher::new();
            c.sim.query.hash(&mut h);
            c.whole.as_ref().map(|w| &w.query).hash(&mut h);
            h.finish()
        })
        .collect()
}

/// Every certificate of the suite is built, twice with the same text (no
/// solver): per accepted algorithm, three claims in the simulation form,
/// and in the whole-run form when it has no loop; the backend claims of a
/// program past [`ROUTINE_WORDS`] in the ignored test that follows. The
/// refusals are printed for the record.
#[test]
fn suite_certificate_queries_are_built_and_the_same_on_every_build() {
    let all = accepted();
    // one algorithm at a time: the unrolled ones' queries are tens of MB
    let (mut n, mut looped, mut big, mut wholes) = (0, 0, 0, 0);
    let (mut free_claims, mut large) = (0, Vec::new());
    for x in &all {
        let backend = routine(x);
        if !backend {
            large.push(x.algo.path);
        }
        let (a, l, g) = claims(&[x], backend);
        (n, looped, big) = (n + a.len(), looped + l, big + g);
        if x.lifted.headers.is_empty() {
            free_claims += a.len();
        }
        wholes += a.iter().filter(|c| c.whole.is_some()).count();
        let first = digest(&a);
        drop(a);
        assert_eq!(first, digest(&claims(&[x], backend).0), "{}", x.algo.path);
    }
    assert_eq!(n, 3 * all.len() - 2 * large.len());
    assert_eq!(wholes, free_claims - big);
    println!(
        "suite: {} accepted, {looped} with a loop, {big} loop-free claims in the simulation form only; backend queries in the ignored test: {large:?}",
        all.len()
    );
    for r in ALGOS {
        match r.expect {
            Expect::Lifts => {}
            Expect::Uncertified(w) => println!("suite: not certified: {}: {w}", r.path),
            Expect::NotInPlace(w) | Expect::Unstructured(w) => {
                println!("suite: refused: {}: {w}", r.path)
            }
        }
    }
}

/// The backend queries of each accepted program past [`ROUTINE_WORDS`]
/// are built twice with the same text (no solver), the part of the
/// routine test above that is too slow for routine `cargo test`.
#[test]
#[ignore = "minutes: the backend queries of the programs past ROUTINE_WORDS"]
fn the_largest_programs_backend_queries_are_the_same_on_every_build() {
    let all = accepted();
    let large: Vec<&Accepted> = all.iter().filter(|x| !routine(x)).collect();
    for x in &large {
        let (a, _, _) = claims(&[x], true);
        assert_eq!(a.len(), 3, "{}", x.algo.path);
        let first = digest(&a);
        drop(a);
        assert_eq!(first, digest(&claims(&[x], true).0), "{}", x.algo.path);
    }
    let names: Vec<&str> = large.iter().map(|x| x.algo.path).collect();
    println!("suite: backend queries built twice: {names:?}");
}

/// The claims Z3 decides in neither form within its limits (60 s and
/// 1024 MB a query), by algorithm and simulation claim (the table's
/// `Uncertified` algorithms are not built at all). Each listed one stays
/// only while it is undecided: the test fails if it is refuted, or
/// proves. `modexp16`'s lift: 33 iterations, each with two 32-bit `urem`
/// by a run-time modulus (#158); one query reaches the time limit. Its
/// backend claims prove.
const UNDECIDED: &[(&str, Claim)] = &[("suite::arith::modexp16", Claim::LiftSim)];

/// Every claim of every accepted algorithm is proved, in the whole-run
/// form or, when Z3 does not decide that one (or there is none), in the
/// simulation form; but the [`UNDECIDED`] ones, which neither form
/// decides (and none refutes). The claims that needed the simulation
/// form are printed.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn suite_lift_and_backend_certificates() {
    let all = accepted();
    let (z3, dir) = (z3(), cert_dir("suite"));
    let (mut by_sim, mut undecided, mut total) = (Vec::new(), Vec::new(), 0);
    // one algorithm's claims at a time (the unrolled ones are large), the
    // algorithms with an undecided claim last (their queries are the
    // largest, and the memory they leave behind is the test's peak)
    let has_undecided = |x: &&Accepted| UNDECIDED.iter().any(|(p, _)| *p == x.algo.path);
    let (late, early): (Vec<&Accepted>, Vec<&Accepted>) = all.iter().partition(has_undecided);
    for c in early
        .into_iter()
        .chain(late)
        .flat_map(|x| claims(&[x], true).0)
    {
        let c = &c;
        total += 1;
        let listed = UNDECIDED
            .iter()
            .any(|(p, k)| c.sim.name == format!("suite {p}") && c.sim.claim == *k);
        if listed {
            let whole = c.whole.as_ref().is_some_and(|w| proved(&z3, &dir, w, &all));
            let sim = whole || proved(&z3, &dir, &c.sim, &all);
            assert!(
                !sim,
                "{} {:?} proves now: take it off UNDECIDED",
                c.sim.name, c.sim.claim
            );
            undecided.push(format!("{} {:?}", c.sim.name, c.sim.claim));
            continue;
        }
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
    assert_eq!(
        undecided.len(),
        UNDECIDED.len(),
        "every listed claim exists"
    );
    println!(
        "suite: {} claims proved, {} of them in the simulation form: {by_sim:?}; undecided: {undecided:?}",
        total - undecided.len(),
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
        let out = x.algo.native.call(&args);
        if let Some(holds) = x.algo.holds {
            assert!(holds(&args, out), "{}{args:x?}", x.algo.path);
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

/// The accepted algorithms `--opt` is not run on, with the reason. Each
/// must be accepted (the test fails on a stale entry).
const NOT_OPTIMIZED: &[(&str, &str)] = &[(
    "suite::arith::modexp16",
    "824,553 PISA-T instructions: the optimizer compiles the whole module for each candidate rewrite (`recant_opt::cost::of`), one compile takes 11 s in a debug build, and `pipeline::optimize` did not finish in 30 minutes",
)];

/// `--opt` on the suite: R-MIR word operations and PISA-T instructions
/// before and after both passes, printed as a table; every changed block
/// proved against its original (`rewrite`) or, when Z3 does not decide it
/// within its limits, listed (`--opt` with Z3 would refuse that rewrite);
/// never refuted. Both programs run as native code. Not on the
/// [`NOT_OPTIMIZED`] algorithms.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn suite_op_counts_with_and_without_opt() {
    let all = accepted();
    for (p, why) in NOT_OPTIMIZED {
        assert!(all.iter().any(|x| x.algo.path == *p), "{p}: not accepted");
        println!("suite-opt: not optimized: {p}: {why}");
    }
    let (z3, dir) = (z3(), cert_dir("suite-opt"));
    let (mut sums, mut undecided) = ([0usize; 4], Vec::new());
    println!("| algorithm | R-MIR ops | PISA-T instructions |");
    println!("|---|---|---|");
    let listed = |x: &&Accepted| NOT_OPTIMIZED.iter().any(|(p, _)| *p == x.algo.path);
    for x in all.iter().filter(|x| !listed(x)) {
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
