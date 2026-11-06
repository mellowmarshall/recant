//! The certificate cache (`recant_smt::cert_cache`, #160, #223). With no
//! solver: SHA-256 on its standard vectors; an entry is used only for its
//! exact query, pin and limit (a planted entry with another query under
//! the key is not used, a model's too); an undecided answer is kept as it
//! is and is never the answers of a proof; a corrupt entry, or one of an
//! older form, is ignored; entries written at once by many threads are
//! whole. With Z3: a kept undecided answer leaves a claim that proves
//! undecided (it is not run again); a model run is kept whole, under the
//! rlimit it ran at, and read back as a fresh run gives it; and the audit
//! run finds a kept answer or value the solver does not give.

use crate::support::z3;
use recant_smt::cert::{self, Certificate, Claim, Outcome};
use recant_smt::cert_cache::{self, Cache};
use recant_smt::cert_cache_audit::audit;
use recant_smt::cert_cache_entry::{self as entry, Entry};
use recant_smt::sha256;
use recant_smt::solver;
use std::path::PathBuf;

/// A new, empty directory for one test.
fn empty(test: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("cache-{test}-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).expect("a cache directory");
    dir
}

/// The pin of the real solver, and another.
const PIN: &str = "5.3.3 fcd0";

/// The output of a run with these `(check-sat)` answers.
fn answers(a: &[&str]) -> String {
    a.iter().map(|s| format!("{s}\n")).collect()
}

/// A model query: `x + 1 = 5` has the one model `x = 4`.
const MODEL: &str = "(declare-const x (_ BitVec 8))\n(assert (= (bvadd x #x01) #x05))\n(check-sat)\n(get-value (x))\n";

/// Its output.
const MODEL_OUT: &str = "sat\n((x #x04))\n";

/// `entry` text with its checksum made right again.
fn resummed(text: &str) -> String {
    let body = text.rsplit_once("; sha256 ").expect("a checksum").0;
    format!("{body}; sha256 {}\n", sha256::hex(body.as_bytes()))
}

/// A claim that proves at once and has no products (no abstract form):
/// `x ^ x = 0`.
fn small() -> Certificate {
    let decl = "(declare-const x (_ BitVec 8))\n";
    Certificate {
        lemmas: Vec::new(),
        claim: Claim::Rule,
        name: "x ^ x = 0".into(),
        query: format!(
            "{decl}(check-sat)\n(reset)\n{decl}(assert (not (= (bvxor x x) #x00)))\n(check-sat)\n"
        ),
        inputs: vec!["x".into()],
        refine: None,
    }
}

#[test]
fn sha256_gives_the_standard_digests() {
    for (text, want) in [
        (
            "",
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
        ),
        (
            "abc",
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
        ),
        (
            "abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq",
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1",
        ),
    ] {
        assert_eq!(sha256::hex(text.as_bytes()), want, "{text:?}");
    }
    let million = "a".repeat(1_000_000);
    assert_eq!(
        sha256::hex(million.as_bytes()),
        "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0"
    );
}

#[test]
fn a_kept_output_is_used_only_for_its_query_pin_and_limit() {
    let dir = empty("exact");
    let (a, b) = ("(check-sat)\n", "(check-sat)\n(check-sat)\n");
    let c = Cache::at(&dir, PIN);
    c.store(a, 10, &answers(&["sat"])).expect("stored");
    c.store(b, 10, &answers(&["sat", "sat"])).expect("stored");
    c.store(MODEL, 10, MODEL_OUT).expect("stored");
    assert_eq!(c.lookup(a, 10), Some(answers(&["sat"])));
    assert_eq!(c.lookup(b, 10), Some(answers(&["sat", "sat"])));
    assert_eq!(c.lookup(MODEL, 10).as_deref(), Some(MODEL_OUT));
    assert_eq!(c.lookup(a, 60), None, "another limit");
    assert_eq!(c.lookup(MODEL, 60), None, "a model at another limit");
    assert_eq!(c.lookup(&format!("{a} "), 10), None, "another query");
    // another solver pin: another key, and no entry for it
    let other = Cache::at(&dir, "5.3.3 0000");
    assert_ne!(other.key(a, 10), c.key(a, 10));
    assert_eq!(other.lookup(a, 10), None, "another pin");
    // the key holds the query and the limit too
    assert_ne!(c.key(a, 10), c.key(b, 10));
    assert_ne!(c.key(a, 10), c.key(a, 60));
    // b's entry, whole and checked, under a's key: not a's answers
    std::fs::copy(c.path(&c.key(b, 10)), c.path(&c.key(a, 10))).expect("planted");
    assert_eq!(c.lookup(a, 10), None, "an entry of another query");
    // the model's entry under a's key: not a's output
    std::fs::copy(c.path(&c.key(MODEL, 10)), c.path(&c.key(a, 10))).expect("planted");
    assert_eq!(c.lookup(a, 10), None, "a model of another query");
    // a's entry of the other pin, under this pin's key: not used
    other
        .store(a, 10, &answers(&["unsat"]))
        .expect("stored with the other pin");
    std::fs::copy(other.path(&other.key(a, 10)), c.path(&c.key(a, 10))).expect("planted");
    assert_eq!(c.lookup(a, 10), None, "an entry of another pin");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn an_undecided_answer_is_kept_as_it_is_and_is_no_proof() {
    let dir = empty("undecided");
    let c = Cache::at(&dir, PIN);
    let q = small().query;
    for got in [&["sat", "timeout"][..], &["sat", "unknown"], &["timeout"]] {
        c.store(&q, 10, &answers(got)).expect("stored");
        let back = c.lookup(&q, 10).expect("kept");
        assert_eq!(back, answers(got));
        assert_ne!(back, answers(&["sat", "unsat"]), "read as proved");
    }
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_corrupt_entry_is_ignored() {
    let dir = empty("corrupt");
    let c = Cache::at(&dir, PIN);
    let q = small().query;
    c.store(&q, 10, &answers(&["sat", "unsat"]))
        .expect("stored");
    let path = c.path(&c.key(&q, 10));
    let good = std::fs::read_to_string(&path).expect("an entry");
    let e = entry::read(&good).expect("whole");
    assert_eq!(e.output, answers(&["sat", "unsat"]));
    let body = good.rsplit_once("; sha256 ").expect("a checksum").0;
    for (why, text) in [
        (
            "an answer changed",
            good.replacen("sat\nunsat\n", "sat\nunknown\n", 1),
        ),
        ("truncated", good[..good.len() / 2].to_string()),
        ("no checksum", body.to_string()),
        // an answer that is not one of the four, the entry otherwise
        // whole (its length and checksum right)
        (
            "an unknown answer",
            entry::text(&e.header, "sat\nproved\n", &q),
        ),
        // a value that cannot be read, the entry otherwise whole
        (
            "an unreadable value",
            entry::text(&e.header, "sat\n((x #xzz))\n", &q),
        ),
        // the output's length past its end, with its checksum right
        (
            "a wrong length",
            resummed(&good.replacen("; output: 10 bytes", "; output: 9999 bytes", 1)),
        ),
        ("empty", String::new()),
    ] {
        assert_ne!(text, good, "{why}: not changed");
        std::fs::write(&path, &text).expect("written");
        assert_eq!(c.lookup(&q, 10), None, "{why}");
    }
    // stored again, it is whole again
    c.store(&q, 10, &answers(&["sat", "unsat"]))
        .expect("stored");
    assert_eq!(c.lookup(&q, 10), Some(answers(&["sat", "unsat"])));
    std::fs::remove_dir_all(&dir).ok();
}

/// An entry of the older form (checker 2: the answers alone, on an
/// `; answers:` line) is never read as one of this form: planted under
/// this checker's key, it is not used, and the audit counts it as of
/// another checker; an entry of this form with an older checker's header
/// is not used either.
#[test]
fn an_entry_of_an_older_form_or_checker_is_not_read() {
    let dir = empty("older");
    let c = Cache::at(&dir, PIN);
    let q = small().query;
    let header = |v: u32| format!("; recant-smt cert cache: checker {v}, z3 {PIN}, rlimit 10");
    let v2 = resummed(&format!(
        "{}\n; answers: sat, unsat\n{q}\n; sha256 \n",
        header(2)
    ));
    let path = c.path(&c.key(&q, 10));
    std::fs::write(&path, &v2).expect("planted");
    assert_eq!(entry::read(&v2), None, "the older form read");
    assert!(entry::older(&v2, cert_cache::CHECKER_VERSION));
    assert_eq!(c.lookup(&q, 10), None, "an entry of the older form");
    // this form, the older checker's header
    let old = entry::text(&header(2), &answers(&["sat", "unsat"]), &q);
    assert!(entry::read(&old).is_some());
    std::fs::write(&path, &old).expect("planted");
    assert_eq!(c.lookup(&q, 10), None, "an entry of the older checker");
    // this checker's own entry is not older
    c.store(&q, 10, &answers(&["sat", "unsat"]))
        .expect("stored");
    let now = std::fs::read_to_string(&path).expect("an entry");
    assert!(!entry::older(&now, cert_cache::CHECKER_VERSION));
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn entries_written_at_once_are_whole() {
    let dir = empty("parallel");
    let c = Cache::at(&dir, PIN);
    let q = small().query;
    std::thread::scope(|s| {
        for i in 0..8 {
            let (c, q) = (&c, &q);
            s.spawn(recant_meter::carry(move || {
                for _ in 0..25 {
                    let a = if i % 2 == 0 { "unsat" } else { "timeout" };
                    c.store(q, 10, &answers(&["sat", a])).expect("stored");
                    let got = c.lookup(q, 10).expect("a whole entry");
                    assert!(
                        got == answers(&["sat", "unsat"]) || got == answers(&["sat", "timeout"])
                    );
                }
            }));
        }
    });
    let names: Vec<String> = std::fs::read_dir(&dir)
        .expect("the directory")
        .map(|e| {
            e.expect("an entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    assert_eq!(
        names,
        [format!("{}.smt2", c.key(&q, 10))],
        "no temporary file left"
    );
    std::fs::remove_dir_all(&dir).ok();
}

/// A kept undecided answer is the answer: the claim, which proves when
/// run, is undecided with it, at once; with an empty cache it proves.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_kept_undecided_answer_is_not_run_again() {
    let (z3, dir) = (z3(), empty("prove"));
    let c = Cache::at(&dir, &solver::pin());
    let cert = small();
    let v = cert::prove_in(&z3, &c, &cert, solver::ATTEMPT_RLIMIT).expect("ran");
    assert_eq!(v.outcome, Outcome::Proved);
    let kept = c.lookup(&cert.query, solver::ATTEMPT_RLIMIT);
    assert_eq!(kept, Some(answers(&["sat", "unsat"])));
    c.store(
        &cert.query,
        solver::ATTEMPT_RLIMIT,
        &answers(&["sat", "timeout"]),
    )
    .expect("stored");
    let v = cert::prove_in(&z3, &c, &cert, solver::ATTEMPT_RLIMIT).expect("ran");
    assert!(matches!(v.outcome, Outcome::Unknown(_)), "{:?}", v.outcome);
    assert_eq!(v.secs, 0.0, "run again");
    std::fs::remove_dir_all(&dir).ok();
}

/// The 24-bit prime of [`an_rlimit_gives_the_same_answer_every_time`]
/// (`unknown` at 2M rlimit, `unsat` at [`solver::ATTEMPT_RLIMIT`]), then
/// [`MODEL`]: a model query whose output depends on its rlimit.
fn limited_model() -> String {
    format!("{PRIME}(reset)\n{MODEL}")
}

/// A model run is kept whole, under the rlimit it ran at, and a kept one
/// reads as a fresh run gives it (#223): run through an empty cache at
/// two limits, each entry holds that limit's output (`unknown` at 2M,
/// `unsat` at the attempt limit, then the model) under its own key and
/// header; read back, each is the fresh run's output, with no time spent.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_model_is_kept_whole_under_the_rlimit_it_ran_at() {
    let (z3, dir) = (z3(), empty("model"));
    let c = Cache::at(&dir, &solver::pin());
    let q = limited_model();
    for (r, first) in [(2_000_000, "unknown"), (solver::ATTEMPT_RLIMIT, "unsat")] {
        let want = format!("{first}\n{MODEL_OUT}");
        let fresh = z3.run_for(&q, r).expect("ran").stdout;
        assert_eq!(fresh, want, "rlimit {r}");
        let ran = c.output(&z3, &q, r).expect("ran");
        assert_eq!(ran.stdout, want, "rlimit {r}");
        assert!(ran.secs > 0.0, "rlimit {r}: not run");
        let text = std::fs::read_to_string(c.path(&c.key(&q, r))).expect("kept");
        let e: Entry = entry::read(&text).expect("whole");
        assert_eq!((e.rlimit(), e.output.as_str()), (Some(r), want.as_str()));
        let kept = c.output(&z3, &q, r).expect("kept");
        assert_eq!((kept.stdout.as_str(), kept.secs), (want.as_str(), 0.0));
    }
    std::fs::remove_dir_all(&dir).ok();
}

/// The audit run reruns each decided entry, models too, and compares its
/// whole output at the entry's own rlimit: a kept answer the solver does
/// not give (a planted `sat` for a claim that proves) and a kept model
/// with one value changed fail it, a model kept at 2M rlimit (`unknown`
/// first) passes it; the undecided entry and the one of another pin are
/// not run.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn the_audit_finds_a_kept_output_the_solver_does_not_give() {
    let (z3, dir) = (z3(), empty("audit"));
    let c = Cache::at(&dir, &solver::pin());
    let q = small().query;
    // the audit reruns each entry with its own rlimit
    const R: u64 = solver::ATTEMPT_RLIMIT;
    c.store(&q, R, &answers(&["sat", "unsat"])).expect("stored");
    c.store(&q, R + 1, &answers(&["sat", "sat"]))
        .expect("stored");
    c.store(&q, R + 2, &answers(&["sat", "timeout"]))
        .expect("stored");
    Cache::at(&dir, PIN)
        .store(&q, R, &answers(&["sat", "sat"]))
        .expect("stored");
    c.output(&z3, MODEL, R).expect("ran");
    c.store(MODEL, R + 1, &MODEL_OUT.replace("#x04", "#x05"))
        .expect("stored");
    // a model whose output depends on its rlimit: rerun at its own
    c.output(&z3, &limited_model(), 2_000_000).expect("ran");
    let a = audit(&z3, &c, 2).expect("audited");
    assert_eq!(
        (a.rerun, a.models, a.undecided, a.stale, a.corrupt),
        (3, 3, 1, 1, 0)
    );
    assert_eq!(a.failed.len(), 2, "{:?}", a.failed);
    for bad in [c.key(&q, R + 1), c.key(MODEL, R + 1)] {
        assert!(a.failed.iter().any(|f| f.contains(&bad)), "{:?}", a.failed);
    }
    let e: Entry =
        entry::read(&std::fs::read_to_string(c.path(&c.key(&q, R + 1))).expect("an entry"))
            .expect("whole");
    assert_eq!(e.query, q);
    std::fs::remove_dir_all(&dir).ok();
}

/// A query that needs about 5M rlimit: the prime 2^24 - 3 has no factors
/// over 1.
const PRIME: &str = "(declare-const x (_ BitVec 64))(declare-const y (_ BitVec 64))\
(assert (= (bvmul x y) #x0000000000fffffd))(assert (bvugt x #x0000000000000001))\
(assert (bvugt y #x0000000000000001))(assert (bvult x #x0000000100000000))\
(assert (bvult y #x0000000100000000))\n(check-sat)\n";

/// The resource limit is deterministic (#170): a query that needs more
/// than its rlimit is `unknown`, having spent exactly that budget, on every
/// run; with a large enough rlimit it is decided. The query: [`PRIME`]
/// (`unsat` at about 5M rlimit, under a second; #222: the 32-bit prime
/// before took 58M, 16 s).
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn an_rlimit_gives_the_same_answer_every_time() {
    let (z3, q) = (z3(), PRIME);
    // the three runs at once (#194)
    let limits = [2_000_000, 2_000_000, solver::ATTEMPT_RLIMIT];
    let runs = recant_smt::cert_par::each(&limits, |r| cert_cache::solve(&z3, q, *r));
    let mut spends = Vec::new();
    for (r, run) in limits.iter().zip(runs) {
        let (a, _, spent) = run.expect("ran");
        if *r == solver::ATTEMPT_RLIMIT {
            assert_eq!(a, ["unsat"], "spent {spent}");
        } else {
            assert_eq!(a, ["unknown"]);
            assert!((2_000_000..2_100_000).contains(&spent), "{spent}");
            spends.push(spent);
        }
    }
    // the same limit spends the same work every time
    assert_eq!(spends[0], spends[1], "{spends:?}");
}

/// A claim whose lemmas are not all proved is not proved (#194: the
/// lemmas are decided at once, then read in order): with a refuted lemma
/// after a proved one, the claim is undecided, and the refuted one is
/// named; with every lemma proved, the claim proves.
/// A run that fails is never kept (#223): an error in the query (a
/// `get-value` of a name never declared), and a model asked for after the
/// rlimit ran out (`unknown`, then Z3's "model is not available" error).
/// Each gives an error from [`Cache::output`], and no entry: the next run
/// asks the solver again.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_failed_run_is_not_kept() {
    let (z3, dir) = (z3(), empty("failed"));
    let c = Cache::at(&dir, PIN);
    let undeclared = "(declare-const x (_ BitVec 8))\n(check-sat)\n(get-value (y))\n";
    let spent = "(declare-const x (_ BitVec 64))(declare-const y (_ BitVec 64))\
(assert (= (bvmul x y) #x0000000000fffffd))(assert (bvugt x #x0000000000000001))\
(assert (bvugt y #x0000000000000001))(assert (bvult x #x0000000100000000))\
(assert (bvult y #x0000000100000000))\n(check-sat)\n(get-value (x))\n";
    for (what, q, r) in [
        ("an undeclared name", undeclared, 1_000_000),
        ("no model", spent, 2_000_000),
    ] {
        let got = c.output(&z3, q, r);
        assert!(got.is_err(), "{what}: {got:?}");
        assert!(!c.path(&c.key(q, r)).exists(), "{what}: kept");
        assert_eq!(c.lookup(q, r), None, "{what}");
    }
    let kept = std::fs::read_dir(&dir).expect("the cache dir").count();
    assert_eq!(kept, 0, "no entry and no temporary file left");
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_claim_with_a_lemma_not_proved_is_not_proved() {
    let (z3, dir) = (z3(), empty("lemmas"));
    let c = Cache::at(&dir, &solver::pin());
    let decl = "(declare-const x (_ BitVec 8))\n";
    let wrong = Certificate {
        name: "x + x = 0".into(),
        query: format!(
            "{decl}(check-sat)\n(reset)\n{decl}(assert (not (= (bvadd x x) #x00)))\n(check-sat)\n"
        ),
        ..small()
    };
    let mut claim = small();
    claim.lemmas = vec![small(), wrong, small()];
    let v = cert::prove_in(&z3, &c, &claim, solver::ATTEMPT_RLIMIT).expect("ran");
    match &v.outcome {
        Outcome::Unknown(why) => assert!(why.starts_with("lemma x + x = 0: Refuted"), "{why}"),
        other => panic!("proved with a refuted lemma: {other:?}"),
    }
    claim.lemmas = vec![small(), small()];
    let v = cert::prove_in(&z3, &c, &claim, solver::ATTEMPT_RLIMIT).expect("ran");
    assert_eq!(v.outcome, Outcome::Proved);
    std::fs::remove_dir_all(&dir).ok();
}
