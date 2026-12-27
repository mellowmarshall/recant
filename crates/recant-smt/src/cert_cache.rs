//! The certificate cache (#160): the whole output of each solver run
//! that goes through it (the `(check-sat)` answers of
//! [`crate::cert::prove`], and the values a run prints for
//! `(get-value)`: counterexamples, and the tests' model queries, #223),
//! kept outside the repository under the tools directory
//! ([`crate::solver::tools_dir`]), in `cert-cache/`.
//!
//! **Why a kept output is the run's output.** The solver is a
//! deterministic function of the query text, its binary and its flags:
//! one thread, its fixed default seed, and its work bounded by the
//! resource limit (Z3's `rlimit=`, counted in its own steps), not by time
//! or load. So a run of the same text, on the same binary, at the same
//! limit prints the same output on every host, a model as much as an
//! answer. Three things keep that true, and each is in the key: the pin
//! ([`crate::solver::pin`]: the version and the binary's SHA-256, checked
//! before any run, [`Z3::from_env`]); the rlimit the run was made at (the
//! wall-clock limit is a hang guard only: its expiry is an error, never
//! kept); and the exact query text. What else shapes a run (the solver's
//! other flags, the entry's form) is the checker version
//! [`CHECKER_VERSION`], also in the key. No query runs without an rlimit:
//! [`Z3::run_for`] is the solver's only entry, and it takes one.
//!
//! - The key of a query is the SHA-256 of an entry's header (the checker
//!   version, the pin and the rlimit) and the exact query text. An entry
//!   is used only when its header and its query text are exactly those
//!   asked for, so an output is never given to another query, solver or
//!   limit.
//! - Every output of a run that ends well is kept, an undecided one
//!   (`unknown`) too: a query that did not decide within its rlimit is not
//!   run again, and stays undecided until its text, the pin, the limit or
//!   the checker version changes. An undecided answer is never a proof
//!   ([`crate::cert::prove`] reads the answers the same, kept or not). A
//!   run that fails (an error, a model that is not available, a non-zero
//!   exit, the hang guard's `timeout`) is never kept ([`Z3::run_for`]
//!   gives an error for each).
//! - An entry is written to a temporary file and renamed, so tests that
//!   run at once never read half an entry. An entry ends with the SHA-256
//!   of the rest: one that does not match, or that holds an answer that is
//!   not one of the four, is corrupt and ignored, and its query runs again
//!   ([`crate::cert_cache_entry`]).
//! - The cache is bounded ([`MAX_BYTES`], #170): the first
//!   [`Cache::store`] of a process trims it to 3/4 of the bound when it
//!   is past it, removing the least recently used entries first (an entry
//!   used is touched). A removed entry costs a solver run, not an output.
//!   The bound counts entries only, not a writer's temporary file, which
//!   lives for an instant before its rename.
//! - The entry keeps the query, so the declared audit run
//!   ([`crate::cert_cache_audit`]) runs every decided entry and every
//!   model again, with no cache and its own rlimit, and requires the same
//!   whole output. The
//!   normal run does not recheck.

use crate::cert_cache_entry::{self as entry, statuses};
use crate::cert_par;
use crate::sha256;
use crate::solver::{self, Answer, Z3};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// The checker's version, in every key: bump it when what a kept output
/// means changes (the entry's form, or how a query is run or read: the
/// solver's flags, [`crate::cert::prove`]), so every older entry misses.
/// 3: an entry keeps the run's whole output, not its answers alone (#223).
pub const CHECKER_VERSION: u32 = 3;

/// The most bytes of entries the cache keeps ([`Cache::trim`]): room for
/// multiple branches of the Tier 3 solver suite (#557, #887; multi-branch CI
/// hosts exceed 8 GiB with >40k entries, so 16 GiB trims to 3/4 = 12 GiB and
/// stops active CI branches from evicting warm entries into cold Z3 runs).
pub const MAX_BYTES: u64 = 16 << 30;

/// A directory of kept outputs, for one solver pin.
#[derive(Clone, Debug)]
pub struct Cache {
    dir: PathBuf,
    pin: String,
    live: bool,
}

/// The `(check-sat)` answers of `query` from the solver itself (no cache),
/// with the resource limit `rlimit`, the solver's time and the most rlimit
/// one check spent.
pub fn solve(z3: &Z3, query: &str, rlimit: u64) -> Result<(Vec<String>, f64, u64), String> {
    let ans = z3.run_for(query, rlimit)?;
    Ok((statuses(&ans.stdout)?, ans.secs, ans.rlimit))
}

/// A kept output: no solver time, no rlimit spent.
fn kept(stdout: String) -> Answer {
    Answer {
        stdout,
        secs: 0.0,
        rlimit: 0,
    }
}

fn write_entry_file(path: &Path, header: &str, output: &str, query: &str) -> std::io::Result<()> {
    use std::io::{BufWriter, Write};
    let file = std::fs::File::create(path)?;
    let mut writer = BufWriter::with_capacity(64 * 1024, file);
    entry::write_to(&mut writer, header, output, query)?;
    writer.flush()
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

    /// Always ask the solver directly, without consulting or populating the disk cache.
    pub fn live() -> Cache {
        Cache {
            live: true,
            ..Self::standard()
        }
    }

    /// Keep at most `max` bytes of entries: when they are more, remove
    /// the least recently used (by modification time, refreshed on uses
    /// older than 60 s) until they are at most 3/4 of `max`. Gives the
    /// entries removed.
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
            live: false,
        }
    }

    /// Its directory.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The header of every entry of this checker and pin, up to the limit.
    pub fn header_start(&self) -> String {
        format!(
            "{}{CHECKER_VERSION}, z3 {}, rlimit ",
            entry::HEADER_START,
            self.pin
        )
    }

    /// The header of an entry run with the resource limit `rlimit`.
    fn header(&self, rlimit: u64) -> String {
        format!("{}{rlimit}", self.header_start())
    }

    /// The key of `query` with the resource limit `rlimit`.
    pub fn key(&self, query: &str, rlimit: u64) -> String {
        let mut h = sha256::Hasher::new();
        h.update(self.header(rlimit).as_bytes());
        h.update(b"\n");
        h.update(query.as_bytes());
        h.finish_hex()
    }

    /// The file of the entry with `key`.
    pub fn path(&self, key: &str) -> PathBuf {
        self.dir.join(format!("{key}.smt2"))
    }

    /// The kept output of `query` with the resource limit `rlimit`: only
    /// from an entry that is not corrupt and whose header and query are
    /// exactly these.
    pub fn lookup(&self, query: &str, rlimit: u64) -> Option<String> {
        let key = self.key(query, rlimit);
        self.lookup_key(&key, query, rlimit)
    }

    fn lookup_key(&self, key: &str, query: &str, rlimit: u64) -> Option<String> {
        use std::io::Read;
        let header = self.header(rlimit);
        let path = self.path(key);
        let mut file = std::fs::File::open(&path).ok()?;
        let meta = file.metadata().ok();
        let cap = meta
            .as_ref()
            .map_or(0, |m| m.len().saturating_add(1) as usize);
        let mut bytes = Vec::with_capacity(cap);
        file.read_to_end(&mut bytes).ok()?;
        let output = entry::read_matching_bytes(&bytes, &header, query)?;
        // Refresh mtime for LRU trimming ([`Cache::trim`]) when older than 60 s
        // so repeated hits within one run skip redundant metadata writes.
        let now = std::time::SystemTime::now();
        let stale_mtime = meta
            .and_then(|m| m.modified().ok())
            .and_then(|m| now.duration_since(m).ok())
            .is_none_or(|age| age >= std::time::Duration::from_secs(60));
        if stale_mtime && let Ok(f) = std::fs::File::options().write(true).open(&path) {
            f.set_modified(now).ok();
        }
        Some(output)
    }

    /// Keep `output`, the whole output of a run of `query` with the
    /// resource limit `rlimit`: written to a temporary file, then renamed
    /// over the entry.
    pub fn store(&self, query: &str, rlimit: u64, output: &str) -> Result<(), String> {
        let key = self.key(query, rlimit);
        self.store_key(&key, query, rlimit, output)
    }

    fn store_key(&self, key: &str, query: &str, rlimit: u64, output: &str) -> Result<(), String> {
        // the first store of a process trims the cache to its bound, throttled
        // across processes via a sibling stamp file outside `self.dir` so
        // concurrent subprocesses do not each stat 40k+ entries
        static TRIM: std::sync::Once = std::sync::Once::new();
        TRIM.call_once(|| {
            let stamp = self.dir.parent().map(|p| {
                let name = self
                    .dir
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("cert-cache");
                p.join(format!(".{name}.trim-stamp"))
            });
            let recent = stamp
                .as_deref()
                .and_then(|p| std::fs::metadata(p).ok())
                .and_then(|m| m.modified().ok())
                .and_then(|m| std::time::SystemTime::now().duration_since(m).ok())
                .is_some_and(|age| age < std::time::Duration::from_secs(600));
            if self.dir.exists() && !recent {
                _ = self.trim(MAX_BYTES);
                if let Some(p) = stamp {
                    _ = std::fs::write(p, b"");
                }
            }
        });
        let err = |e: std::io::Error| format!("{}: {e}", self.dir.display());
        std::fs::create_dir_all(&self.dir).map_err(err)?;
        let n = TEMP.fetch_add(1, Ordering::Relaxed);
        let temp = self
            .dir
            .join(format!(".{key}.{}.{n}.tmp", std::process::id()));
        let header = self.header(rlimit);
        if let Err(e) = write_entry_file(&temp, &header, output, query) {
            std::fs::remove_file(&temp).ok();
            return Err(err(e));
        }
        std::fs::rename(&temp, self.path(key)).map_err(|e| {
            std::fs::remove_file(&temp).ok();
            err(e)
        })
    }

    /// The whole output of `query` run with the resource limit `rlimit`:
    /// the kept one, or the solver's, then kept (the rlimit it ran at is
    /// the one it is kept under). A cache that cannot be written costs
    /// time, not output. The time and the rlimit spent are 0 for a kept
    /// output. One thread of the process at a time runs the solver for a
    /// query in this cache ([`cert_par::one_at_a_time`]); a thread that
    /// waited for it reads the output it kept. A replay handle
    /// (`Z3::replay`) answers from the certificates lock and never reads
    /// the cache (a recording replay, `Z3::replay_recording`, also writes
    /// the row it read); a handle that records writes the query's row
    /// (`crate::cert_lock_record`), and in the verify run asks the solver
    /// again, with no kept output.
    pub fn output(&self, z3: &Z3, query: &str, rlimit: u64) -> Result<Answer, String> {
        if let Some(lock) = z3.replaying() {
            let out = lock.output(query, rlimit)?;
            if let Some(rec) = z3.recorder() {
                rec.asked(query, rlimit, &out);
            }
            return Ok(kept(out));
        }
        let ans = self.solved(z3, query, rlimit)?;
        if let Some(rec) = z3.recorder() {
            rec.asked(query, rlimit, &ans.stdout);
        }
        Ok(ans)
    }

    /// [`Cache::output`] from the cache or the solver.
    fn solved(&self, z3: &Z3, query: &str, rlimit: u64) -> Result<Answer, String> {
        if self.live {
            return z3.run_for(query, rlimit);
        }
        let fresh = z3.recorder().is_some_and(|r| r.fresh());
        let key = self.key(query, rlimit);
        let look = || {
            if fresh {
                return None;
            }
            self.lookup_key(&key, query, rlimit)
        };
        if let Some(o) = look() {
            return Ok(kept(o));
        }
        let running = format!("{}\n{key}", self.dir.display());
        cert_par::one_at_a_time(&running, || {
            if let Some(o) = look() {
                return Ok(kept(o));
            }
            let ans = z3.run_for(query, rlimit)?;
            self.store_key(&key, query, rlimit, &ans.stdout).ok();
            Ok(ans)
        })
    }

    /// The `(check-sat)` answers of `query` with the resource limit
    /// `rlimit` ([`Cache::output`]), the solver's time and the most rlimit
    /// one check spent (0 for kept answers).
    pub fn answers(
        &self,
        z3: &Z3,
        query: &str,
        rlimit: u64,
    ) -> Result<(Vec<String>, f64, u64), String> {
        let ans = self.output(z3, query, rlimit)?;
        Ok((statuses(&ans.stdout)?, ans.secs, ans.rlimit))
    }
}

#[cfg(test)]
mod tests {
    use super::Cache;
    use crate::cert_cache_entry as entry;

    #[test]
    fn store_key_streams_identical_bytes_and_rejects_one_byte_flip() {
        let dir = std::env::temp_dir().join(format!("recant-cache-st-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let c = Cache::at(&dir, "5.3.3 fcd0");
        let query = "(set-logic QF_BV)\n(declare-const x (_ BitVec 8))\n(check-sat)\n";
        let output = "sat\n";
        let rlimit = 100;
        let key = c.key(query, rlimit);
        c.store_key(&key, query, rlimit, output).expect("stored");

        let path = c.path(&key);
        let on_disk = std::fs::read(&path).expect("read entry");
        let expected = entry::text(&c.header(rlimit), output, query);
        assert_eq!(on_disk, expected.as_bytes());
        assert_eq!(c.lookup_key(&key, query, rlimit).as_deref(), Some(output));
        assert_eq!(c.lookup(query, rlimit).as_deref(), Some(output));

        let mut flipped = on_disk.clone();
        let last = flipped.len() - 2;
        flipped[last] = match flipped[last] {
            b'0' => b'1',
            _ => b'0',
        };
        std::fs::write(&path, &flipped).expect("write corrupt");
        assert_eq!(c.lookup_key(&key, query, rlimit), None);
        assert_eq!(c.lookup(query, rlimit), None);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
