//! The whole-run certificates of the two-word product (#500, the
//! `kernels::quant` copy of `quant::saturating_rounding_doubling_high_mul`
//! and `kernels::refused_wide`, which inlines it): `lift` by its claim's
//! parts and `invert` by its parts in the cases of its first branches
//! (`cert_split::Parts::by_cases`, `cert::invert_cases`), each within the
//! attempt limit, where each is undecided as one query.
//!
//! **By parts is the only supported way to prove them at the attempt limit**
//! (#675): a caller that gives these certificates to `cert::prove` as one
//! query at `ATTEMPT_RLIMIT` (100,000,000) gets `Unknown`, not a proof. The
//! known exception is `tests/backend_audit/main.rs`, which proves the `lift`
//! certificates as one query via `cert::prove_in` at `LONG_RLIMIT`
//! (2,000,000,000; recorded in `certs.lock` as `proved @2000000000`, matching
//! the 535,672,558 abstract-form rlimit below). The standard entry for them
//! is `support::prove` / `support::prove_cases`, which proves each claim in
//! `BY_PARTS` by its parts (`cert_split::prove_by_cases_first_in`). Each part
//! is a clause of the claim (Tier 1 below), so the parts prove the same
//! claim, and no solver assumption changes. A Tier 1 test makes sure all four
//! claims stay in `BY_PARTS`.
//!
//! - **The parts are the claim** (Tier 1, no solver): each part runs on
//!   the merged query's own script, and the parts' clauses, read by the
//!   tests' own reader (`clauses`), are the claim's clauses, each
//!   once in every case: the `2^k` assignments of the case terms, each term
//!   or its negation.
//! - **The cases** are the guards of the first branch of each direction's
//!   first run, and `invert_cases` gives `invert`'s query byte for byte on
//!   every lifted function; a case that is not one term is refused.
//! - **With Z3:** both whole runs of both copies prove; the near misses
//!   are refuted by their parts, with a counterexample: rustc's IR with one
//!   line changed (`lift`) and the `invert` claim with one word changed.

use crate::clauses::{clauses, read};
use crate::support::{demangled, ir, lifted, prove, prove_cases, z3};
use recant_lift::Lifted;
use recant_smt::cert::{self, Certificate, Outcome};
use recant_smt::cert_cache::Cache;
use recant_smt::cert_lift::{self, Io};
use recant_smt::cert_split::{self, Parts};
use recant_smt::llvm_ir::{self, Func};
use recant_smt::model::Val;
use recant_smt::rmir::Target;
use recant_smt::{smtlib, solver};

const PATHS: [&str; 2] = [
    "kernels::quant::saturating_rounding_doubling_high_mul",
    "kernels::refused_wide",
];

/// The checker's reading of `path` in `text` and the lifted program.
fn both(text: &str, path: &str) -> (Func, Lifted) {
    let s = llvm_ir::defines(ir::ir_host())
        .into_iter()
        .find(|s| demangled(s) == path)
        .unwrap_or_else(|| panic!("no {path}"));
    let f = llvm_ir::read(text, &s).unwrap_or_else(|e| panic!("{e}"));
    let l = recant_lift::lift(ir::ir_host(), path).unwrap_or_else(|e| panic!("{e}"));
    (f, l)
}

/// The whole-run `lift` of `path` (the checker reading `text`).
fn lift(text: &str, path: &str) -> Certificate {
    let (f, l) = both(text, path);
    let c = l.checked().expect("checked");
    cert_lift::lift(&f, &c, &Io::of(&l), path).expect("lift")
}

/// The whole-run `invert` of `path`'s lifted program, and its cases.
fn invert(path: &str) -> (Certificate, Vec<String>) {
    let (_, l) = both(ir::ir_host(), path);
    let c = l.checked().expect("checked");
    cert::invert_cases(&c, Target::Main, &format!("lifted {path}")).expect("invert")
}

/// The negated claim of the merged query's second check (`(assert (!
/// (not C) :named n))`), and that check's script before it.
fn claim_of(q: &str) -> (&str, &str) {
    let second = q.split_once("(reset)\n").expect("two checks").1;
    let at = second.rfind("\n(assert ").expect("the claim") + 1;
    let (script, last) = second.split_at(at);
    let c = last
        .strip_prefix("(assert (! (not ")
        .and_then(|c| c.rsplit_once(") :named "))
        .expect("the named claim")
        .0;
    (script, c)
}

/// What `cert`'s parts in the cases of `terms` must be: each the second
/// check's script with that part negated, after an empty first check,
/// with every lemma; their clauses the claim's, each under every one of
/// the `2^k` assignments of `terms`. Gives the number of parts.
fn parts_are_the_claim(cert: &Certificate, terms: &[String]) -> usize {
    let parts = Parts::by_cases(cert, terms).unwrap_or_else(|| panic!("{}: splits", cert.name));
    let (script, claim) = claim_of(&cert.query);
    let mut base = Vec::new();
    clauses(&read(claim).0, &[], &mut base);
    let negated: Vec<String> = terms.iter().map(|t| format!("(not {t})")).collect();
    let mut want = Vec::new();
    for (ants, c) in &base {
        for a in 0..1usize << terms.len() {
            let mut set = ants.clone();
            for i in 0..terms.len() {
                set.push(match a >> i & 1 {
                    1 => terms[i].as_str(),
                    _ => negated[i].as_str(),
                });
            }
            set.sort_unstable();
            set.dedup();
            want.push((set, *c));
        }
    }
    let lemmas: Vec<&str> = cert.lemmas.iter().map(|l| l.query.as_str()).collect();
    let mut got = Vec::new();
    for (i, c) in parts.claims().iter().enumerate() {
        let p = parts.part(i);
        let q = format!("(check-sat)\n(reset)\n{script}(assert (not {c}))\n(check-sat)\n");
        assert_eq!(p.query, q, "{}: part {i}", cert.name);
        let carried: Vec<&str> = p.lemmas.iter().map(|l| l.query.as_str()).collect();
        assert_eq!(carried, lemmas, "{}: part {i}'s lemmas", cert.name);
        let (x, rest) = read(c);
        assert!(rest.trim().is_empty(), "{}: part {i}", cert.name);
        clauses(&x, &[], &mut got);
    }
    want.sort_unstable();
    got.sort_unstable();
    assert!(want == got, "{}: the parts are not the claim", cert.name);
    parts.claims().len()
}

/// The parts of both whole runs of both copies are their claims (module
/// doc): `lift` 23 parts, `invert` 42 parts in 4 cases (168, since #672);
/// each case term is a branch guard on every path of its run. Light: 0.2 s.
#[test]
fn the_parts_of_the_whole_runs_are_their_claims() {
    for path in PATHS {
        let l = lift(ir::ir_host(), path);
        assert_eq!(parts_are_the_claim(&l, &[]), 23, "{path}: lift");
        let (inv, cases) = invert(path);
        // the first branch guard of each direction's first run: the
        // forward run's, then (after both runs of the first direction)
        // the backward run's
        assert_eq!(cases, ["g1", "g187"], "{path}: one case per direction");
        for t in &cases {
            let guard = format!("(define-fun {t} () Bool (and true ");
            assert!(inv.query.contains(&guard), "{path}: {t} is not a guard");
        }
        assert_eq!(parts_are_the_claim(&inv, &cases), 168, "{path}: invert");
    }
}

/// The SHA-256 of the whole-run `invert` query of three lifted kernels as
/// the encoder before #500 wrote it, in the form main `9757e60`'s solver
/// suite ran (its cache entries): the abstract form
/// (`smtlib::abstract_products`, a function of the query's text) where
/// the query has products, else the query. Two have a top-level branch
/// guard (16 `(and true ` guards each), whose runs now give cases, and
/// one has none. `Run::branches` and `invert_cases` must add no text.
const MAINS_INVERT: [(&str, &str, usize); 3] = [
    (
        "kernels::ops_branches",
        "70afbb83b579912ad17af1620c3e06f112887b70f00d8e051b4418765e5df0f8",
        2,
    ),
    (
        "kernels::ops_signed",
        "f34e1763e582ede0e87fa336a844e0eb1dea26e8cdf441376e67b920347ee071",
        2,
    ),
    (
        "kernels::qr_a",
        "1df6d584da9893653f6f1db18b1ef919f920be9a540bcfa38b74e4fcd930b098",
        0,
    ),
];

/// The cases add no text: `invert_cases` (and so `invert`, which is its
/// query) gives each pinned kernel's `invert` query byte for byte as the
/// encoder before #500 did ([`MAINS_INVERT`]), with its cases (two for a
/// kernel with a top-level branch, none without). Light: 0.56 s (it lifts
/// every fixture function; no solver).
#[test]
fn the_cases_add_no_text() {
    let all = lifted();
    for (path, sha, n) in MAINS_INVERT {
        let (_, l) = all
            .iter()
            .find(|(s, _)| demangled(s) == path)
            .unwrap_or_else(|| panic!("no {path}"));
        let c = l.checked().expect("checked");
        let name = format!("lifted {path}");
        let (cert, cases) = cert::invert_cases(&c, Target::Main, &name).expect("built");
        let ran = smtlib::abstract_products(&cert.query).unwrap_or(cert.query);
        let got = recant_smt::sha256::hex(ran.as_bytes());
        assert_eq!(got, sha, "{path}: not main's query");
        assert_eq!(cases.len(), n, "{path}: {cases:?}");
    }
}

/// A case that is not one term is refused: it could add text outside its
/// implication. One term (an atom or one list) is taken.
#[test]
fn a_case_that_is_not_one_term_is_refused() {
    let l = lift(ir::ir_host(), PATHS[0]);
    for bad in [
        "g3) (assert false",
        "g3 g4",
        "",
        " g3",
        "|g3|",
        "(not g3",
        "g3;",
    ] {
        let refused = Parts::by_cases(&l, &[bad.to_string()]).is_none();
        assert!(refused, "{bad:?} is taken");
    }
    for good in ["g3", "(not (= p0 p1))"] {
        let parts = Parts::by_cases(&l, &[good.to_string()]).expect(good);
        assert_eq!(parts.claims().len(), 46, "{good}");
    }
}

/// The fixture's IR with `old` changed to `new` in the one line of the
/// `kernels::quant` product that holds it.
fn edited(old: &str, new: &str) -> String {
    let (mut inside, mut hits, mut out) = (false, 0, String::new());
    for line in ir::ir_host().lines() {
        if line.starts_with("define ") {
            inside = line.contains("5quant37saturating_rounding_doubling_high_mul");
        }
        let hit = inside && line.contains(old);
        hits += usize::from(hit);
        out += &match hit {
            true => line.replace(old, new),
            false => line.to_string(),
        };
        out.push('\n');
    }
    assert_eq!(hits, 1, "`{old}`");
    out
}

/// The value of input `name` in a counterexample.
fn input(cex: &[(String, Val)], name: &str) -> Val {
    let found = cex.iter().find(|(n, _)| n == name);
    found.unwrap_or_else(|| panic!("no {name} in {cex:?}")).1
}

/// With Z3: both whole runs of both copies prove within the attempt limit,
/// and the near misses are refuted by their parts: the IR's saturated
/// result `2147483647` as `2147483646` (at `a = b = i32::MIN`), the IR's
/// rounding nudge `1073741824` as `1073741825`, and the `invert` claim
/// that `x2` comes back as `x3`.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn the_whole_runs_prove_by_parts_and_their_near_misses_are_refuted() {
    let z3 = z3();
    for path in PATHS {
        let v = prove(&z3, &lift(ir::ir_host(), path)).expect("z3");
        eprintln!("rlimit {path} lift by parts {}", v.rlimit);
        assert_eq!(v.outcome, Outcome::Proved, "{path}: lift");
        let (inv, cases) = invert(path);
        let v = prove_cases(&z3, &inv, &cases).expect("z3");
        eprintln!("rlimit {path} invert by cases {}", v.rlimit);
        assert_eq!(v.outcome, Outcome::Proved, "{path}: invert");
    }
    let saturated = edited("[ 2147483647, %start ]", "[ 2147483646, %start ]");
    let Outcome::Refuted(cex) = prove(&z3, &lift(&saturated, PATHS[0])).expect("z3").outcome else {
        panic!("the saturated near miss is not refuted");
    };
    assert_eq!(input(&cex, "p0"), Val::Bv(0x8000_0000), "{cex:?}");
    assert_eq!(input(&cex, "p1"), Val::Bv(0x8000_0000), "{cex:?}");
    let nudge = edited("i64 1073741824, i64", "i64 1073741825, i64");
    let v = prove(&z3, &lift(&nudge, PATHS[0])).expect("z3").outcome;
    assert!(matches!(v, Outcome::Refuted(_)), "the nudge: {v:?}");
    let (mut inv, cases) = invert(PATHS[0]);
    let (_, claim) = claim_of(&inv.query);
    let wrong = claim.replacen(" x2)", " x3)", 1);
    assert_ne!(wrong, claim);
    inv.query = inv.query.replacen(claim, &wrong, 1);
    let v = prove_cases(&z3, &inv, &cases).expect("z3").outcome;
    assert!(matches!(v, Outcome::Refuted(_)), "x2 as x3: {v:?}");
}

/// With Z3: an undecided case leaves the claim undecided, named by its
/// part and its case (#500 review): the product's `invert` by its parts in
/// cases (1 premise + 168 cases since #672) at rlimit 1,000 (1,000,000 and
/// even 10,000 now prove every case since #656), in a cache of its own
/// (removed after). Every check is decided.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn an_undecided_case_leaves_the_claim_undecided() {
    let (inv, cases) = invert(PATHS[0]);
    let dir = std::env::temp_dir().join(format!("recant-cases-{}", std::process::id()));
    let cache = Cache::at(&dir, &solver::pin());
    let got = cert_split::prove_by_cases_in(&z3(), &cache, &inv, &cases, 1_000);
    std::fs::remove_dir_all(&dir).expect("the cache removed");
    let (v, checks) = got.expect("decided");
    assert_eq!(checks.len(), 169, "the premises and every case decided");
    let Outcome::Unknown(why) = &v.outcome else {
        panic!("{:?}", v.outcome);
    };
    assert!(why.starts_with("part 3 case 0: "), "{why}");
}

/// Both whole runs of both copies are proved by their parts: `lift` and
/// `invert` are in `BY_PARTS` under their certificate names, so
/// `support::prove` never runs them as one query (#675). No solver.
#[test]
fn the_whole_runs_are_proved_by_parts() {
    use crate::support::BY_PARTS;
    use recant_smt::cert::Claim;
    let listed = |n: &str, k: Claim| BY_PARTS.iter().any(|(m, j, _)| *m == n && *j == k);
    for path in PATHS {
        assert_eq!(lift(ir::ir_host(), path).name, path);
        assert!(listed(path, Claim::Lift), "{path}: lift");
        let (inv, _) = invert(path);
        assert_eq!(inv.name, format!("lifted {path}"));
        assert!(listed(&inv.name, Claim::Invert), "{path}: invert");
    }
}

/// Whole-run single-query behavior of the `kernels::quant` copy: as one
/// monolithic query at the attempt limit, both `lift` (23 parts since #672)
/// and `invert` (168 cases) are undecided, so both run by parts
/// (`BY_PARTS`, #675). Measured with Z3 5.3.3 on the `lift` query (#675):
/// - since #672, both forms are `unknown` at rlimit 100,000,000 on 10 of
///   10 seeds (`smt.random_seed`, `sat.random_seed` 0 to 9), and also at
///   400,000,000 (the abstract form hits the 300 s measurement wall-clock
///   cap first, distinct from `solver::HANG_SECS = 1800`);
///   at 1,000,000,000 with no wall-clock cap, the abstract form proves at
///   rlimit 535,672,558 (757 s, 9,429,626 conflicts) — matching
///   `tests/backend_audit/main.rs` proving both copies as one query at
///   `LONG_RLIMIT` (2,000,000,000) — so the claim is decidable as one query
///   only above 5 times the attempt limit, and the exact form is still
///   `unknown` (412 s, 813,457 conflicts on 20,156 SAT variables);
/// - before #672, the abstract form proved at rlimit 64,980,215 on the
///   default seed, but only on 5 of 10 seeds (64,980,215 to 87,151,101,
///   others `unknown` at the limit). Its single-query proof was on the
///   edge already, and #672 did not break a stable proof.
///
/// The single query asks the bit-blasted SAT solver to prove the result
/// and all 17 ancillas (the forward and backward 16-bit-limb products)
/// in one conjunction. Its 23 parts, one clause each, take 108,317 rlimit
/// in all.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh (whole-run single-query check)"]
fn whole_run_single_query_behavior() {
    let z3 = z3();
    let one = |c: &Certificate| cert::prove(&z3, c).expect("z3").outcome;
    let v = one(&lift(ir::ir_host(), PATHS[0]));
    assert!(matches!(v, Outcome::Unknown(_)), "lift: {v:?}");
    let v = one(&invert(PATHS[0]).0);
    assert!(matches!(v, Outcome::Unknown(_)), "invert: {v:?}");
}
