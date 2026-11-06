//! The certificate cache (#160): the answers of each solver query that
//! [`crate::cert::prove`] runs, kept outside the repository under the
//! tools directory ([`crate::solver::tools_dir`]), in `cert-cache/`.
//!
//! - The key of a query is the SHA-256 of an entry's header (the checker
//!   version [`CHECKER_VERSION`], the solver pin [`crate::solver::pin`]:
//!   its version and binary SHA-256, and the resource limit, an rlimit)
//!   and the exact
//!   query text. An entry is used only when its header and its query text
//!   are exactly those asked for, so an answer is never given to another
//!   query, solver or limit.
//! - Every answer is kept, an undecided one (`unknown`, `timeout`) too: a
//!   query that did not decide within its limit is not run again, and
//!   stays undecided until its text, the pin, the limit or the checker
//!   version changes. An undecided answer is never a proof
//!   ([`crate::cert::prove`] reads the answers the same, kept or not).
//! - An entry is written to a temporary file and renamed, so tests that
//!   run at once never read half an entry. An entry ends with the SHA-256
//!   of the rest: one that does not match, or that holds anything but the
//!   four answers, is corrupt and ignored, and its query runs again.
//! - The cache is bounded ([`MAX_BYTES`], #170): the first
//!   [`Cache::standard`] of a process trims it to 3/4 of the bound when it
//!   is past it, removing the least recently used entries first (an entry
//!   used is touched). A removed entry costs a solver run, not an answer.
//!   The bound counts entries only, not a writer's temporary file, which
//!   lives for an instant before its rename.
//! - The entry keeps the query, so [`audit`] (the declared audit run)
//!   runs every decided entry again, with no cache, and requires the same
//!   answers. The normal run does not recheck.

use crate::cert_par;
use crate::model::{Response, responses};
use crate::sha256;
use crate::solver::{self, Z3};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// The checker's version, in every key: bump it when what a kept answer
/// means changes (the entry's form, or how [`crate::cert::prove`] runs or
/// reads a query), so every older entry misses.
pub const CHECKER_VERSION: u32 = 2;

/// The most bytes of entries the cache keeps ([`Cache::trim`]): room for
/// a few cold runs of the solver suite, which keeps about 1.2 GB of
/// entries (#218; at 1 GiB, every run after a cold one lost its oldest
/// entries and ran about 1,300 queries again).
pub const MAX_BYTES: u64 = 4 << 30;

/// The answers an entry may hold: the decided ones, then the undecided.
const ANSWERS: [&str; 4] = ["sat", "unsat", "unknown", "timeout"];

/// Is `a` an answer that decides nothing?
fn undecided(a: &str) -> bool {
    ANSWERS[2..].contains(&a)
}

/// A directory of kept answers, for one solver pin.
#[derive(Clone, Debug)]
pub struct Cache {
    dir: PathBuf,
    pin: String,
}

/// An entry, read back and checked.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    /// Its first line: the checker version, the pin and the limit.
    pub header: String,
    /// The `(check-sat)` answers.
    pub answers: Vec<String>,
    /// The query.
    pub query: String,
}

/// The `(check-sat)` answers of `query` from the solver itself (no cache),
/// with the resource limit `rlimit`, the solver's time and the most rlimit
/// one check spent.
pub fn solve(z3: &Z3, query: &str, rlimit: u64) -> Result<(Vec<String>, f64, u64), String> {
    let ans = z3.run_for(query, rlimit)?;
    let statuses = responses(&ans.stdout)?
        .into_iter()
        .map(|r| match r {
            Response::Status(s) => Ok(s),
            other => Err(format!("not a check-sat answer: {other:?}")),
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok((statuses, ans.secs, ans.rlimit))
}

/// The text of an entry: the header, the answers, the query, then the
/// SHA-256 of all of that.
fn entry_text(header: &str, answers: &[String], query: &str) -> String {
    let body = format!("{header}\n; answers: {}\n{query}\n", answers.join(", "));
    let sum = sha256::hex(body.as_bytes());
    format!("{body}; sha256 {sum}\n")
}

/// Read an entry's `text`; `None` when it is corrupt: its checksum does not
/// match, or it holds an answer that is not one of the four.
pub fn read(text: &str) -> Option<Entry> {
    let (body, last) = text.strip_suffix('\n')?.rsplit_once('\n')?;
    let body = format!("{body}\n");
    if last.strip_prefix("; sha256 ")? != sha256::hex(body.as_bytes()) {
        return None;
    }
    let (header, rest) = body.split_once('\n')?;
    let (line, query) = rest.split_once('\n')?;
    let answers: Vec<String> = line
        .strip_prefix("; answers: ")?
        .split(", ")
        .map(str::to_string)
        .collect();
    if !answers.iter().all(|a| ANSWERS.contains(&a.as_str())) {
        return None;
    }
    Some(Entry {
        header: header.to_string(),
        answers,
        query: query.strip_suffix('\n')?.to_string(),
    })
}

/// A count of the temporary files this process has written, for their
/// names.
static TEMP: AtomicU64 = AtomicU64::new(0);

impl Cache {
    /// The cache of the pinned solver: `cert-cache` under the tools
    /// directory.
    pub fn standard() -> Cache {
        static TRIM: std::sync::Once = std::sync::Once::new();
        let c = Cache::at(&solver::tools_dir().join("cert-cache"), &solver::pin());
        TRIM.call_once(|| _ = c.trim(MAX_BYTES));
        c
    }

    /// Keep at most `max` bytes of entries: when they are more, remove
    /// the least recently used (by modification time, which a use
    /// touches) until they are at most 3/4 of `max`. Gives the entries
    /// removed.
    pub fn trim(&self, max: u64) -> usize {
        let Ok(dir) = std::fs::read_dir(&self.dir) else {
            return 0;
        };
        let mut all: Vec<(std::time::SystemTime, u64, PathBuf)> = dir
            .filter_map(|e| {
                let e = e.ok()?;
                let m = e.metadata().ok()?;
                let smt2 = e.path().extension().is_some_and(|x| x == "smt2");
                smt2.then(|| Some((m.modified().ok()?, m.len(), e.path())))?
            })
            .collect();
        let mut total: u64 = all.iter().map(|(_, n, _)| n).sum();
        if total <= max {
            return 0;
        }
        all.sort();
        let mut removed = 0;
        for (_, n, path) in all {
            if total <= max / 4 * 3 {
                break;
            }
            if std::fs::remove_file(&path).is_ok() {
                total -= n;
                removed += 1;
            }
        }
        removed
    }

    /// The cache in `dir`, for the solver pinned as `pin`.
    pub fn at(dir: &Path, pin: &str) -> Cache {
        Cache {
            dir: dir.to_path_buf(),
            pin: pin.to_string(),
        }
    }

    /// Its directory.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The header of every entry of this checker and pin, up to the limit.
    fn header_start(&self) -> String {
        format!(
            "; recant-smt cert cache: checker {CHECKER_VERSION}, z3 {}, rlimit ",
            self.pin
        )
    }

    /// The header of an entry run with the resource limit `rlimit`.
    fn header(&self, rlimit: u64) -> String {
        format!("{}{rlimit}", self.header_start())
    }

    /// The key of `query` with the resource limit `rlimit`.
    pub fn key(&self, query: &str, rlimit: u64) -> String {
        sha256::hex(format!("{}\n{query}", self.header(rlimit)).as_bytes())
    }

    /// The file of the entry with `key`.
    pub fn path(&self, key: &str) -> PathBuf {
        self.dir.join(format!("{key}.smt2"))
    }

    /// The kept answers of `query` with the resource limit `rlimit`: only from an
    /// entry that is not corrupt and whose header and query are exactly
    /// these.
    pub fn lookup(&self, query: &str, rlimit: u64) -> Option<Vec<String>> {
        let path = self.path(&self.key(query, rlimit));
        let text = std::fs::read_to_string(&path).ok()?;
        let e = read(&text)?;
        let hit = e.header == self.header(rlimit) && e.query == query;
        if hit {
            // a use: the entry is the most recently used ([`Cache::trim`])
            let now = std::time::SystemTime::now();
            if let Ok(f) = std::fs::File::options().write(true).open(&path) {
                f.set_modified(now).ok();
            }
        }
        hit.then_some(e.answers)
    }

    /// Keep `answers` for `query` with the resource limit `rlimit`: written to a
    /// temporary file, then renamed over the entry.
    pub fn store(&self, query: &str, rlimit: u64, answers: &[String]) -> Result<(), String> {
        let key = self.key(query, rlimit);
        let err = |e: std::io::Error| format!("{}: {e}", self.dir.display());
        std::fs::create_dir_all(&self.dir).map_err(err)?;
        let n = TEMP.fetch_add(1, Ordering::Relaxed);
        let temp = self
            .dir
            .join(format!(".{key}.{}.{n}.tmp", std::process::id()));
        std::fs::write(&temp, entry_text(&self.header(rlimit), answers, query)).map_err(err)?;
        std::fs::rename(&temp, self.path(&key)).map_err(|e| {
            std::fs::remove_file(&temp).ok();
            err(e)
        })
    }

    /// The answers of `query` with the resource limit `rlimit`: the kept ones, or the
    /// solver's, then kept. A cache that cannot be written costs time, not
    /// answers. The time is 0 for kept answers. One thread of the process
    /// at a time runs the solver for a query in this cache
    /// ([`cert_par::one_at_a_time`]); a thread that waited for it reads
    /// the answers it kept.
    pub fn answers(
        &self,
        z3: &Z3,
        query: &str,
        rlimit: u64,
    ) -> Result<(Vec<String>, f64, u64), String> {
        if let Some(a) = self.lookup(query, rlimit) {
            return Ok((a, 0.0, 0));
        }
        let running = format!("{}\n{}", self.dir.display(), self.key(query, rlimit));
        cert_par::one_at_a_time(&running, || {
            if let Some(a) = self.lookup(query, rlimit) {
                return Ok((a, 0.0, 0));
            }
            let (a, t, r) = solve(z3, query, rlimit)?;
            self.store(query, rlimit, &a).ok();
            Ok((a, t, r))
        })
    }
}

/// What [`audit`] found.
#[derive(Clone, Debug, Default)]
pub struct Audit {
    /// The decided entries run again, each with the same answers.
    pub rerun: usize,
    /// The undecided entries, not run (they claim nothing).
    pub undecided: usize,
    /// The entries of another checker version or pin, not run (never used).
    pub stale: usize,
    /// The corrupt entries, not run (never used).
    pub corrupt: usize,
    /// The entries whose answers the solver does not give again.
    pub failed: Vec<String>,
}

/// The audit run: every decided entry of `cache` of this checker and pin,
/// run again from its kept query with no cache and its own rlimit (from its
/// header: the limit is deterministic, so any host gets the same answers),
/// must get its kept answers again; `threads` entries at a time.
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
        match read(&text) {
            None => out.corrupt += 1,
            Some(e) if !e.header.starts_with(&cache.header_start()) => out.stale += 1,
            Some(e) if e.answers.iter().any(|a| undecided(a)) => out.undecided += 1,
            Some(e) => todo.push((f, e)),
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
                        let rlimit = e.header.rsplit(' ').next().and_then(|n| n.parse().ok());
                        let rlimit = rlimit.ok_or_else(|| format!("{}: no rlimit", f.display()))?;
                        let (got, _, _) = solve(z3, &e.query, rlimit)?;
                        if got != e.answers {
                            bad.push(format!(
                                "{}: kept {:?}, now {got:?}",
                                f.display(),
                                e.answers
                            ));
                        }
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
