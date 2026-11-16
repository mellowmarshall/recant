//! The certificates lock (#556; crate README, The certificates lock),
//! with no solver: its format, the rules on its rows, the replay handle
//! (a miss is an error; it runs no solver), the recording replay of the
//! reproduction (#562), the ratchet, and that only test support and the
//! lock tool make a replay or a recording handle.

use recant_smt::cert::{self, Certificate, Claim, Outcome};
use recant_smt::cert_cache::Cache;
use recant_smt::cert_lock::{
    self, CertRow, Lock, MAX_VALUES, Replay, Status, cut, hash, parse, render, solver_line,
};
use recant_smt::cert_lock_compare::{
    REFUSAL_LINES, ROW_WIDTH, differences, of_tests_differences, refusal,
};
use recant_smt::cert_lock_ratchet::{drops, judge};
use recant_smt::cert_lock_record::{Recorder, merge};
use recant_smt::cert_lock_rules::{check, disagreements, listed};
use recant_smt::solver::{ATTEMPT_RLIMIT, LONG_RLIMIT, Z3};
use std::sync::Arc;

/// A one-claim query: the premises, then the claim.
const QUERY: &str = "(declare-const x (_ BitVec 8))\n(check-sat)\n(reset)\n(declare-const x (_ BitVec 8))\n(assert (not (= x x)))\n(check-sat)\n";

fn cert_of(query: &str) -> Certificate {
    Certificate {
        claim: Claim::Rule,
        name: "x is x".into(),
        query: query.into(),
        inputs: vec!["x".into()],
        lemmas: Vec::new(),
        refine: None,
    }
}

fn row(name: &str, claim: &str, status: Status, asked: &[(&str, u64)]) -> CertRow {
    CertRow {
        test: "t".into(),
        claim: claim.into(),
        target: "x86_64".into(),
        name: name.into(),
        ordinal: 0,
        key: (hash(name), ATTEMPT_RLIMIT),
        status,
        asked: asked.iter().map(|(q, r)| (hash(q), *r)).collect(),
        lemmas: Vec::new(),
        parts: Vec::new(),
    }
}

/// A lock of one query with `output`, and one certificate row of `status`.
fn lock_of(output: &str, status: Status) -> Lock {
    let mut lock = Lock {
        solver: solver_line(),
        ..Lock::default()
    };
    lock.queries
        .insert((hash(QUERY), ATTEMPT_RLIMIT), output.into());
    lock.certs
        .push(row("x is x", "Rule", status, &[(QUERY, ATTEMPT_RLIMIT)]));
    lock
}

#[test]
fn a_lock_reads_back_as_written_and_the_same_twice() {
    let mut lock = lock_of("sat\nsat\n((x #x00))\n", Status::Refuted);
    lock.queries.insert((hash("q2"), 7), "a\\b\tc".into());
    let text = render(&lock);
    assert!(text.starts_with(cert_lock::MARKER), "{text}");
    assert_eq!(parse(&text).expect("parses").queries, lock.queries);
    assert_eq!(
        render(&parse(&text).expect("parses")),
        text,
        "the same text twice"
    );
    assert!(parse("Q\tnot-a-hash\t1\tsat").is_err());
}

#[test]
fn a_status_must_follow_from_its_rows() {
    let ok = [
        ("sat\nunsat\n", Status::Proved),
        ("sat\nunknown\n", Status::Undecided),
        ("unsat\nunsat\n", Status::Vacuous),
    ];
    for (out, st) in ok {
        assert_eq!(check(&lock_of(out, st)), Vec::<String>::new(), "{out:?}");
    }
    // a status edited alone is refused
    for (out, st) in [
        ("sat\nunknown\n", Status::Proved),
        ("sat\nsat\n((x #x00))\n", Status::Proved),
        ("sat\nunsat\n", Status::Refuted),
    ] {
        let bad = check(&lock_of(out, st));
        assert!(
            bad.iter().any(|b| b.contains("its rows give")),
            "{out:?}: {bad:?}"
        );
    }
    // a query no certificate row names, and a row naming no query
    let mut lock = lock_of("sat\nunsat\n", Status::Proved);
    lock.queries.insert((hash("other"), 1), "sat\n".into());
    lock.certs
        .push(row("y", "Rule", Status::Proved, &[("missing", 1)]));
    let bad = check(&lock);
    assert!(
        bad.iter()
            .any(|b| b.contains("named by no certificate row")),
        "{bad:?}"
    );
    assert!(bad.iter().any(|b| b.contains("does not have")), "{bad:?}");
}

#[test]
fn lift_struct_proved_and_lift_sim_refuted_is_a_disagreement() {
    let mut lock = Lock::default();
    lock.certs.push(row("f", "LiftStruct", Status::Proved, &[]));
    lock.certs.push(row("f", "LiftSim", Status::Refuted, &[]));
    lock.certs.push(row("g", "LiftStruct", Status::Proved, &[]));
    lock.certs.push(row("g", "LiftSim", Status::Undecided, &[]));
    assert_eq!(disagreements(&lock).len(), 1, "{:?}", disagreements(&lock));
}

/// The replay handle answers from the lock, and a certificate whose text
/// changed by one byte has no row: an error naming the writer's command,
/// never an answer. It runs no solver.
#[test]
fn the_replay_answers_from_the_lock_and_a_changed_text_fails() {
    let lock = lock_of("sat\nunsat\n", Status::Proved);
    let z3 = Z3::replay(Arc::new(Replay::of(&render(&lock)).expect("a lock")));
    let cache = Cache::at(
        std::path::Path::new("/nonexistent/recant-cert-cache"),
        "none",
    );
    let v = cert::prove_in(&z3, &cache, &cert_of(QUERY), ATTEMPT_RLIMIT).expect("replayed");
    assert_eq!(v.outcome, Outcome::Proved);
    let changed = QUERY.replace("(_ BitVec 8))\n(assert", "(_ BitVec 8))\n(assert ");
    let e = cert::prove_in(&z3, &cache, &cert_of(&changed), ATTEMPT_RLIMIT).expect_err("a miss");
    assert!(e.contains(cert_lock::WRITE) && e.contains("no row"), "{e}");
    assert!(
        z3.run_for(QUERY, ATTEMPT_RLIMIT).is_err(),
        "a replay runs no solver"
    );
    let stale = render(&lock).replace(&solver_line(), "checker 0, z3 other");
    assert!(Replay::of(&stale).is_err(), "a lock of another solver");
}

/// The lock a recording replay of `text` writes (the reproduction of
/// #562, on one certificate): the rows of a run of `cert_of(QUERY)`.
fn reproduced(text: &str, dir: &str) -> Result<String, String> {
    let dir = std::env::temp_dir().join(format!("recant-repro-{dir}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("a temporary dir");
    let rec = Recorder::new(&dir, "t", "x86_64", false).expect("a recorder");
    let z3 = Z3::replay_recording(Arc::new(Replay::of(text)?), Arc::new(rec));
    let cache = Cache::at(
        std::path::Path::new("/nonexistent/recant-cert-cache"),
        "none",
    );
    let out = cert::prove_in(&z3, &cache, &cert_of(QUERY), ATTEMPT_RLIMIT)
        .and_then(|v| {
            assert_eq!(v.outcome, Outcome::Proved);
            assert!(
                z3.run_for(QUERY, ATTEMPT_RLIMIT).is_err(),
                "it runs no solver"
            );
            merge(&dir)
        })
        .map(|l| render(&l));
    std::fs::remove_dir_all(&dir).ok();
    out
}

/// The recording replay (#562): it answers from the lock, records the
/// rows of the run, and writes again the lock it replays, byte for byte;
/// a stale query row, a removed certificate row and two rows swapped are
/// each a difference; a query with no row is an error, never an answer.
#[test]
fn a_recording_replay_writes_again_the_lock_it_replays() {
    // the committed lock of this run: the rows the record writes
    let seed = render(&lock_of("sat\nunsat\n", Status::Proved));
    let kept = reproduced(&seed, "seed").expect("recorded");
    assert_eq!(reproduced(&kept, "again").expect("replayed"), kept);
    assert_eq!(differences(&kept, &kept), Vec::<String>::new());
    let lines: Vec<&str> = kept.lines().collect();
    let q = lines
        .iter()
        .position(|l| l.starts_with("Q\t"))
        .expect("a query row");
    let c = lines
        .iter()
        .position(|l| l.starts_with("C\t"))
        .expect("a certificate row");
    let join = |ls: &[&str]| ls.iter().map(|l| format!("{l}\n")).collect::<String>();
    // a stale query row: a copy of the row under another hash
    let stale = lines[q].replacen(&hash(QUERY), &hash("stale"), 1);
    let mut more = lines.clone();
    more.insert(q + 1, &stale);
    // a certificate row removed; two rows swapped
    let mut less = lines.clone();
    less.remove(c);
    let mut swapped = lines.clone();
    swapped.swap(q, c);
    for (what, text) in [
        ("stale", join(&more)),
        ("removed", join(&less)),
        ("swapped", join(&swapped)),
    ] {
        assert_ne!(text, kept, "{what}");
        let now = reproduced(&text, what).expect("replayed");
        assert_eq!(now, kept, "{what}: the run records what the source asks");
        assert!(!differences(&text, &now).is_empty(), "{what}: a difference");
    }
    // a changed certificate row alone is a difference too (not only queries)
    let status = lines[c].replacen("\tproved\t", "\tundecided\t", 1);
    assert_ne!(status, lines[c], "{}", lines[c]);
    let mut edited = lines.clone();
    edited[c] = &status;
    assert!(!differences(&join(&edited), &kept).is_empty());
    // a query with no row: an error naming the writer, never an answer
    let empty = render(&Lock {
        solver: solver_line(),
        ..Lock::default()
    });
    let e = reproduced(&empty, "miss").expect_err("a miss");
    assert!(e.contains("no row") && e.contains(cert_lock::WRITE), "{e}");
}

/// A refusal (#564, PLAYBOOK §1.1) is at most 10 lines whatever the
/// count of rows: the count, the first rows cut to their width, the full
/// log and the repair.
#[test]
fn a_refusal_is_at_most_ten_lines_and_names_its_log() {
    let rows: Vec<String> = (0..50)
        .map(|i| format!("+ now: C\t{}", "x".repeat(300 + i)))
        .collect();
    let log = std::path::Path::new("/target/debug/certs-lock/check.log");
    for n in [0, 1, 5, 6, 50] {
        let text = refusal("certs.lock: the rules", &rows[..n], log, "the fix");
        let lines: Vec<&str> = text.lines().collect();
        assert!(
            lines.len() <= REFUSAL_LINES,
            "{n} rows: {} lines",
            lines.len()
        );
        assert!(lines[0].contains(&format!("{n} row(s)")), "{text}");
        assert!(
            text.contains("/target/debug/certs-lock/check.log"),
            "{text}"
        );
        assert_eq!(lines.last(), Some(&"the fix"));
        assert!(
            lines.iter().all(|l| l.chars().count() <= ROW_WIDTH + 60),
            "{text}"
        );
    }
}

/// The comparison of some tests' rows (#564) sees every row of each of
/// those tests, certificate and query rows, and no row of another test.
#[test]
fn the_comparison_of_some_tests_sees_each_of_their_rows() {
    let mut kept = lock_of("sat\nunsat\n", Status::Proved);
    let mut b = row("y", "Rule", Status::Proved, &[(QUERY, ATTEMPT_RLIMIT)]);
    b.test = "u".into();
    kept.certs.push(b);
    let mut other = row("z", "Rule", Status::Proved, &[]);
    other.test = "w".into();
    kept.certs.push(other);
    let tests = ["t", "u"];
    let parsed = parse(&render(&kept)).expect("a lock");
    assert_eq!(
        of_tests_differences(&parsed, &parsed, &tests),
        Vec::<String>::new()
    );
    // a row of another test is not these tests' difference
    let mut now = parsed.clone();
    now.certs.retain(|r| r.test != "w");
    assert_eq!(
        of_tests_differences(&parsed, &now, &tests),
        Vec::<String>::new()
    );
    // each test's certificate row, and the query row, counts
    for test in tests {
        let mut now = parsed.clone();
        for r in now.certs.iter_mut().filter(|r| r.test == test) {
            r.status = Status::Undecided;
        }
        assert!(
            !of_tests_differences(&parsed, &now, &tests).is_empty(),
            "{test}"
        );
    }
    let mut now = parsed.clone();
    now.queries
        .values_mut()
        .for_each(|o| *o = "sat\nunknown\n".into());
    assert!(
        !of_tests_differences(&parsed, &now, &tests).is_empty(),
        "a query row"
    );
}

/// The rule of the recorded tests (#564): a row of a test that is not in
/// `cert_lock::RECORDED` is refused, and so is a listed test with no row.
#[test]
fn a_row_of_a_test_not_recorded_is_refused() {
    let mut lock = Lock::default();
    for (_, t) in cert_lock::RECORDED {
        let mut r = row(t, "Rule", Status::Proved, &[]);
        r.test = t.to_string();
        lock.certs.push(r);
    }
    assert_eq!(listed(&lock), Vec::<String>::new());
    let mut stale = lock.clone();
    stale.certs.push(row("gone", "Rule", Status::Proved, &[]));
    let bad = listed(&stale);
    assert!(bad.len() == 1 && bad[0].contains("the test t:"), "{bad:?}");
    let mut fewer = lock.clone();
    fewer.certs.pop();
    let bad = listed(&fewer);
    assert!(bad.len() == 1 && bad[0].contains("has no row"), "{bad:?}");
}

#[test]
fn a_proved_row_that_drops_needs_a_declared_line() {
    let base = lock_of("sat\nunsat\n", Status::Proved);
    let head = lock_of("sat\nunknown\n", Status::Undecided);
    let down = drops(&base, &head);
    assert_eq!(down.len(), 1);
    assert_eq!(judge(&down, "").len(), 1);
    let body = "## Certificate Intent\n- DROP cert t Rule x86_64 x is x (undecided since the encoding grew)\n";
    assert_eq!(judge(&down, body), Vec::<String>::new());
    assert_eq!(judge(&[], body).len(), 1, "a line that drops nothing");
    assert!(
        drops(&head, &base).is_empty(),
        "a row may go to proved freely"
    );
    assert_eq!(drops(&base, &Lock::default()).len(), 1, "a removed row");
}

/// Trust (#556): only `recant-smt`'s own solver module and the lock tool
/// may name the replay or recording constructors or the record run's
/// variable in any crate's `src`: the product never takes an answer from
/// the lock. Test support (`tests/`) makes them.
#[test]
fn only_test_support_and_the_lock_tool_make_a_replay_or_recording_handle() {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
    let allowed = [
        "crates/recant-smt/src/solver.rs",
        "crates/recant-smt/src/bin/recant-certs-lock.rs",
    ];
    let names = [
        "Z3::replay",
        "replay_recording",
        ".recording(",
        "Recorder::new",
        "RECANT_CERT_LOCK",
    ];
    let mut found = Vec::new();
    let mut stack = vec![std::path::PathBuf::from(root).join("crates")];
    let mut files = 0;
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).expect("a directory").flatten() {
            let p = e.path();
            let rel = p
                .strip_prefix(root)
                .expect("under the root")
                .to_string_lossy()
                .into_owned();
            if p.is_dir() && !rel.contains("/tests") && !rel.ends_with("/target") {
                stack.push(p);
            } else if rel.contains("/src/") && rel.ends_with(".rs") {
                files += 1;
                let text = std::fs::read_to_string(&p).expect("a source");
                for (n, l) in text.lines().enumerate() {
                    let code = l.trim_start();
                    if !code.starts_with("//")
                        && names.iter().any(|x| code.contains(x))
                        && !allowed.contains(&rel.as_str())
                    {
                        found.push(format!("{rel}:{}: {code}", n + 1));
                    }
                }
            }
        }
    }
    assert!(files > 100, "the crates' sources: {files}");
    assert!(
        found.is_empty(),
        "a replay or recording handle outside test support and the lock tool: {found:#?}"
    );
}

/// A counterexample past [`MAX_VALUES`] bytes is cut from its row (its
/// answers, and its values' hash and count): the no-solver check accepts
/// the row (the status follows from the answers), the replayed outcome
/// is `Refuted`, and a read of its values is an error naming the row and
/// the writer's command, never an empty counterexample.
#[test]
fn a_cut_counterexample_is_refuted_and_its_values_cannot_be_read() {
    let pairs: String = (0..600).map(|i| format!(" (x{i} #x00)")).collect();
    let whole = format!("sat\nsat\n({pairs})\n");
    let kept = cut(&whole);
    assert!(
        kept.len() < 200
            && kept.starts_with("sat\nsat\nvalues sha256:")
            && kept.ends_with(" 600\n"),
        "{kept}"
    );
    assert_eq!(
        cut("sat\nsat\n((x #x00))\n"),
        "sat\nsat\n((x #x00))\n",
        "a small one is kept whole"
    );
    assert!(whole.len() > MAX_VALUES);
    let model = format!("{QUERY}(get-value (x))\n");
    let mut lock = lock_of("sat\nsat\n", Status::Refuted);
    lock.queries.insert((hash(&model), LONG_RLIMIT), kept);
    lock.certs[0].asked.push((hash(&model), LONG_RLIMIT));
    assert_eq!(
        check(&lock),
        Vec::<String>::new(),
        "a cut row passes the check"
    );
    let z3 = Z3::replay(Arc::new(Replay::of(&render(&lock)).expect("a lock")));
    let cache = Cache::at(
        std::path::Path::new("/nonexistent/recant-cert-cache"),
        "none",
    );
    let o = cert::prove_in(&z3, &cache, &cert_of(QUERY), ATTEMPT_RLIMIT)
        .expect("replayed")
        .outcome;
    assert!(matches!(o, Outcome::Refuted(_)), "{o:?}");
    let Outcome::Refuted(cex) = o else {
        unreachable!()
    };
    let read = std::panic::catch_unwind(|| cex.len()).expect_err("a read of cut values");
    let msg = read.downcast_ref::<String>().cloned().unwrap_or_default();
    assert!(
        msg.contains("keeps no values") && msg.contains(cert_lock::WRITE),
        "{msg}"
    );
}
