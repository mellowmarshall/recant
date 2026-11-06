//! The audit run of the cert cache ([`crate::cert_cache`]): every decided
//! entry of this checker and pin, and every entry that prints values (a
//! model, whatever its answers), run again from its kept query with no
//! cache and its own rlimit (from its header: the limit is deterministic,
//! so any host gets the same output), must give its kept output again,
//! whole: its answers and every value it printed.

use crate::cert_cache::{CHECKER_VERSION, Cache};
use crate::cert_cache_entry::{self as entry, Entry, statuses, undecided};
use crate::solver::Z3;
use std::path::PathBuf;

/// What [`audit`] found.
#[derive(Clone, Debug, Default)]
pub struct Audit {
    /// The entries run again (decided ones and models), each with the
    /// same output.
    pub rerun: usize,
    /// Of those, the entries that print values (`(get-value)`).
    pub models: usize,
    /// The undecided entries, not run (they claim nothing).
    pub undecided: usize,
    /// The entries of another checker version or pin, not run (never used).
    pub stale: usize,
    /// The corrupt entries, not run (never used).
    pub corrupt: usize,
    /// The entries whose output the solver does not give again.
    pub failed: Vec<String>,
}

/// Run `e` (from the file `f`) again: an error when its output differs.
fn rerun(z3: &Z3, f: &std::path::Path, e: &Entry) -> Result<Option<String>, String> {
    let rlimit = e
        .rlimit()
        .ok_or_else(|| format!("{}: no rlimit", f.display()))?;
    let got = z3.run_for(&e.query, rlimit)?.stdout;
    Ok((got != e.output).then(|| format!("{}: kept {:?}, now {got:?}", f.display(), e.output)))
}

/// The audit run of `cache`, `threads` entries at a time.
pub fn audit(z3: &Z3, cache: &Cache, threads: usize) -> Result<Audit, String> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(cache.dir())
        .map_err(|e| format!("{}: {e}", cache.dir().display()))?
        .filter_map(|e| Some(e.ok()?.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "smt2"))
        .collect();
    files.sort();
    let mut out = Audit::default();
    let mut todo = Vec::new();
    for f in files {
        let text = std::fs::read_to_string(&f).map_err(|e| format!("{}: {e}", f.display()))?;
        match entry::read(&text) {
            None if entry::older(&text, CHECKER_VERSION) => out.stale += 1,
            None => out.corrupt += 1,
            Some(e) if !e.header.starts_with(&cache.header_start()) => out.stale += 1,
            Some(e) => match statuses(&e.output) {
                Ok(a) if a.iter().any(|a| undecided(a)) => out.undecided += 1,
                Ok(_) => todo.push((f, e)),
                Err(_) => {
                    out.models += 1;
                    todo.push((f, e));
                }
            },
        }
    }
    let chunk = todo.len().div_ceil(threads.max(1)).max(1);
    let results: Vec<Result<Vec<String>, String>> = std::thread::scope(|s| {
        let hands: Vec<_> = todo
            .chunks(chunk)
            .map(|part| {
                s.spawn(recant_meter::carry(move || {
                    let mut bad = Vec::new();
                    for (f, e) in part {
                        bad.extend(rerun(z3, f, e)?);
                    }
                    Ok(bad)
                }))
            })
            .collect();
        hands
            .into_iter()
            .map(|h| {
                h.join()
                    .unwrap_or_else(|_| Err("an audit thread panicked".into()))
            })
            .collect()
    });
    for r in results {
        out.failed.extend(r?);
    }
    out.rerun = todo.len() - out.failed.len();
    Ok(out)
}
