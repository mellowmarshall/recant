//! The certificate cache (#160): the answers of each solver query that
//! [`crate::cert::prove`] runs, kept outside the repository under the
//! tools directory ([`crate::solver::tools_dir`]), in `cert-cache/`.
//!
//! - The key of a query is the SHA-256 of an entry's header (the checker
//!   version [`CHECKER_VERSION`], the solver pin [`crate::solver::pin`]:
//!   its version and binary SHA-256, and the time limit) and the exact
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
//! - The entry keeps the query, so [`audit`] (the declared audit run)
//!   runs every decided entry again, with no cache, and requires the same
//!   answers. The normal run does not recheck.

use crate::model::{Response, responses};
use crate::sha256;
use crate::solver::{self, Z3};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// The checker's version, in every key: bump it when what a kept answer
/// means changes (the entry's form, or how [`crate::cert::prove`] runs or
/// reads a query), so every older entry misses.
pub const CHECKER_VERSION: u32 = 1;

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
/// with the time limit `secs`, and the solver's time.
pub fn solve(z3: &Z3, query: &str, secs: u32) -> Result<(Vec<String>, f64), String> {
    let ans = z3.run_for(query, secs)?;
    let statuses = responses(&ans.stdout)?
        .into_iter()
        .map(|r| match r {
            Response::Status(s) => Ok(s),
            other => Err(format!("not a check-sat answer: {other:?}")),
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok((statuses, ans.secs))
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
        Cache::at(&solver::tools_dir().join("cert-cache"), &solver::pin())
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
            "; recant-smt cert cache: checker {CHECKER_VERSION}, z3 {}, limit ",
            self.pin
        )
    }

    /// The header of an entry run with the limit `secs`.
    fn header(&self, secs: u32) -> String {
        format!("{}{secs} s", self.header_start())
    }

    /// The key of `query` with the limit `secs`.
    pub fn key(&self, query: &str, secs: u32) -> String {
        sha256::hex(format!("{}\n{query}", self.header(secs)).as_bytes())
    }

    /// The file of the entry with `key`.
    pub fn path(&self, key: &str) -> PathBuf {
        self.dir.join(format!("{key}.smt2"))
    }

    /// The kept answers of `query` with the limit `secs`: only from an
    /// entry that is not corrupt and whose header and query are exactly
    /// these.
    pub fn lookup(&self, query: &str, secs: u32) -> Option<Vec<String>> {
        let text = std::fs::read_to_string(self.path(&self.key(query, secs))).ok()?;
        let e = read(&text)?;
        (e.header == self.header(secs) && e.query == query).then_some(e.answers)
    }

    /// Keep `answers` for `query` with the limit `secs`: written to a
    /// temporary file, then renamed over the entry.
    pub fn store(&self, query: &str, secs: u32, answers: &[String]) -> Result<(), String> {
        let key = self.key(query, secs);
        let err = |e: std::io::Error| format!("{}: {e}", self.dir.display());
        std::fs::create_dir_all(&self.dir).map_err(err)?;
        let n = TEMP.fetch_add(1, Ordering::Relaxed);
        let temp = self
            .dir
            .join(format!(".{key}.{}.{n}.tmp", std::process::id()));
        std::fs::write(&temp, entry_text(&self.header(secs), answers, query)).map_err(err)?;
        std::fs::rename(&temp, self.path(&key)).map_err(|e| {
            std::fs::remove_file(&temp).ok();
            err(e)
        })
    }

    /// The answers of `query` with the limit `secs`: the kept ones, or the
    /// solver's, then kept. A cache that cannot be written costs time, not
    /// answers. The time is 0 for kept answers.
    pub fn answers(&self, z3: &Z3, query: &str, secs: u32) -> Result<(Vec<String>, f64), String> {
        if let Some(a) = self.lookup(query, secs) {
            return Ok((a, 0.0));
        }
        let (a, t) = solve(z3, query, secs)?;
        self.store(query, secs, &a).ok();
        Ok((a, t))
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
/// run again from its kept query with no cache (the limit
/// [`solver::TIMEOUT_SECS`], so a slower machine does not fail it), must
/// get its kept answers again; `threads` entries at a time.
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
                s.spawn(move || {
                    let mut bad = Vec::new();
                    for (f, e) in part {
                        let (got, _) = solve(z3, &e.query, solver::TIMEOUT_SECS)?;
                        if got != e.answers {
                            bad.push(format!(
                                "{}: kept {:?}, now {got:?}",
                                f.display(),
                                e.answers
                            ));
                        }
                    }
                    Ok(bad)
                })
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
