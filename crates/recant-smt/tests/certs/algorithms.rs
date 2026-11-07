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
use recant_mir::ir::Dir;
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

/// One claim of an algorithm, in the order of its build's cost (the
/// order [`longest_first`] reads).
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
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
            recant_smt::cert_par::each(&large_ones, |x| {
                let built = large(x, which.kinds()[0]).expect("a backend claim");
                digest(std::slice::from_ref(built))
            })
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

/// The [`LARGE`] algorithm `x`'s claim of `kind`, when it is a backend
/// claim: built once per test binary (#222) and shared by
/// [`suite_lift_and_backend_certificates`] and the Tier 2 test of that
/// kind (each reader is charged the whole build, `recant_meter::Once`);
/// one build a claim (#288), so a long one is one item of its own.
/// `None` for the lift claim, which is not shared.
fn large(x: &Accepted, kind: Kind) -> Option<&'static Forms> {
    static SHARED: [[recant_meter::Once<Forms>; 2]; LARGE.len()] =
        [const { [const { recant_meter::Once::new() }; 2] }; LARGE.len()];
    let at = match kind {
        Kind::Lift => return None,
        Kind::Backend => 0,
        Kind::BackendBack => 1,
    };
    let i = (LARGE.iter().position(|p| *p == x.algo.path)).expect("a LARGE algorithm");
    // each place is filled by the one claim that reads it
    let built =
        SHARED[i][at].get_or_init(|| claim(x, &x.lifted.checked().expect("checked"), kind).0);
    Some(built)
}

/// The claim `kind` of `x`: a [`LARGE`] one's backend claims from
/// [`large`], the rest built here.
fn one_claim(x: &Accepted, kind: Kind) -> Forms {
    if let Some(built) = (!routine(x)).then(|| large(x, kind)).flatten() {
        assert_eq!(built.sim.name, name(x.algo), "the shared claim is x's");
        return built.clone();
    }
    claim(x, &x.lifted.checked().expect("checked"), kind).0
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
    // one item a claim (#288), each built when it is proved (the unrolled
    // ones are large), not nested in its algorithm's item: a long claim
    // never waits there for a helper thread that the other items hold
    // (`cert_par::each`), and it is taken first (#222: those take the
    // longest to build, so the others are proved around them). The
    // results are read in the items' order: the LARGE algorithms first,
    // each algorithm's claims in their order. The listed ones are not run
    // here.
    let (large, rest): (Vec<&Accepted>, Vec<&Accepted>) = all.iter().partition(|x| !routine(x));
    let items: Vec<(&Accepted, Kind)> = (large.into_iter().chain(rest))
        .flat_map(|x| Which::All.kinds().iter().map(move |k| (x, *k)))
        .collect();
    let size = |(x, k): &(&Accepted, Kind)| (x.compiled.program.machine.prog.len(), *k);
    // each claim's name and kind, and `None` for a listed one, else
    // whether the simulation form proved it
    let by = longest_first(&items, size, |(x, k)| {
        let c = one_claim(x, *k);
        let listed = UNDECIDED
            .iter()
            .any(|(p, k)| c.sim.name == format!("suite {p}") && c.sim.claim == *k);
        if listed {
            // not run here: it proves nothing, and its queries need not
            // stop at their rlimit (opt_in_suite_undecided_claims_stay_undecided);
            // a listed claim never counts as a SIM_FIRST claim (no claim is
            // in both lists)
            return (c.sim.name, c.sim.claim, None, false);
        }
        let whole = || c.whole.as_ref().is_some_and(|w| proved(&z3, w, all));
        let sim = || proved(&z3, &c.sim, all);
        // either form, proved, proves the claim; the order is only cost
        // (support::SIM_FIRST)
        let first = sim_first(&c);
        let (ok, by_sim) = match first {
            true if sim() => (true, true),
            true => (whole(), false),
            false if whole() => (true, false),
            false => (sim(), true),
        };
        assert!(ok, "{}: neither form proved", c.sim.name);
        (c.sim.name, c.sim.claim, Some(by_sim), first)
    });
    let (mut by_sim, mut undecided) = (Vec::new(), Vec::new());
    for (n, k, b, _) in &by {
        match b {
            None => undecided.push(format!("{n} {k:?}")),
            Some(true) => by_sim.push(n.clone()),
            Some(false) => {}
        }
    }
    let (total, firsts) = (by.len(), by.iter().filter(|b| b.3).count());
    let each_once: std::collections::BTreeSet<String> =
        (by.iter()).map(|(n, k, ..)| format!("{n} {k:?}")).collect();
    assert_eq!(
        each_once.len(),
        Which::All.kinds().len() * all.len(),
        "every claim of every accepted algorithm, once"
    );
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

/// `c`, the program of `x` (or its optimized form), compiled as `p`,
/// agrees with native code on the vectors' steps and on the sweep, on the
/// interpreter and the emulator, forward and backward; and its outputs
/// meet the algorithm's independent check. The tuples at once (#222).
/// Gives how many tuples ran.
fn runs_as_native(x: &Accepted, c: &Checked, p: &recant_backend::Compiled) -> usize {
    let l = &x.lifted;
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
            run(c, Dir::Forward, FUEL, BUDGET, &start).as_ref(),
            Ok(&end),
            "{what}"
        );
        assert_eq!(
            run(c, Dir::Backward, FUEL, BUDGET, &end).as_ref(),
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
    tuples.len()
}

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

/// One item of [`op_counts`] for an algorithm (#288): its `--opt` run, or
/// its original program run as native code. The two at once, so the
/// longest algorithm's native run of its original is not after its
/// pipeline. In [`longest_first`]'s order: the pipeline is the longer.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Half {
    Original,
    Opt,
}

/// What an item of [`op_counts`] gave.
enum Ran {
    /// The original program: how many tuples ran ([`runs_as_native`]).
    Original(usize),
    /// The `--opt` run: the row, the counts, the undecided blocks, and how
    /// many tuples the optimized program ran (`None`: unchanged).
    Opt(String, [usize; 4], Vec<String>, Option<usize>),
}

/// `--opt` on the suite's algorithms whose path `part` keeps: R-MIR word
/// operations and PISA-T instructions before and after both passes,
/// printed as a table; every changed block proved against its original
/// (`rewrite`) or, when Z3 does not decide it within its limits, listed
/// (`--opt` with Z3 would refuse that rewrite); never refuted. Both
/// programs run as native code, on as many tuples. The two tests' parts
/// are every accepted algorithm, each once, and each part prints a row
/// for every algorithm in it: none is skipped (modexp16 was until #282).
fn op_counts(part: fn(&str) -> bool) {
    let all = accepted();
    assert!(
        all.iter().any(|x| x.algo.path == OPT_ALONE),
        "{OPT_ALONE}: not accepted"
    );
    let z3 = z3();
    let these: Vec<&Accepted> = all.iter().filter(|x| part(x.algo.path)).collect();
    // the algorithms at once (#218: run one by one, they were the solver
    // suite's last test), each one's two halves too (#288)
    let one = |x: &Accepted| {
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
        let (mut undecided, mut ran) = (Vec::new(), None);
        if o != *m {
            let c = wf::check(&o).expect("checked");
            let p = recant_backend::compile(&c).unwrap_or_else(|e| panic!("{e}"));
            ran = Some(runs_as_native(x, &c, &p));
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
        Ran::Opt(row, [before.rmir, after.rmir, bp, ap], undecided, ran)
    };
    let items: Vec<(&Accepted, Half)> = (these.iter())
        .flat_map(|x| [(*x, Half::Opt), (*x, Half::Original)])
        .collect();
    // the longest programs first (#282): the last item taken bounds the
    // test, and a long one taken last (modexp16 is 824,553 PISA-T
    // instructions, most are under 3,000) would run alone at the end
    let size = |(x, h): &(&Accepted, Half)| (x.compiled.program.machine.prog.len(), *h);
    let done = longest_first(&items, size, |(x, h)| match h {
        // the original as `accepted` compiled it
        Half::Original => Ran::Original(runs_as_native(
            x,
            &wf::check(&x.lifted.module).expect("checked"),
            &x.compiled,
        )),
        Half::Opt => one(x),
    });
    let mut rows = Vec::new();
    for (x, pair) in these.iter().zip(done.chunks(2)) {
        let [Ran::Opt(row, counts, u, opt), Ran::Original(orig)] = pair else {
            panic!("{}: its two halves", x.algo.path);
        };
        assert!(
            *orig > 0,
            "{}: the original ran as native code",
            x.algo.path
        );
        if let Some(opt) = opt {
            // the tuple list depends only on `x`, so the counts agree by
            // construction; `runs_as_native` checks each tuple
            assert_eq!(
                opt, orig,
                "{}: both halves got the same tuple list",
                x.algo.path
            );
        }
        rows.push((row, counts, u));
    }
    let in_part = algos()
        .iter()
        .filter(|a| a.expect == Expect::Lifts && part(a.path))
        .count();
    assert_eq!(rows.len(), in_part, "a row for every accepted algorithm");
    let (mut sums, mut undecided) = ([0usize; 4], Vec::new());
    println!("| algorithm | R-MIR ops | PISA-T instructions |");
    println!("|---|---|---|");
    for (row, counts, u) in rows {
        println!("{row}");
        for (s, v) in sums.iter_mut().zip(counts) {
            *s += v;
        }
        undecided.extend(u.iter().cloned());
    }
    println!(
        "| all (this part) | {} → {} | {} → {} |",
        sums[0], sums[1], sums[2], sums[3]
    );
    println!("suite-opt: undecided: {undecided:?}");
}

/// `f` of every item of `items`, at once (`cert_par::each`), in the items'
/// order, taken largest `size` first (#282, #288): the last item taken
/// bounds the run, so it is a short one, never a long one alone at the
/// end. Items of the same size keep their order.
fn longest_first<T: Sync, R: Send, K: Ord>(
    items: &[T],
    size: impl Fn(&T) -> K,
    f: impl Fn(&T) -> R + Sync,
) -> Vec<R> {
    let mut order: Vec<usize> = (0..items.len()).collect();
    order.sort_by_key(|&i| std::cmp::Reverse(size(&items[i])));
    let out = recant_smt::cert_par::each(&order, |&i| f(&items[i]));
    let mut done: Vec<_> = order.into_iter().zip(out).collect();
    done.sort_by_key(|(i, _)| *i);
    done.into_iter().map(|(_, r)| r).collect()
}
