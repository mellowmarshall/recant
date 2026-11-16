//! The reproduction of the certificates lock in Tier 2 (#564; crate
//! README, The certificates lock): each test binary's recorded bodies run
//! with a replay of `certs.lock` that records, and their rows are
//! compared with the lock's rows of those tests.

use recant_smt::cert_lock::Replay;
use recant_smt::cert_lock_record::Recorder;
use recant_smt::solver::Z3;
use std::path::{Path, PathBuf};

/// The committed certificates lock (`certs.lock`): its text.
fn lock_text() -> &'static str {
    static TEXT: recant_meter::Once<String> = recant_meter::Once::new();
    TEXT.get_or_init(|| {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../certs.lock");
        std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{path}: {e}"))
    })
}

/// A recorded test's body (#564): the name its rows carry in the lock
/// (recant_smt::cert_lock::RECORDED), the target of the IR it reads, and
/// the body, which takes a solver handle.
pub type Body = (&'static str, &'static str, fn(&Z3));

/// The full log of the reproduction of the test binary `binary`: a file
/// under the target directory (`CARGO_TARGET_TMPDIR`), kept after the run.
pub fn reproduction_log(binary: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("certs-lock-{binary}.log"))
}

/// The reproduction of the lock's rows of the test binary `binary` (#564),
/// with no solver: every body of `bodies` runs on a thread of its own with
/// a replay of `certs.lock` that records (`Z3::replay_recording`) to a
/// directory of this run, so the suites' own assertions are checked on
/// the recorded answers; then the rows they recorded must be the lock's
/// rows of those tests, byte for byte (recant_smt::cert_lock_compare). A
/// failing body is named; a refusal is at most 10 lines and names its
/// full log ([`reproduction_log`]) and the writer's command.
pub fn reproduce(binary: &str, bodies: &[Body]) {
    use recant_smt::cert_lock_compare::of_tests_differences;
    let names: Vec<&str> = bodies.iter().map(|(n, _, _)| *n).collect();
    let listed: Vec<&str> = recant_smt::cert_lock::RECORDED
        .iter()
        .filter(|(b, _)| *b == binary)
        .map(|(_, t)| *t)
        .collect();
    assert_eq!(
        names, listed,
        "the bodies of {binary} are cert_lock::RECORDED's"
    );
    let replay = std::sync::Arc::new(Replay::of(lock_text()).unwrap_or_else(|e| panic!("{e}")));
    let dir =
        std::env::temp_dir().join(format!("recant-lock-rows-{binary}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display()));
    let failed: Vec<String> = std::thread::scope(|s| {
        let runs: Vec<_> = bodies
            .iter()
            .map(|(name, target, body)| {
                let rec =
                    Recorder::new(&dir, name, target, false).unwrap_or_else(|e| panic!("{e}"));
                let z3 = Z3::replay_recording(replay.clone(), std::sync::Arc::new(rec));
                let run = recant_meter::carry(move || body(&z3));
                let t = std::thread::Builder::new().name(name.to_string());
                (*name, t.spawn_scoped(s, run).expect("a thread"))
            })
            .collect();
        runs.into_iter()
            .filter_map(|(name, h)| {
                let e = h.join().err()?;
                let why = e
                    .downcast_ref::<String>()
                    .cloned()
                    .or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string()))
                    .unwrap_or_default();
                Some(format!("{name}: {}", why.replace('\n', " ")))
            })
            .collect()
    });
    let now = recant_smt::cert_lock_record::merge(&dir);
    std::fs::remove_dir_all(&dir).ok();
    let log = reproduction_log(binary);
    fn refuse(log: &Path, head: String, rows: &[String]) -> ! {
        recant_smt::cert_lock_compare::write_log(log, &head, rows)
            .unwrap_or_else(|e| panic!("{e}"));
        let fix = format!(
            "write the lock again with Z3: {}",
            recant_smt::cert_lock::WRITE
        );
        panic!(
            "{}",
            recant_smt::cert_lock_compare::refusal(&head, rows, log, &fix)
        )
    }
    if !failed.is_empty() {
        refuse(
            &log,
            format!("{binary}: a recorded body fails on the answers of certs.lock"),
            &failed,
        );
    }
    let now = now.unwrap_or_else(|e| panic!("{binary}: the recorded rows: {e}"));
    let kept = recant_smt::cert_lock::parse(lock_text()).unwrap_or_else(|e| panic!("{e}"));
    let diff = of_tests_differences(&kept, &now, &names);
    if !diff.is_empty() {
        refuse(
            &log,
            format!("{binary}: certs.lock is not what its recorded bodies record now"),
            &diff,
        );
    }
    println!(
        "{binary}: the rows of {} recorded tests are certs.lock's, byte for byte",
        names.len()
    );
}
