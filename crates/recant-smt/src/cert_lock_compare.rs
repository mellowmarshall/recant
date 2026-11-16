//! The comparison of a recorded lock with the committed one (#564): the
//! rows of some recorded tests ([`of_tests`]), every row that differs
//! ([`differences`], for a full log), and a refusal of at most
//! [`REFUSAL_LINES`] lines ([`refusal`]: PLAYBOOK §1.1) that names the
//! full log and the repair.

use crate::cert_lock::{Lock, Ref, render};
use std::collections::BTreeSet;
use std::path::Path;

/// The most lines a refusal prints (PLAYBOOK §1.1).
pub const REFUSAL_LINES: usize = 10;

/// The rows a refusal shows, at most; the rest are in its full log.
pub const SHOWN_ROWS: usize = 5;

/// The most characters of a row a refusal shows.
pub const ROW_WIDTH: usize = 160;

/// The rows of `lock` of the tests `tests`: their certificate rows, and
/// the query rows those name (every query row is named by some row: a
/// rule of `crate::cert_lock_rules`), under `lock`'s solver line.
pub fn of_tests(lock: &Lock, tests: &[&str]) -> Lock {
    let certs: Vec<_> = lock
        .certs
        .iter()
        .filter(|r| tests.contains(&r.test.as_str()))
        .cloned()
        .collect();
    let named: BTreeSet<&Ref> = certs.iter().flat_map(|r| &r.asked).collect();
    Lock {
        solver: lock.solver.clone(),
        queries: lock
            .queries
            .iter()
            .filter(|(k, _)| named.contains(k))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect(),
        certs,
    }
}

/// Every way the lock text `kept` differs from the lock text `now` that a
/// record run wrote: each row of `kept` not in `now` (`- kept: ROW`), each
/// row of `now` not in `kept` (`+ now: ROW`), or, when the rows are the
/// same, that their order or form differs. Empty when the two texts are
/// the same, byte for byte. Every row counts: the header, query rows and
/// certificate rows.
pub fn differences(kept: &str, now: &str) -> Vec<String> {
    if kept == now {
        return Vec::new();
    }
    let (a, b): (BTreeSet<&str>, BTreeSet<&str>) = (kept.lines().collect(), now.lines().collect());
    let mut out: Vec<String> = kept
        .lines()
        .filter(|l| !b.contains(l))
        .map(|l| format!("- kept: {l}"))
        .collect();
    out.extend(
        now.lines()
            .filter(|l| !a.contains(l))
            .map(|l| format!("+ now: {l}")),
    );
    if out.is_empty() {
        out.push("the same rows, in another order or another line form".to_string());
    }
    out
}

/// The difference of the rows of `tests` in the committed lock `kept`
/// and in the recorded lock `now` ([`of_tests`] of each, rendered).
pub fn of_tests_differences(kept: &Lock, now: &Lock, tests: &[&str]) -> Vec<String> {
    differences(
        &render(&of_tests(kept, tests)),
        &render(&of_tests(now, tests)),
    )
}

/// A refusal of at most [`REFUSAL_LINES`] lines: `head` (what failed) and
/// the count of `rows`, the first [`SHOWN_ROWS`] of them cut to
/// [`ROW_WIDTH`] characters, the full log `log` (which holds every row),
/// and the repair `fix` (for a lock that differs, the writer's command,
/// `crate::cert_lock::WRITE`).
pub fn refusal(head: &str, rows: &[String], log: &Path, fix: &str) -> String {
    let mut out = vec![format!("{head}: {} row(s)", rows.len())];
    out.extend(rows.iter().take(SHOWN_ROWS).map(|r| {
        let cut: String = r.chars().take(ROW_WIDTH).collect();
        format!("  {cut}")
    }));
    if rows.len() > SHOWN_ROWS {
        out.push(format!("  ... {} more", rows.len() - SHOWN_ROWS));
    }
    out.push(format!("the full list: {}", log.display()));
    out.push(fix.to_string());
    out.join("\n")
}

/// Write `rows` to the full log `log` (its directory made); an error
/// names the file.
pub fn write_log(log: &Path, head: &str, rows: &[String]) -> Result<(), String> {
    if let Some(d) = log.parent() {
        std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
    }
    let text: String = std::iter::once(head.to_string())
        .chain(rows.iter().cloned())
        .map(|l| l + "\n")
        .collect();
    std::fs::write(log, text).map_err(|e| format!("{}: {e}", log.display()))
}
