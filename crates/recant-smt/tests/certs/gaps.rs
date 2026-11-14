//! The lifter's second fixture (issue #156,
//! `crates/recant-lift-kernels/src/gaps.rs`, compiled as the crate `gaps`)
//! under the solver: the LLVM reading of `llvm.abs`, `llvm.bitreverse`,
//! `udiv` and `urem` against native code; the lift and backend
//! certificates of every function of it that lifts; and the unrolled
//! loops, which the checker unrolls by the lifter's statement
//! (`Lifted::unrolled`), never by a count of its own. Needs Z3 for
//! the proofs (scripts/smt/setup.sh).

#[path = "../../../recant-lift-kernels/src/gaps.rs"]
#[allow(dead_code)] // the refused functions are read from the IR only
mod fixture;

use crate::support::{demangled, gaps_ir, gaps_lifted as lifted, prove, solved, z3};
use recant_lift::{Lifted, Unrolled};
use recant_smt::cert::{self, Certificate, Claim, LiftError, Outcome};
use recant_smt::model::{Response, Val, responses};
use recant_smt::smtlib::{Script, eq, lit};
use recant_smt::{llvm_ir, llvm_walk, sim_backend, sim_lift};

/// The function at Rust path `path`.
fn one(path: &str) -> (llvm_ir::Func, Lifted) {
    let (_, f, l) = lifted()
        .into_iter()
        .find(|(s, _, _)| demangled(s) == path)
        .unwrap_or_else(|| panic!("{path} lifts"));
    (f, l)
}

/// Without the lifter's statement the checker has no copy of the header
/// for an iteration's top, and refuses the certificate; with a header it
/// does not know, or a count of 0, it refuses too; the whole-run form
/// refuses the loop.
#[test]
fn the_unrolling_is_the_lifters_statement() {
    let (f, l) = one("gaps::ops_const_loop");
    let want = [Unrolled {
        block: "bb5".to_string(),
        times: 8,
        steps: None,
    }];
    assert_eq!(l.unrolled, want);
    let mut none = l.clone();
    none.unrolled.clear();
    let e = sim_lift::lift(&f, &none, "no statement").expect_err("refused");
    assert!(e.to_string().contains("no LLVM block %bb5~0"), "{e}");
    let c = l.checked().expect("checked");
    let e = recant_smt::cert_lift::lift(&f, &c, &recant_smt::cert_lift::Io::of(&l), "raw")
        .expect_err("refused");
    assert!(matches!(e, LiftError::Loop(_)), "{e}");
    let mut wrong = l.clone();
    wrong.unrolled[0].block = "bb4".to_string();
    assert!(sim_lift::lift(&f, &wrong, "no such header").is_err());
    let mut zero = l.clone();
    zero.unrolled[0].times = 0;
    assert!(sim_lift::lift(&f, &zero, "zero times").is_err());
}

/// Near misses on the unrolling: the lifter's statement proves; one
/// iteration short, the checker has no copy for the last iteration's top
/// and refuses; the tops of iterations 0 and 1 swapped name values that
/// iteration does not have (refused); a branch fact flipped at iteration
/// 1's top is refuted.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_wrong_unrolling_statement_is_refused_or_refuted() {
    let z3 = z3();
    for path in ["gaps::ops_const_loop", "gaps::ops_halve"] {
        let (f, l) = one(path);
        let ok = cert::prove(&z3, &sim_lift::lift(&f, &l, path).expect("built")).expect("ran");
        assert_eq!(ok.outcome, Outcome::Proved, "{path}");
        let mut short = l.clone();
        short.unrolled[0].times -= 1;
        let e = sim_lift::lift(&f, &short, path).expect_err("refused");
        assert!(e.to_string().contains("no LLVM block"), "{path}: {e}");
        let mut swapped = l.clone();
        swapped.headers[0].iteration = Some(1);
        swapped.headers[1].iteration = Some(0);
        assert!(
            sim_lift::lift(&f, &swapped, path).is_err(),
            "{path} swapped"
        );
        // iteration 1's top states that iteration 0 took the exit
        let mut flipped = l.clone();
        flipped.headers[1].facts[0].1 ^= true;
        let c = sim_lift::lift(&f, &flipped, path).expect("built");
        let v = cert::prove(&z3, &c).expect("ran");
        assert!(
            matches!(v.outcome, Outcome::Refuted(_)),
            "{path} flipped: {:?}",
            v.outcome
        );
        println!(
            "gaps: {path}: proved in {:.2} s; short and swapped refused; a flipped fact refuted",
            ok.secs
        );
    }
}

/// The checker's LLVM reading's result on `args` (`sym` of the fixture),
/// from the solver.
fn llvm_result(sym: &str, args: &[u32]) -> u64 {
    let f = llvm_ir::read(gaps_ir(), sym).expect("read");
    let mut s = Script::new();
    let r = llvm_walk::encode(&mut s, &f, "p").expect("encoded");
    for ((p, a), q) in r.params.iter().zip(args).zip(&f.params) {
        s.assert(&eq(p, &lit(q.width, u64::from(*a))));
    }
    for (n, t) in &r.pre {
        s.assert_named(n, t);
    }
    s.raw(&format!("(check-sat)\n(get-value ({}))", r.rets[0]));
    let ans = solved(s.text()).expect("z3");
    match responses(&ans.stdout).expect("answers").as_slice() {
        [Response::Status(sat), Response::Values(v)] if sat == "sat" => match v[0].1 {
            Val::Bv(b) => u64::try_from(b).expect("a 64-bit word"),
            Val::Bool(_) => panic!("a word"),
        },
        other => panic!("{sym}{args:x?}: {other:?}"),
    }
}

/// The checker's reading of `llvm.abs` (both flags; the poison of
/// `is_int_min_poison` is discarded by rustc's select, so every input
/// has a result), `llvm.bitreverse` and the divisions agrees with native
/// code, independently of the lifter.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn llvm_reading_of_the_new_operators_agrees_with_native_code() {
    let sym = |p: &str| {
        llvm_ir::defines(gaps_ir())
            .into_iter()
            .find(|s| demangled(s) == p)
            .unwrap_or_else(|| panic!("no {p}"))
    };
    let (abs, rev, div, div8) = (
        sym("gaps::ops_abs"),
        sym("gaps::ops_rev"),
        sym("gaps::ops_divide"),
        sym("gaps::ops_divide8"),
    );
    let edges = [
        0,
        1,
        0x7f,
        0x80,
        0xff,
        0x8000_0000,
        0x8000_0001,
        0xffff_ffff,
    ];
    let w = crate::support::words(24, 31);
    for (i, &x) in edges.iter().chain(&w).enumerate() {
        let y = w[i % w.len()];
        let want = fixture::ops_abs(x as i32, y as u8 as i8) as u32;
        assert_eq!(
            llvm_result(&abs, &[x, y & 0xff]),
            u64::from(want),
            "abs {x:x}"
        );
        let want = fixture::ops_rev(x, y as u16, (y >> 16) as u8);
        let args = [x, y & 0xffff, (y >> 16) & 0xff];
        assert_eq!(llvm_result(&rev, &args), u64::from(want), "rev {x:x}");
        let args = [x, y >> (i % 32), y & 0xffff, x & 0xff];
        let want = fixture::ops_divide(args[0], args[1], args[2] as u16, args[3] as u8);
        assert_eq!(
            llvm_result(&div, &args),
            u64::from(want),
            "divide {args:x?}"
        );
        let want = fixture::ops_divide8(x as u8, y as u8);
        let args = [x & 0xff, y & 0xff];
        assert_eq!(
            llvm_result(&div8, &args),
            u64::from(want),
            "divide8 {args:x?}"
        );
    }
}

/// The claims Z3 decides in neither form within its limits, by function
/// and simulation claim. `ops_divide`'s lift: a 32-bit and a 16-bit
/// restoring division by a run-time divisor against `bvurem`/`bvudiv`
/// (alone, at 12 bits it takes Z3 15 s, at 14 bits more than 50 s).
/// (`ops_divide8`'s backend proves since its statements' code runs as
/// their checked effect, #170.) Each stays here only while it is
/// undecided: the test fails if one is refuted, or proves.
const UNDECIDED: &[(&str, Claim)] = &[];

/// The fixture's wrong bound guess (`a_wrong_bound_guess_is_refuted`).
const WRONG: &str = "gaps::wrong_bound";

/// A bound guess that is wrong (`wrong_bound`: the lifter states 33
/// iterations, the loop runs `n`) is refuted; only the whole-function
/// bound claim says so (each segment allows a stop where the LLVM run
/// goes past the unrolling).
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_wrong_bound_guess_is_refuted() {
    let (f, l) = one(WRONG);
    let v = cert::prove(&z3(), &sim_lift::lift(&f, &l, WRONG).expect("built")).expect("ran");
    assert!(matches!(v.outcome, Outcome::Refuted(_)), "{:?}", v.outcome);
}

/// A statement one iteration longer than the program's copies: the
/// checker's unrolling has an iteration the lifted program stops before,
/// so from the last mark the R-MIR run may stop where the LLVM run goes on
/// within the unrolling. Only the bounded-mode stop claim (a segment stops
/// only past the unrolling) refutes it: the whole-function bound holds.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_stop_within_the_unrolling_is_refuted() {
    let (f, mut l) = one("gaps::ops_const_loop");
    l.unrolled[0].times += 1;
    let c = sim_lift::lift(&f, &l, "one longer").expect("built");
    let v = cert::prove(&z3(), &c).expect("ran");
    assert!(matches!(v.outcome, Outcome::Refuted(_)), "{:?}", v.outcome);
}

/// No precondition of the new operators leaves out an input the caller
/// may pass, and no result is poison: under the parameter ranges, every
/// other precondition holds (no division by zero) and the result is not
/// poison (`llvm.abs` with the flag false is never poison at INT_MIN; with
/// it true rustc's select drops the poison).
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn the_new_operators_exclude_no_valid_input() {
    use recant_smt::smtlib::{and, not};
    for p in [
        "gaps::ops_abs",
        "gaps::ops_rev",
        "gaps::ops_divide",
        "gaps::ops_divide8",
    ] {
        let (f, _) = one(p);
        let mut s = Script::new();
        let r = llvm_walk::encode(&mut s, &f, "p").expect("encoded");
        let (ranges, rest): (Vec<_>, Vec<_>) =
            r.pre.iter().partition(|(n, _)| n.starts_with("pre_range_"));
        for (n, t) in &ranges {
            s.assert_named(n, t);
        }
        s.raw("(check-sat)");
        let mut rest: Vec<String> = rest.iter().map(|(_, t)| t.clone()).collect();
        rest.push(not(&r.ret_poison[0]));
        s.assert(&not(&and(&rest)));
        s.raw("(check-sat)");
        let ans = solved(s.text()).expect("z3");
        let got: Vec<&str> = ans.stdout.split_whitespace().collect();
        assert_eq!(got, ["sat", "unsat"], "{p}");
    }
}

/// Is `c` proved? `false` when Z3 does not decide it within its limits
/// (its time, or its memory: exit status 101); a refuted or vacuous claim
/// fails the test.
fn proved(z3: &recant_smt::solver::Z3, c: &Certificate) -> bool {
    let v = match prove(z3, c) {
        Ok(v) => v,
        Err(e) if e.contains("exit status: 101") => {
            println!("gaps: {:<40} undecided (the memory limit)", c.name);
            return false;
        }
        Err(e) => panic!("{}: {e}", c.name),
    };
    match &v.outcome {
        Outcome::Proved => {
            println!(
                "gaps: {:<40} {:?} proved in {:.3} s",
                c.name, c.claim, v.secs
            );
            true
        }
        Outcome::Unknown(why) => {
            println!("gaps: {:<40} {:?} undecided ({why})", c.name, c.claim);
            false
        }
        Outcome::Refuted(cex) => panic!("{}: refuted; {cex:x?}", c.name),
        Outcome::Vacuous => panic!("{}: the premises contradict each other", c.name),
    }
}

/// Every function of the fixture that lifts: its lift, backend and
/// backend-back claims, each proved in the simulation form or, where that
/// is not proved, the whole-run form (for a loop-free program; the LLVM
/// function unrolled by the lifter's statement). The whole-run form is
/// then run only where it can help (#196); its cross-check of the
/// simulation form is the audit run's
/// (`backend_audit::gaps_whole_run_backend_certificates_agree_with_the_simulation_forms`).
/// The [`UNDECIDED`] ones are
/// only checked to exist here (`opt_in_gaps_undecided_claims_stay_undecided`
/// runs them).
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn gaps_lift_and_backend_certificates() {
    gaps_claims(false);
}

/// The [`UNDECIDED`] claims of the fixture, run (#170): each stays
/// undecided in both forms, and none is refuted. Opt-in, named as such
/// (the solver suite skips `opt_in_`): an undecided query need not stop at
/// its rlimit; it runs under the hang guard.
#[test]
#[ignore = "audit: the fixture's undecided claims, run under the hang guard"]
fn opt_in_gaps_undecided_claims_stay_undecided() {
    gaps_claims(true);
}

/// The fixture's claims: every one but the [`UNDECIDED`] ones, which are
/// only counted (`only_undecided` false), or only those (true).
fn gaps_claims(only_undecided: bool) {
    let z3 = z3();
    // the functions at once (#194), each one's claims in order
    let one = |(sym, f, l): &(String, recant_smt::llvm_ir::Func, Lifted)| {
        let (mut done, mut undecided) = (0, Vec::new());
        let what = demangled(sym);
        if what == WRONG {
            return (0, Vec::new());
        }
        let c = l.checked().expect("checked");
        let p = recant_backend::compile(&c).unwrap_or_else(|e| panic!("{what}: {e}"));
        let free = l.headers.is_empty();
        // the lift by the structural check, loops included (#180); the
        // whole-function and `lift-sim` forms are the audit's
        let wholes: [Option<Certificate>; 3] = match free {
            true => [
                None,
                recant_smt::backend_cert::backend(&c, &p, &what).ok(),
                recant_smt::backend_cert::backend_back(&p, &what).ok(),
            ],
            false => [None, None, None],
        };
        let sims = [
            recant_smt::lift_struct::certificate(f, l, &what).unwrap_or_else(|e| panic!("{e}")),
            sim_backend::backend(&c, &p, &what).unwrap_or_else(|e| panic!("{what}: {e}")),
            sim_backend::backend_back(&c, &p, &what).unwrap_or_else(|e| panic!("{what}: {e}")),
        ];
        // each claim with whether it is listed UNDECIDED
        let forms: Vec<(&Option<Certificate>, &Certificate, bool)> = (wholes.iter().zip(&sims))
            .map(|(w, s)| {
                let listed = UNDECIDED.iter().any(|(n, k)| *n == what && *k == s.claim);
                (w, s, listed)
            })
            .collect();
        // the three claims at once too (#218), read in order
        let tried = recant_smt::cert_par::each(&forms, |(w, s, listed)| {
            // the listed ones run only in the opt-in test, the rest only here;
            // the simulation form first (#196): the whole-run form can help
            // only where it is not proved, and is tried only there
            (*listed == only_undecided)
                .then(|| proved(&z3, s) || w.as_ref().is_some_and(|w| proved(&z3, w)))
        });
        for ((_, s, listed), ok) in forms.iter().zip(tried) {
            let listed = *listed;
            let Some(ok) = ok else {
                if listed {
                    undecided.push(format!("{what} {:?}", s.claim));
                }
                continue;
            };
            match (ok, listed) {
                (true, false) => done += 1,
                (false, true) => undecided.push(format!("{what} {:?}", s.claim)),
                (true, true) => panic!("{what} {:?} proves now: take it off UNDECIDED", s.claim),
                (false, false) => panic!("{what} {:?}: neither form proved", s.claim),
            }
        }
        (done, undecided)
    };
    let (mut done, mut undecided) = (0, Vec::new());
    for (d, u) in recant_smt::cert_par::each(&lifted(), one) {
        done += d;
        undecided.extend(u);
    }
    assert_eq!(
        undecided.len(),
        UNDECIDED.len(),
        "every listed claim exists"
    );
    println!("gaps: {done} claims proved; undecided: {undecided:?}");
}

/// Two arguments of a fixture function.
type Args = [u64; 2];

/// The guarded panics of the fixture (#212): each function, an input
/// native code panics on, one it does not, and the other preconditions
/// that also exclude the panicking inputs (`panic_divide`'s guard is the
/// one of its division, whose divisor of 0 is undefined behaviour).
const PANICS: &[(&str, Args, Args, &[&str])] = &[
    ("gaps::panic_divide", [5, 0], [5, 1], &["pre_divide_"]),
    ("gaps::panic_guard", [1, 2], [2, 1], &[]),
];

/// A run that would panic breaks its precondition, and that is reported:
/// - the reading states one `pre_panic_*` precondition, false on an input
///   native code panics on, true on one it does not;
/// - the whole-function lift certificate is proved; with the precondition
///   (and any other that excludes the same inputs) taken out of its
///   query it is refuted, and the counterexample is an input on which
///   native code panics;
/// - the structural check refuses a lifted program that does not state
///   the panic, states one more, or states it on the other value of the
///   condition.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_run_that_would_panic_breaks_its_precondition() {
    let z3 = z3();
    for (path, bad, good, also) in PANICS {
        let (f, l) = one(path);
        for (args, holds) in [(bad, false), (good, true)] {
            let mut s = Script::new();
            let r = llvm_walk::encode(&mut s, &f, "p").expect("encoded");
            let panic: Vec<&String> = r
                .pre
                .iter()
                .filter(|(n, _)| n.starts_with("pre_panic_"))
                .map(|(_, t)| t)
                .collect();
            assert_eq!(panic.len(), 1, "{path}: {:?}", r.pre);
            for (p, v) in r.params.iter().zip(args) {
                s.assert(&eq(p, &lit(8, *v)));
            }
            s.assert(panic[0]);
            s.raw("(check-sat)");
            let ans = solved(s.text()).expect("z3");
            let want = if holds { "sat" } else { "unsat" };
            assert_eq!(ans.stdout.trim(), want, "{path}{args:?}");
        }
        let c = l.checked().expect("checked");
        let whole = recant_smt::cert_lift::lift(&f, &c, &recant_smt::cert_lift::Io::of(&l), path)
            .expect("built");
        assert_eq!(
            prove(&z3, &whole).expect("ran").outcome,
            Outcome::Proved,
            "{path}"
        );
        let dropped = Certificate {
            query: whole
                .query
                .lines()
                .filter(|q| {
                    let named = |p: &str| q.contains(&format!(":named {p}"));
                    !named("pre_panic_") && !also.iter().any(|p| named(p))
                })
                .collect::<Vec<_>>()
                .join("\n"),
            ..whole.clone()
        };
        assert_ne!(
            dropped.query, whole.query,
            "{path}: the precondition is named"
        );
        let Outcome::Refuted(cex) = prove(&z3, &dropped).expect("ran").outcome else {
            panic!("{path}: a lost panic precondition is not refuted");
        };
        let arg = |i: usize| match cex.iter().find(|(n, _)| *n == format!("p{i}")) {
            Some((_, recant_smt::model::Val::Bv(v))) => *v as u8,
            other => panic!("{path}: p{i} {other:?} in {cex:?}"),
        };
        let native = match *path {
            "gaps::panic_divide" => fixture::panic_divide,
            _ => fixture::panic_guard,
        };
        let (a, b) = (arg(0), arg(1));
        assert!(
            std::panic::catch_unwind(|| native(a, b)).is_err(),
            "{path}({a}, {b})"
        );
        let mut unstated = l.clone();
        unstated.panics.clear();
        let e = recant_smt::lift_struct::certificate(&f, &unstated, path).expect_err("refused");
        assert!(e.contains("the lifter states []"), "{path}: {e}");
        let mut extra = l.clone();
        extra.panics.push(recant_lift::panic::Panic {
            block: "elsewhere".into(),
            ..l.panics[0].clone()
        });
        let e = recant_smt::lift_struct::certificate(&f, &extra, path).expect_err("refused");
        assert!(e.contains("\"elsewhere\""), "{path}: {e}");
        let mut flipped = l.clone();
        flipped.panics[0].on = false;
        let e = recant_smt::lift_struct::certificate(&f, &flipped, path).expect_err("refused");
        assert!(e.contains("is not stated by the lifter"), "{path}: {e}");
    }
}

/// A panic block nothing guards (in the entry block, or named by no
/// branch) is refused by this crate's reading too (#212), apart from the
/// lifter's refusal of the same IR.
#[test]
fn a_panic_no_branch_guards_is_refused_by_the_reading() {
    let bodies = [
        "start:\n  tail call void @p() #1\n  unreachable\nbb1:\n  ret i32 %x\n",
        "start:\n  br label %bb1\ndead:\n  tail call void @p() #1\n  unreachable\nbb1:\n  ret i32 %x\n",
    ];
    // rustc's printed form of the call, its `declare` and its group (#509)
    let group = "attributes #0 = { cold noinline noreturn nonlazybind uwtable \"probe-stack\"=\"inline-asm\" \"target-cpu\"=\"x86-64\" }";
    for (body, why) in bodies.iter().zip(["every run panics", "no branch reaches"]) {
        let ir = format!(
            "target datalayout = \"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"\ndefine i32 @f(i32 noundef %x) {{\n{body}}}\n\ndeclare void @p() unnamed_addr #0\n\n{group}\n"
        );
        let e = llvm_ir::read(&ir, "f").expect_err("refused");
        assert!(e.contains(why), "{body}: {e}");
    }
}

/// A guarded panic inside a loop the lifter unrolls (#212,
/// `panic_in_loop`): its `lift-sim` certificate is proved; with its
/// `pre_*panic_*` preconditions taken out of the query it is refuted (the
/// segments claim that no run panics), on an input native code panics on.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_guarded_panic_in_an_unrolled_loop_is_a_stated_precondition() {
    let path = "gaps::panic_in_loop";
    let (f, l) = one(path);
    let z3 = z3();
    let c = sim_lift::lift(&f, &l, path).expect("built");
    assert_eq!(prove(&z3, &c).expect("ran").outcome, Outcome::Proved);
    let lines: Vec<&str> = c.query.lines().collect();
    let kept: Vec<&str> = lines
        .iter()
        .copied()
        .filter(|q| !(q.contains(":named pre_") && q.contains("panic_")))
        .collect();
    assert!(
        lines.len() - kept.len() >= 5,
        "a precondition per unrolled copy"
    );
    let dropped = Certificate {
        query: kept.join("\n"),
        ..c.clone()
    };
    let Outcome::Refuted(cex) = prove(&z3, &dropped).expect("ran").outcome else {
        panic!("a lost panic precondition in a loop is not refuted");
    };
    // the whole-function bound encoding names the parameters `b0`, `b1`
    let arg = |n: &str| match cex.iter().find(|(m, _)| m == n) {
        Some((_, recant_smt::model::Val::Bv(v))) => *v as u32,
        other => panic!("{n}: {other:?}"),
    };
    let (x, k) = (arg("b0"), arg("b1"));
    assert!(
        std::panic::catch_unwind(|| fixture::panic_in_loop(x, k)).is_err(),
        "panic_in_loop({x:#x}, {k:#x}) does not panic"
    );
}
