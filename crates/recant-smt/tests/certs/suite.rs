//! The differential suite (issue #154) under the solver: every algorithm
//! the suite's table says lifts (`crates/recant-lift/tests/support/
//! suite.rs`, the one table) gets its lift certificate (`lift` when its IR
//! is loop-free, `lift-sim` when it has a loop) and its backend
//! certificates (`backend-sim` with the structural check, #170; and
//! `backend-back`, or `backend-back-sim` with a loop), proved by Z3 (the audit run checks the
//! kept answers again). `--opt` on the suite: the op counts before and after
//! (printed for the record), each optimized program proved against its
//! original by the `rewrite` certificate, and run against native code on
//! the vectors and the sweep. The counts come from the table,
//! not from constants here. Needs Z3 for the proofs
//! (scripts/smt/setup.sh).

use crate::rewrite::certs;
use crate::support::suite::{Algo, Expect, algo, algos, sweep};
use crate::support::suite_vectors::vectors;
use crate::support::{Accepted, LIMIT, SIM_FIRST, accepted, prove, z3};
use recant_backend::exec::Outcome as Emu;
use recant_emu::machine::Dir as EmuDir;
use recant_lift::FUEL;
use recant_mir::interp::run;
use recant_mir::ir::{Dir, Module};
use recant_mir::wf::{self, Checked};
use recant_opt::{cost, pipeline};
use recant_smt::cert::{Certificate, Claim, Outcome};
use recant_smt::solver::Z3;
use recant_smt::{backend_cert, lift_struct, sim_backend};

/// The iteration budget of an interpreter run.
const BUDGET: u32 = 1 << 12;

/// The certificate name of an algorithm.
fn name(a: &Algo) -> String {
    format!("suite {}", a.path)
}

/// One claim about an accepted algorithm, in its two forms: the whole-run
/// certificate (only for loop-free IR and R-MIR) and the simulation
/// certificate (any program). The whole-run form is tried first; the
/// simulation form when it has none or Z3 does not decide it (the claims
/// of [`SIM_FIRST`]: the other way round).
#[derive(Clone)]
struct Forms {
    whole: Option<Certificate>,
    sim: Certificate,
}

/// The start of the PISA-T encoder's refusal of a run with too many paths
/// (an unrolled loop's nested branches): such a claim has its simulation
/// form only.
const TOO_MANY_PATHS: &str = "PISA-T: the run is too long to encode";

/// The accepted algorithms whose backend queries (`backend` and
/// `backend-back`, each form) are built twice only by the Tier 2 tests
/// [`tier2_the_largest_programs_backend_queries_are_the_same_on_every_build`]
/// and [`tier2_the_largest_programs_backend_back_queries_are_the_same_on_every_build`]
/// (scripts/ship/tiers.md), not by the Tier 1 test: two builds take
/// minutes. Their lift queries stay in the Tier 1 test. Each listed one
/// must be accepted.
const LARGE: &[&str] = &["suite::arith::modexp16", "suite::arith::fix16_div"];

/// Are `x`'s backend queries built in the Tier 1 test (not [`LARGE`])?
fn routine(x: &Accepted) -> bool {
    !LARGE.contains(&x.algo.path)
}

/// Which claims [`claims`] builds of each algorithm.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Which {
    /// The lift claim only.
    Lift,
    /// The lift claim and both backend claims.
    All,
    /// The backend forward claim only.
    Backend,
    /// The backend backward claim only.
    BackendBack,
}

/// One claim of an algorithm.
#[derive(Clone, Copy)]
enum Kind {
    Lift,
    Backend,
    BackendBack,
}

impl Which {
    /// The claims it names, in their order.
    fn kinds(self) -> &'static [Kind] {
        match self {
            Which::Lift => &[Kind::Lift],
            Which::All => &[Kind::Lift, Kind::Backend, Kind::BackendBack],
            Which::Backend => &[Kind::Backend],
            Which::BackendBack => &[Kind::BackendBack],
        }
    }
}

/// The claims of every accepted algorithm that `which` names: lift
/// (`lift`, `lift-sim`), backend forward (`backend`, `backend-sim`) and
/// backward (`backend-back`, `backend-back-sim`); how many have a loop;
/// and how many loop-free claims have no whole-run form
/// ([`TOO_MANY_PATHS`]). An algorithm's claims are built at once (#222),
/// and kept in their order.
fn claims(all: &[&Accepted], which: Which) -> (Vec<Forms>, usize, usize) {
    let (mut out, mut looped, mut big) = (Vec::new(), 0, 0);
    for &x in all {
        let c = x.lifted.checked().expect("checked");
        looped += usize::from(!x.lifted.headers.is_empty());
        for (f, refused) in recant_smt::cert_par::each(which.kinds(), |k| claim(x, &c, *k)) {
            out.push(f);
            big += usize::from(refused);
        }
    }
    (out, looped, big)
}

/// The claim `kind` of `x` (whose R-MIR, checked, is `c`), and whether
/// its whole-run form was refused ([`TOO_MANY_PATHS`]).
fn claim(x: &Accepted, c: &Checked, kind: Kind) -> (Forms, bool) {
    let (l, p, n) = (&x.lifted, &x.compiled, name(x.algo));
    let or = |r: Result<Certificate, String>| r.unwrap_or_else(|e| panic!("{n}: {e}"));
    let s = |e: &dyn std::fmt::Display| e.to_string();
    let sim = |sim| (Forms { whole: None, sim }, false);
    match kind {
        // the structural check and its lemmas, loops included (#178,
        // #180); the whole-function `lift` and `lift-sim` are the audit
        // run's cross-checks (tests/backend_audit)
        Kind::Lift => sim(or(lift_struct::certificate(&x.func, l, &n))),
        // the structural form only: the whole-run form is the audit
        // run's cross-check (tests/backend_audit.rs)
        Kind::Backend => sim(or(sim_backend::backend(c, p, &n).map_err(|e| s(&e)))),
        Kind::BackendBack => {
            // the whole-run form only for a loop-free program (the PISA-T
            // path encoding of a program with loops is not refused at once)
            let (whole, refused) = match l.headers.is_empty() {
                false => (None, false),
                true => match backend_cert::backend_back(p, &n).map_err(|e| s(&e)) {
                    Ok(w) => (Some(w), false),
                    Err(e) if e.starts_with(TOO_MANY_PATHS) => (None, true),
                    Err(e) => panic!("{n}: {e}"),
                },
            };
            let sim = or(sim_backend::backend_back(c, p, &n).map_err(|e| s(&e)));
            (Forms { whole, sim }, refused)
        }
    }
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

/// Is `c` proved? `false` when Z3
/// does not decide it within its limits; a refuted or vacuous claim fails
/// the test.
fn proved(z3: &Z3, c: &Certificate, all: &[Accepted]) -> bool {
    let v = match prove(z3, c) {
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
    println!(
        "suite: {:<40} {:?} proved ({form:<8}) in {:>7.3} s, rlimit {}",
        c.name, c.claim, v.secs, v.rlimit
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
/// and in the whole-run form when it has no loop (but the backend claims
/// of [`LARGE`]). The refusals are printed for the record.
#[test]
fn suite_certificate_queries_are_built_and_the_same_on_every_build() {
    let _budget = recant_meter::budget!();
    let all = accepted();
    // one algorithm at a time: the unrolled ones' queries are tens of MB
    let (mut n, mut looped, mut big, mut wholes) = (0, 0, 0, 0);
    let (mut free_claims, mut large, mut structural) = (0, Vec::new(), 0);
    for x in all {
        let which = if routine(x) { Which::All } else { Which::Lift };
        if which == Which::Lift {
            large.push(x.algo.path);
        }
        let (a, l, g) = claims(&[x], which);
        (n, looped, big) = (n + a.len(), looped + l, big + g);
        if x.lifted.headers.is_empty() {
            // the backend claim has no whole-run form here (the audit run's)
            free_claims += a.len() - usize::from(which == Which::All);
            // the lift claim of a program with no loop at all: the
            // structural form only (#178; the whole run is the audit's)
            structural += usize::from(x.lifted.unrolled.is_empty());
        }
        wholes += a.iter().filter(|c| c.whole.is_some()).count();
        let first = digest(&a);
        drop(a);
        assert_eq!(first, digest(&claims(&[x], which).0), "{}", x.algo.path);
    }
    large.sort_unstable();
    let mut listed = LARGE.to_vec();
    listed.sort_unstable();
    assert_eq!(large, listed, "every LARGE algorithm is accepted");
    assert_eq!(n, 3 * all.len() - 2 * large.len());
    assert_eq!(wholes, free_claims - big - structural);
    println!(
        "suite: {} accepted, {looped} with a loop, {big} loop-free claims in the simulation form only, {structural} lift claims in the structural form",
        all.len()
    );
    for r in algos() {
        match r.expect {
            Expect::Lifts => {}
            Expect::NotInPlace(w) => {
                println!("suite: refused: {}: {w}", r.path)
            }
        }
    }
}

/// The `backend` queries of each [`LARGE`] algorithm have the same text
/// when built twice (no solver).
#[test]
#[ignore = "tier2"]
fn tier2_the_largest_programs_backend_queries_are_the_same_on_every_build() {
    let _budget = recant_meter::budget!();
    large_built_twice(Which::Backend);
}

/// The `backend-back` queries of each [`LARGE`] algorithm have the same
/// text when built twice (no solver).
#[test]
#[ignore = "tier2"]
fn tier2_the_largest_programs_backend_back_queries_are_the_same_on_every_build() {
    let _budget = recant_meter::budget!();
    large_built_twice(Which::BackendBack);
}

/// The `which` claim of each [`LARGE`] algorithm, built twice at once (on
/// two threads, so the slower claim's two builds take the time of one):
/// the same text. The first build is the one the test binary shares
/// ([`large`], #222); the second is this test's own.
fn large_built_twice(which: Which) {
    let all = accepted();
    let large_ones: Vec<&Accepted> = all.iter().filter(|x| !routine(x)).collect();
    assert_eq!(
        large_ones.len(),
        LARGE.len(),
        "every LARGE algorithm is accepted"
    );
    let (first, second) = std::thread::scope(|s| {
        let first = s.spawn(recant_meter::carry(|| {
            let built = large(all, which.kinds()[0]).expect("a backend claim");
            built
                .iter()
                .map(|f| digest(std::slice::from_ref(f)))
                .collect::<Vec<_>>()
        }));
        let second = recant_smt::cert_par::each(&large_ones, |x| digest(&claims(&[x], which).0));
        (first.join().expect("the first build"), second)
    });
    // every LARGE algorithm compared: the zip below stops at the shorter
    assert_eq!(first.len(), large_ones.len(), "one shared claim each");
    for ((x, first), second) in large_ones.iter().zip(first).zip(second) {
        assert_eq!(second.len(), 1, "{}", x.algo.path);
        assert_eq!(first, second, "{}", x.algo.path);
    }
    let names: Vec<&str> = large_ones.iter().map(|x| x.algo.path).collect();
    println!("suite: backend queries built twice: {names:?}");
}

/// The [`LARGE`] algorithms' claims of `kind`, in the order of `all` (the
/// [`accepted`] ones, which the caller has read: read again here, they
/// would be charged twice), when it is a backend claim: built once per
/// test binary (#222), at once, and shared by
/// [`suite_lift_and_backend_certificates`] and the Tier 2 test of that
/// kind (each reader is charged the whole build, `recant_meter::Once`).
/// `None` for the lift claim, which is not shared.
fn large(all: &'static [Accepted], kind: Kind) -> Option<&'static [Forms]> {
    static SHARED: [recant_meter::Once<Vec<Forms>>; 2] =
        [recant_meter::Once::new(), recant_meter::Once::new()];
    let at = match kind {
        Kind::Lift => return None,
        Kind::Backend => 0,
        Kind::BackendBack => 1,
    };
    // each place is filled by the one kind that reads it
    let built = SHARED[at].get_or_init(|| {
        let large_ones: Vec<&Accepted> = all.iter().filter(|x| !routine(x)).collect();
        recant_smt::cert_par::each(&large_ones, |x| {
            claim(x, &x.lifted.checked().expect("checked"), kind).0
        })
    });
    Some(built)
}

/// Every claim of `x`, one of `all` (the [`accepted`] ones), in
/// [`Which::All`]'s order: a [`LARGE`] one's backend claims from
/// [`large`], the rest built here, at once.
fn all_claims(all: &'static [Accepted], x: &Accepted) -> Vec<Forms> {
    if routine(x) {
        return claims(&[x], Which::All).0;
    }
    let i = (all.iter().filter(|y| !routine(y)))
        .position(|y| y.algo.path == x.algo.path)
        .expect("a LARGE algorithm");
    let c = x.lifted.checked().expect("checked");
    recant_smt::cert_par::each(Which::All.kinds(), |k| match large(all, *k) {
        Some(built) => {
            assert_eq!(built[i].sim.name, name(x.algo), "the shared claim is x's");
            built[i].clone()
        }
        None => claim(x, &c, *k).0,
    })
}

/// The claims Z3 decides in neither form within its limits (the
/// fail-fast `solver::ATTEMPT_RLIMIT`, and 1024 MB a query), by algorithm and simulation claim (the table's
/// `NotInPlace` algorithms are not built at all). Each listed one stays
/// only while it is undecided: the test fails if it is refuted, or
/// proves. `modexp16`'s lift is proved now: its 32-bit run-time `urem`
/// lemmas are the division chain's (#158, `recant_smt::lift_div`), and so
/// is `fix16_div`'s lift. `fix16_div`'s backend claims (two loops unrolled
/// 33 times, each iteration a 64-bit restoring division in 32-bit words):
/// the `backend` whole-run and `backend-sim` queries reach the memory
/// limit, and so does `backend-back-sim`.
const UNDECIDED: &[(&str, Claim)] = &[
    ("suite::arith::fix16_div", Claim::BackendSim),
    ("suite::arith::fix16_div", Claim::BackendBackSim),
];

/// Is `c`'s simulation form tried before its whole-run form
/// ([`SIM_FIRST`])?
fn sim_first(c: &Forms) -> bool {
    c.whole.as_ref().is_some_and(|w| {
        SIM_FIRST
            .iter()
            .any(|(n, k, _)| *n == w.name && *k == w.claim)
    })
}

/// Every claim of every accepted algorithm is proved, in the whole-run
/// form or, when Z3 does not decide that one (or there is none), in the
/// simulation form; the [`UNDECIDED`] ones are only checked to exist here
/// (`opt_in_suite_undecided_claims_stay_undecided` runs them). The claims that needed the simulation
/// form are printed.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn suite_lift_and_backend_certificates() {
    let all = accepted();
    let z3 = z3();
    // each algorithm's claims built when it is proved (the unrolled ones
    // are large); the algorithms at once (#194), the LARGE ones first
    // (#222: their claims take the longest to build, so the others are
    // proved around them; the listed ones are not run here)
    let (large, rest): (Vec<&Accepted>, Vec<&Accepted>) = all.iter().partition(|x| !routine(x));
    let order: Vec<&Accepted> = large.into_iter().chain(rest).collect();
    let one = |x: &&Accepted| {
        let cs = all_claims(all, x);
        // an algorithm's claims at once too (#220), read in their order:
        // `None` for a listed one, else whether the simulation form proved it
        let by = recant_smt::cert_par::each(&cs, |c| {
            let listed = UNDECIDED
                .iter()
                .any(|(p, k)| c.sim.name == format!("suite {p}") && c.sim.claim == *k);
            if listed {
                // not run here: it proves nothing, and its queries need not
                // stop at their rlimit (opt_in_suite_undecided_claims_stay_undecided)
                return None;
            }
            let whole = || c.whole.as_ref().is_some_and(|w| proved(&z3, w, all));
            let sim = || proved(&z3, &c.sim, all);
            // either form, proved, proves the claim; the order is only cost
            // (support::SIM_FIRST)
            let (ok, by_sim) = match sim_first(c) {
                true if sim() => (true, true),
                true => (whole(), false),
                false if whole() => (true, false),
                false => (sim(), true),
            };
            assert!(ok, "{}: neither form proved", c.sim.name);
            Some(by_sim)
        });
        let (mut by_sim, mut undecided) = (Vec::new(), Vec::new());
        for (c, b) in cs.iter().zip(by) {
            match b {
                None => undecided.push(format!("{} {:?}", c.sim.name, c.sim.claim)),
                Some(true) => by_sim.push(c.sim.name.clone()),
                Some(false) => {}
            }
        }
        let firsts = cs.iter().filter(|c| sim_first(c)).count();
        (by_sim, undecided, cs.len(), firsts)
    };
    let parts = recant_smt::cert_par::each(&order, one);
    let (mut by_sim, mut undecided, mut total, mut firsts) = (Vec::new(), Vec::new(), 0, 0);
    for (s, u, t, f) in parts {
        by_sim.extend(s);
        undecided.extend(u);
        total += t;
        firsts += f;
    }
    assert_eq!(
        undecided.len(),
        UNDECIDED.len(),
        "every listed claim exists"
    );
    assert_eq!(firsts, SIM_FIRST.len(), "every SIM_FIRST claim exists");
    println!(
        "suite: {} claims proved, {} of them in the simulation form: {by_sim:?}; undecided: {undecided:?}",
        total - undecided.len(),
        by_sim.len()
    );
}

/// The [`UNDECIDED`] claims, run (#170): each stays undecided in both forms,
/// and none is refuted. Opt-in, named as such: the solver suite skips it
/// (`--skip opt_in_`), since an undecided query need not stop at its
/// rlimit (the crate README, The solver); it runs under the hang guard.
#[test]
#[ignore = "audit: the suite's undecided claims, run under the hang guard"]
fn opt_in_suite_undecided_claims_stay_undecided() {
    let all = accepted();
    let z3 = z3();
    let mut seen = 0;
    for x in all
        .iter()
        .filter(|x| UNDECIDED.iter().any(|(p, _)| *p == x.algo.path))
    {
        for c in claims(&[x], Which::All).0 {
            let listed = UNDECIDED
                .iter()
                .any(|(p, k)| c.sim.name == format!("suite {p}") && c.sim.claim == *k);
            if !listed {
                continue;
            }
            let whole = c.whole.as_ref().is_some_and(|w| proved(&z3, w, all));
            let sim = whole || proved(&z3, &c.sim, all);
            assert!(
                !sim,
                "{} {:?} proves now: take it off UNDECIDED",
                c.sim.name, c.sim.claim
            );
            seen += 1;
        }
    }
    assert_eq!(seen, UNDECIDED.len(), "every listed claim exists");
}

/// `m`, the program of `x` (or its optimized form), agrees with native
/// code on the vectors' steps and on the sweep, on the interpreter and
/// the emulator, forward and backward; and its outputs meet the
/// algorithm's independent check. The tuples at once (#222).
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
    recant_smt::cert_par::each(&tuples, |args| {
        let start = l.store(args);
        let out = x.algo.native.call(args);
        if let Some(holds) = x.algo.holds {
            assert!(holds(args, out), "{}{args:x?}", x.algo.path);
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
    });
}

/// The accepted algorithms `--opt` is not run on, with the reason. Each
/// must be accepted (the test fails on a stale entry).
const NOT_OPTIMIZED: &[(&str, &str)] = &[
    (
        "suite::arith::modexp16",
        "824,553 PISA-T instructions: with per-block costing, the incremental check, the shared next base, one emission per changed block reused across the far passes, the first spilled block found again (#185, #189, #192, #208, #226), each update statement's code kept (#248), the unchanged blocks shared between a candidate and its base (#250) and saturation and the sampled check run once per operand shape (#254), `pipeline::optimize` takes 44 s in a debug build at host load 20 (100 s on #250's code in the same probe); every one of its 8,646 e-graph candidates is kept (over 8,986 update statements), and the recount (each changed block emitted again and its text measured) is now most of it",
    ),
    (
        "suite::arith::gcd_euclid",
        "46 unrolled run-time remainders, each a restoring division (#240): `pipeline::optimize` takes 33 s in a debug build at host load 20 (72 s on #250's code in the same probe), with saturation and the sampled check run once per operand shape (#254: 35 shapes for its 6,078 e-graph candidates); with it in this test, the warm solver suite took 63 s at that load, over its 30 s; of the 33 s the recount takes 28 s (each changed block's text measured again 6 s, the changed blocks emitted again 6 s, the far fixpoint check 3 s, 6 whole compiles 6 s: 2 change the frame, 4 the far fixpoint)",
    ),
];

/// The accepted algorithm whose `--opt` run has a test of its own, so the
/// suite's other programs run in parallel with it (#194): its pipeline
/// alone takes most of the whole run.
const OPT_ALONE: &str = "suite::arith::fix16_div";

/// `--opt` on the suite, except [`OPT_ALONE`]: [`op_counts`].
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn suite_op_counts_with_and_without_opt() {
    op_counts(|p| p != OPT_ALONE);
}

/// `--opt` on [`OPT_ALONE`]: [`op_counts`].
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn suite_op_counts_with_and_without_opt_alone() {
    op_counts(|p| p == OPT_ALONE);
}

/// `--opt` on the suite's algorithms whose path `part` keeps: R-MIR word
/// operations and PISA-T instructions before and after both passes,
/// printed as a table; every changed block proved against its original
/// (`rewrite`) or, when Z3 does not decide it within its limits, listed
/// (`--opt` with Z3 would refuse that rewrite); never refuted. Both
/// programs run as native code. Not on the [`NOT_OPTIMIZED`] algorithms.
/// The two tests' parts are every accepted algorithm, each once.
fn op_counts(part: fn(&str) -> bool) {
    let all = accepted();
    assert!(
        all.iter().any(|x| x.algo.path == OPT_ALONE),
        "{OPT_ALONE}: not accepted"
    );
    for (p, why) in NOT_OPTIMIZED {
        assert!(all.iter().any(|x| x.algo.path == *p), "{p}: not accepted");
        println!("suite-opt: not optimized: {p}: {why}");
    }
    let z3 = z3();
    let listed = |x: &&Accepted| NOT_OPTIMIZED.iter().any(|(p, _)| *p == x.algo.path);
    let these: Vec<&Accepted> = all
        .iter()
        .filter(|x| !listed(x) && part(x.algo.path))
        .collect();
    // the algorithms at once (#218: run one by one, they were the solver
    // suite's last test); the rows printed in the table's order
    let one = |x: &&Accepted| {
        let m = &x.lifted.module;
        let (o, _) = pipeline::optimize(m);
        let (before, after) = (cost::of(m).expect("costed"), cost::of(&o).expect("costed"));
        assert!(o == *m || after.improves(&before), "{}", x.algo.path);
        let (bp, ap) = (
            before.pisa.expect("compiles"),
            after.pisa.expect("compiles"),
        );
        let row = format!(
            "| {} | {} → {} | {bp} → {ap} |",
            x.algo.path, before.rmir, after.rmir
        );
        runs_as_native(x, m);
        let mut undecided = Vec::new();
        if o != *m {
            runs_as_native(x, &o);
            // the changed blocks at once too
            let cs = certs(m, &o, &name(x.algo));
            for (c, ok) in cs
                .iter()
                .zip(recant_smt::cert_par::each(&cs, |c| proved(&z3, c, all)))
            {
                if !ok {
                    undecided.push(c.name.clone());
                }
            }
        }
        (row, [before.rmir, after.rmir, bp, ap], undecided)
    };
    let (mut sums, mut undecided) = ([0usize; 4], Vec::new());
    println!("| algorithm | R-MIR ops | PISA-T instructions |");
    println!("|---|---|---|");
    for (row, counts, u) in recant_smt::cert_par::each(&these, one) {
        println!("{row}");
        for (s, v) in sums.iter_mut().zip(counts) {
            *s += v;
        }
        undecided.extend(u);
    }
    println!(
        "| all (this part) | {} → {} | {} → {} |",
        sums[0], sums[1], sums[2], sums[3]
    );
    println!("suite-opt: undecided: {undecided:?}");
}
