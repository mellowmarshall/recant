//! The certificate cache (`recant_smt::cert_cache`, #160). With no solver:
//! SHA-256 on its standard vectors; an entry is used only for its exact
//! query, pin and limit (a planted entry with another query under the key
//! is not used); an undecided answer is kept as it is and is never the
//! answers of a proof; a corrupt entry is ignored; entries written at once
//! by many threads are whole. With Z3: a kept undecided answer leaves a
//! claim that proves undecided (it is not run again), and the audit run
//! finds a kept answer the solver does not give.

use crate::support::z3;
use recant_smt::cert::{self, Certificate, Claim, Outcome};
use recant_smt::cert_cache::{self, Cache, Entry};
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

/// Answers from words.
fn answers(a: &[&str]) -> Vec<String> {
    a.iter().map(|s| s.to_string()).collect()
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
fn a_kept_answer_is_used_only_for_its_query_pin_and_limit() {
    let dir = empty("exact");
    let (a, b) = ("(check-sat)\n", "(check-sat)\n(check-sat)\n");
    let c = Cache::at(&dir, PIN);
    c.store(a, 10, &answers(&["sat"])).expect("stored");
    c.store(b, 10, &answers(&["sat", "sat"])).expect("stored");
    assert_eq!(c.lookup(a, 10), Some(answers(&["sat"])));
    assert_eq!(c.lookup(b, 10), Some(answers(&["sat", "sat"])));
    assert_eq!(c.lookup(a, 60), None, "another limit");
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
    let e = cert_cache::read(&good).expect("whole");
    assert_eq!(e.answers, answers(&["sat", "unsat"]));
    // an answer that is not one of the four, with its checksum right
    let body = good.rsplit_once("; sha256 ").expect("a checksum").0;
    let bad = body.replace("; answers: sat, unsat", "; answers: sat, proved");
    let resummed = format!("{bad}; sha256 {}\n", sha256::hex(bad.as_bytes()));
    let changed = good.replace("; answers: sat, unsat", "; answers: sat, unknown");
    for (why, text) in [
        ("an answer changed", changed),
        ("truncated", good[..good.len() / 2].to_string()),
        ("no checksum", body.to_string()),
        ("an unknown answer", resummed),
        ("empty", String::new()),
    ] {
        std::fs::write(&path, &text).expect("written");
        assert_eq!(c.lookup(&q, 10), None, "{why}");
    }
    // stored again, it is whole again
    c.store(&q, 10, &answers(&["sat", "unsat"]))
        .expect("stored");
    assert_eq!(c.lookup(&q, 10), Some(answers(&["sat", "unsat"])));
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

/// The audit run reruns each decided entry: a kept answer the solver does
/// not give (a planted `sat` for a claim that proves) fails it; the
/// undecided entry and the one of another pin are not run.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn the_audit_finds_a_kept_answer_the_solver_does_not_give() {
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
    let a = cert_cache::audit(&z3, &c, 2).expect("audited");
    assert_eq!((a.rerun, a.undecided, a.stale, a.corrupt), (1, 1, 1, 0));
    assert_eq!(a.failed.len(), 1, "{:?}", a.failed);
    assert!(a.failed[0].contains(&c.key(&q, R + 1)), "{:?}", a.failed);
    let e: Entry =
        cert_cache::read(&std::fs::read_to_string(c.path(&c.key(&q, R + 1))).expect("an entry"))
            .expect("whole");
    assert_eq!(e.query, q);
    std::fs::remove_dir_all(&dir).ok();
}

/// The resource limit is deterministic (#170): a query that needs more
/// than its rlimit is `unknown`, having spent exactly that budget, on every
/// run; with a large enough rlimit it is decided. The query: the prime
/// 2^24 - 3 has no factors over 1 (`unsat` at about 5M rlimit, under a
/// second; #222: the 32-bit prime before took 58M, 16 s).
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn an_rlimit_gives_the_same_answer_every_time() {
    let z3 = z3();
    let q = "(declare-const x (_ BitVec 64))(declare-const y (_ BitVec 64))\
(assert (= (bvmul x y) #x0000000000fffffd))(assert (bvugt x #x0000000000000001))\
(assert (bvugt y #x0000000000000001))(assert (bvult x #x0000000100000000))\
(assert (bvult y #x0000000100000000))\n(check-sat)\n";
    // the three runs at once (#194)
    let limits = [2_000_000, 2_000_000, solver::ATTEMPT_RLIMIT];
    let runs = recant_smt::cert_par::each(&limits, |r| cert_cache::solve(&z3, q, *r));
    let mut spends = Vec::new();
    for (r, run) in limits.iter().zip(runs) {
        let (a, _, spent) = run.expect("ran");
        if *r == solver::ATTEMPT_RLIMIT {
            assert_eq!(a, answers(&["unsat"]), "spent {spent}");
        } else {
            assert_eq!(a, answers(&["unknown"]));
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
