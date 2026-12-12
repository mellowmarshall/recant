//! The solver: the pinned Z3 release binary, driven with SMT-LIB2 on its
//! standard input. The release is pinned in `scripts/smt/z3.pin`, the one
//! source of the version and of the SHA-256 of the zip and of the unpacked
//! binary (`scripts/smt/setup.sh` downloads and checks it); the binary
//! lives under `RECANT_TOOLS` (default in `config/tools-dir`), outside the
//! repository, at `z3-<version>/bin/z3`. [`Z3::from_env`] checks the
//! binary's SHA-256 and its `--version` line against the pin, so every
//! answer comes from the pinned solver.
//!
//! Every query runs under `nice -n 19` with Z3's deterministic resource
//! limit (`rlimit=`, #170): [`ATTEMPT_RLIMIT`] for a certificate's one
//! attempt in each form, or [`LONG_RLIMIT`] for the few claims a test
//! declares long, the audit run, counterexamples and the tests' model
//! queries. A query that spends
//! its rlimit is `unknown`, the same on every host and at every load. A
//! wall-clock limit ([`HANG_SECS`], `-T:`) only guards against a hang: its
//! expiry is an error, never an answer. And at most [`MEMORY_MB`] MB
//! (`-memory:`). Z3 reports the rlimit each check spent
//! (`(get-info :rlimit)` after each `(check-sat)`): [`Answer::rlimit`].

use std::fs::{File, OpenOptions, TryLockError};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

use crate::cert_lock::Replay;
use crate::cert_lock_record::Recorder;
use crate::cert_par;

/// The pin file: `version`, `glibc`, `sha256` and `binary_sha256` lines.
const PIN: &str = include_str!("../../../scripts/smt/z3.pin");

/// The default tools directory, from `config/tools-dir` (the one source
/// the setup scripts read too).
const DEFAULT_TOOLS: &str = include_str!("../../../config/tools-dir");

/// The resource limit of a certificate's one attempt in each form (its
/// abstract form, `crate::smtlib::abstract_products`, and its exact form):
/// a query that spends it is undecided at once, with no longer retry
/// (fail-fast, `crate::cert::prove`; #160). Chosen from measured use
/// (crate README, The solver).
pub const ATTEMPT_RLIMIT: u64 = 100_000_000;

/// The resource limit of the claims a test declares long
/// (`tests/certs/support.rs`, `LONG`), the audit run's reruns, the
/// counterexamples and the tests' model queries (`solved` there).
pub const LONG_RLIMIT: u64 = 2_000_000_000;

/// The wall-clock hang guard of one query, in seconds (Z3 `-T:`): far past
/// any rlimit on any host; its expiry is an error, not an undecided answer.
pub const HANG_SECS: u32 = 1800;

/// The memory limit of one query, in MB (Z3 `-memory:`).
pub const MEMORY_MB: u32 = 1024;

/// Maximum concurrent live Z3 child processes host-wide: caps worst-case
/// cold-cache RSS (`6 * 1024 MB = 6 GB`) well inside WSL's 12 GB CI worker
/// budget across all concurrent test binaries and `recant` subprocesses, while
/// letting Rust test threads saturate all CPU cores on warm cache hits and
/// query building.
const MAX_LIVE_Z3: usize = 6;

/// Host-wide file-lock concurrency gate for live Z3 child processes (same
/// `flock`-per-slot idiom as `recant-spice`'s `ngspice_pool`). Each slot is a
/// file under `tools_dir()/z3-slots`; holding an exclusive lock on one slot
/// reserves a live Z3 permit across all threads and processes on the host and
/// releases automatically on drop, panic, or process exit. Releases inside the
/// same process wake waiters immediately via `Condvar`; releases in another
/// process are observed on a 20 ms poll in unspecified waiter order. If the
/// slot directory is read-only or unavailable, falls back to an in-process
/// permit counter so read-only `RECANT_TOOLS` mounts keep working. Holds
/// permits only, no work or answer, so it charges no `recant_meter` account.
struct SolverGate {
    dir: PathBuf,
    limit: usize,
    state: Mutex<(u64, usize)>, // (release sequence, local-fallback active count)
    ready: Condvar,
}

impl SolverGate {
    fn new(dir: PathBuf, limit: usize) -> Self {
        Self {
            dir,
            limit: limit.max(1),
            state: Mutex::new((0, 0)),
            ready: Condvar::new(),
        }
    }

    fn acquire(&self) -> GatePermit<'_> {
        if std::fs::create_dir_all(&self.dir).is_err() {
            return self.acquire_local();
        }
        loop {
            let seen = self.state.lock().unwrap_or_else(PoisonError::into_inner).0;
            for i in 0..self.limit {
                let path = self.dir.join(format!("slot-{i}"));
                let Ok(file) = OpenOptions::new()
                    .read(true)
                    .write(true)
                    .create(true)
                    .truncate(false)
                    .open(&path)
                else {
                    return self.acquire_local();
                };
                match file.try_lock() {
                    Ok(()) => {
                        return GatePermit {
                            gate: self,
                            file: Some(file),
                            local: false,
                        };
                    }
                    Err(TryLockError::WouldBlock) => continue,
                    Err(TryLockError::Error(_)) => return self.acquire_local(),
                }
            }
            let guard = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            if guard.0 == seen {
                let _ = self
                    .ready
                    .wait_timeout(guard, Duration::from_millis(20))
                    .unwrap_or_else(PoisonError::into_inner);
            }
        }
    }

    fn acquire_local(&self) -> GatePermit<'_> {
        let mut guard = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        while guard.1 >= self.limit {
            guard = self
                .ready
                .wait(guard)
                .unwrap_or_else(PoisonError::into_inner);
        }
        guard.1 += 1;
        GatePermit {
            gate: self,
            file: None,
            local: true,
        }
    }
}

struct GatePermit<'a> {
    gate: &'a SolverGate,
    file: Option<File>,
    local: bool,
}

impl Drop for GatePermit<'_> {
    fn drop(&mut self) {
        // Release the OS file lock before waking waiters so the next thread
        // acquires the slot immediately without spinning.
        drop(self.file.take());
        let mut guard = self
            .gate
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if self.local {
            guard.1 = guard.1.saturating_sub(1);
        }
        guard.0 = guard.0.wrapping_add(1);
        self.gate.ready.notify_one();
    }
}

static SOLVER_GATE: recant_meter::Once<SolverGate> = recant_meter::Once::new();

fn solver_gate() -> &'static SolverGate {
    SOLVER_GATE.get_or_init(|| {
        SolverGate::new(
            tools_dir().join("z3-slots"),
            cert_par::helpers().min(MAX_LIVE_Z3),
        )
    })
}

/// The value of the pin file's line `key`.
fn pinned(key: &str) -> &'static str {
    PIN.lines()
        .filter_map(|l| l.strip_prefix(key)?.strip_prefix(' '))
        .map(str::trim)
        .next()
        .unwrap_or_else(|| panic!("scripts/smt/z3.pin has a `{key}` line"))
}

/// The pinned Z3 version.
pub fn version() -> &'static str {
    pinned("version")
}

/// The pin of the solver whose answers are kept: its version and the
/// SHA-256 of its binary (`crate::cert_cache` keys each answer by it).
pub fn pin() -> String {
    format!("{} {}", version(), binary_sha256())
}

#[doc = "The SHA-256 of the pinned Z3 executable."]
pub fn binary_sha256() -> &'static str {
    pinned("binary_sha256")
}

/// The tools directory: `RECANT_TOOLS`, or the default in
/// `config/tools-dir`.
pub fn tools_dir() -> PathBuf {
    std::env::var_os("RECANT_TOOLS")
        .map_or_else(|| PathBuf::from(DEFAULT_TOOLS.trim()), PathBuf::from)
}

#[doc = "The expected path of the pinned Z3 executable."]
pub fn binary_path() -> PathBuf {
    tools_dir().join(format!("z3-{}", version())).join("bin/z3")
}

/// What the solver printed for one query.
#[derive(Clone, Debug)]
pub struct Answer {
    /// Its standard output.
    pub stdout: String,
    /// The wall-clock time of the run, in seconds.
    pub secs: f64,
    /// The most rlimit any one check spent (Z3's `:rlimit`).
    pub rlimit: u64,
}

/// A solver handle: the pinned Z3 binary, checked ([`Z3::from_env`]); or
/// a replay of the certificates lock ([`Z3::replay`], `crate::cert_lock`),
/// which has no binary, so it runs no solver: every answer is the lock's,
/// and a query with no row is an error. A handle that records
/// ([`Z3::recording`]) writes every query it asks and every certificate
/// it decides to the record run of the lock. The third form, a replay that
/// records ([`Z3::replay_recording`], #562), is the lock's reproduction
/// with no solver: the answers are the lock's, every other part of each
/// row is made again from the source.
#[derive(Clone, Debug)]
pub struct Z3 {
    bin: Option<PathBuf>,
    lock: Option<Arc<Replay>>,
    record: Option<Arc<Recorder>>,
}

#[doc = "Check the binary's pinned SHA-256 and return its reported version line."]
pub fn verified_version(bin: &Path) -> Result<String, String> {
    if !bin.is_file() {
        return Err(format!(
            "{} is missing (run scripts/smt/setup.sh)",
            bin.display()
        ));
    }
    let io_err = |e| format!("{}: {e}", bin.display());
    let mut file = File::open(bin).map_err(io_err)?;
    let mut hasher = crate::sha256::Hasher::new();
    let mut buf = vec![0u8; 128 * 1024];
    loop {
        let n = file.read(&mut buf).map_err(io_err)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let sum = hasher.finish_hex();
    if sum != binary_sha256() {
        return Err(format!(
            "{} has SHA-256 {sum}, not the pinned {} (run scripts/smt/setup.sh)",
            bin.display(),
            binary_sha256()
        ));
    }
    let out = Command::new(bin)
        .arg("--version")
        .output()
        .map_err(io_err)?;
    let line = String::from_utf8_lossy(&out.stdout);
    let want = format!("Z3 version {} ", version());
    match out.status.success() && line.starts_with(&want) {
        true => Ok(line.trim().to_owned()),
        false => Err(format!(
            "{} says `{}`, not `{want}`",
            bin.display(),
            line.trim()
        )),
    }
}

impl Z3 {
    /// The pinned binary under `RECANT_TOOLS` (default in
    /// `config/tools-dir`), checked once per process; an error if it is
    /// missing or not the pinned one.
    pub fn from_env() -> Result<Z3, String> {
        static CHECKED: recant_meter::Once<Result<Z3, String>> = recant_meter::Once::new();
        CHECKED
            .get_or_init(|| {
                let bin = binary_path();
                verified_version(&bin).map(|_| Z3 {
                    bin: Some(bin),
                    lock: None,
                    record: None,
                })
            })
            .clone()
    }

    /// The replay handle of the certificates lock `lock`: it answers
    /// every query from the lock's rows, and runs no solver. Only test
    /// support and the lock tool make one (a Tier 1 test reads the sources
    /// for it): the product never takes an answer from the lock.
    pub fn replay(lock: Arc<Replay>) -> Z3 {
        Z3 {
            bin: None,
            lock: Some(lock),
            record: None,
        }
    }

    /// This handle, recording every query and certificate to `rec` (the
    /// record run of the lock); a replay handle does not record (its
    /// recording form is [`Z3::replay_recording`]).
    pub fn recording(self, rec: Arc<Recorder>) -> Z3 {
        Z3 {
            record: self.bin.is_some().then_some(rec),
            ..self
        }
    }

    /// The replay handle of `lock` that also records every query and
    /// certificate to `rec`: the reproduction of the lock with no solver,
    /// in Tier 2 (#562, #564; test support's `reproduce`). It has no
    /// binary, so it runs
    /// no solver, and a query with no row is an error, as in
    /// [`Z3::replay`]. Only test support and the lock tool make one (the
    /// same Tier 1 source scan).
    pub fn replay_recording(lock: Arc<Replay>, rec: Arc<Recorder>) -> Z3 {
        Z3 {
            bin: None,
            lock: Some(lock),
            record: Some(rec),
        }
    }

    /// The lock this handle replays, if it is a replay handle.
    pub(crate) fn replaying(&self) -> Option<&Replay> {
        self.lock.as_deref()
    }

    /// The recorder this handle writes to, if it records.
    pub(crate) fn recorder(&self) -> Option<&Recorder> {
        self.record.as_deref()
    }

    /// Run `script` with the resource limit `rlimit` (the only way the
    /// crate runs the solver: every run has an rlimit, so a run is the same
    /// on every host, `crate::cert_cache`); an error when Z3 reports one,
    /// reaches the hang guard or does not exit cleanly, and on a replay
    /// handle, which has no solver.
    pub fn run_for(&self, script: &str, rlimit: u64) -> Result<Answer, String> {
        let Some(bin) = &self.bin else {
            return Err(format!(
                "a replay of {} runs no solver",
                crate::cert_lock::PATH
            ));
        };
        let _permit = solver_gate().acquire();
        let start = Instant::now();
        let mut child = Command::new("nice")
            .args(["-n", "19"])
            .arg(bin)
            .args(["-smt2", "-in"])
            .arg(format!("rlimit={rlimit}"))
            .arg(format!("-T:{HANG_SECS}"))
            .arg(format!("-memory:{MEMORY_MB}"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("{}: {e}", bin.display()))?;
        let mut stdin = child.stdin.take().ok_or("no stdin")?;
        // the rlimit each check spent, after its answer
        let query = script.replace("(check-sat)\n", "(check-sat)\n(get-info :rlimit)\n");
        // write from a thread, so a solver that answers before it has read
        // the whole query never blocks on a full output pipe
        let writer = std::thread::spawn(recant_meter::carry(move || {
            stdin.write_all(query.as_bytes())
        }));
        let out = child
            .wait_with_output()
            .map_err(|e| format!("waiting for z3: {e}"))?;
        let written = writer.join().map_err(|_| "the writer thread panicked")?;
        let raw = String::from_utf8_lossy(&out.stdout);
        let mut spent = 0;
        let mut stdout = String::with_capacity(raw.len());
        for l in raw.lines() {
            match l
                .trim()
                .strip_prefix("(:rlimit ")
                .and_then(|r| r.strip_suffix(')'))
            {
                Some(n) => spent = spent.max(n.trim().parse().unwrap_or(0)),
                None => {
                    stdout.push_str(l);
                    stdout.push('\n');
                }
            }
        }
        let stderr = String::from_utf8_lossy(&out.stderr);
        if !out.status.success() || stdout.contains("(error") || !stderr.trim().is_empty() {
            return Err(format!("z3 fails ({}):\n{stdout}{stderr}", out.status));
        }
        // the hang guard: an error, never an answer
        if stdout.split_whitespace().any(|w| w == "timeout") {
            return Err(format!("z3 reached the hang guard of {HANG_SECS} s"));
        }
        written.map_err(|e| format!("writing the query: {e}"))?;
        Ok(Answer {
            stdout,
            secs: start.elapsed().as_secs_f64(),
            rlimit: spent,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::Z3;
    use std::os::unix::fs::PermissionsExt;

    /// A stand-in solver: a script that reads the query and prints `out`,
    /// then exits with `code` (not the pinned binary: only `run_for`'s
    /// reading of a run is tested here).
    fn fake(name: &str, out: &str, code: i32) -> Z3 {
        let dir = std::env::temp_dir().join(format!("recant-fake-z3-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("a temporary dir");
        let bin = dir.join(name);
        let script = format!("#!/bin/sh\ncat > /dev/null\nprintf '{out}'\nexit {code}\n");
        std::fs::write(&bin, script).expect("the script");
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).expect("mode");
        Z3 {
            bin: Some(bin),
            lock: None,
            record: None,
        }
    }

    /// A run that does not end well is an error, so no cache keeps it
    /// (#223): a non-zero exit after a well-formed answer (a solver killed
    /// after it printed `sat`), and the hang guard's `timeout` with exit 0.
    #[test]
    fn a_run_that_does_not_end_well_is_an_error() {
        let killed = fake("killed", "sat\\n", 137).run_for("(check-sat)\n", 10);
        assert!(killed.is_err(), "{killed:?}");
        let guard = fake("guard", "timeout\\n", 0).run_for("(check-sat)\n", 10);
        assert!(guard.is_err(), "{guard:?}");
        let fine = fake(
            "fine",
            "sat\\n(:rlimit 120)\\nunsat\\n(:rlimit 450)\\n((x #x04))\\n",
            0,
        )
        .run_for("(check-sat)\n", 10)
        .expect("a clean run");
        assert_eq!(fine.stdout, "sat\nunsat\n((x #x04))\n");
        assert_eq!(fine.rlimit, 450);
        let dir = std::env::temp_dir().join(format!("recant-fake-z3-{}", std::process::id()));
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn verified_version_checks_missing_mismatch_and_pinned_binary() {
        let dir = std::env::temp_dir().join(format!("recant-verify-z3-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("a temporary dir");

        let missing = dir.join("missing-z3");
        let missing_err = super::verified_version(&missing).expect_err("missing binary fails");
        assert!(missing_err.contains("is missing"), "{missing_err}");

        let fake_bin = dir.join("fake-z3");
        let payload = b"#!/bin/sh\necho Z3 version 5.3.3 fake\n";
        std::fs::write(&fake_bin, payload).expect("write fake binary");
        let mismatch_err = super::verified_version(&fake_bin).expect_err("mismatch binary fails");
        assert!(
            mismatch_err.contains(&crate::sha256::hex(payload)),
            "{mismatch_err}"
        );
        assert!(
            mismatch_err.contains(super::binary_sha256()),
            "{mismatch_err}"
        );

        let _ = std::fs::remove_dir_all(&dir);

        let live = super::binary_path();
        if live.is_file() {
            let line = super::verified_version(&live).expect("pinned Z3 binary verifies");
            let want = format!("Z3 version {} ", super::version());
            assert!(line.starts_with(&want), "{line}");
        }
    }

    #[test]
    fn solver_gate_caps_concurrency_and_releases_on_drop() {
        use super::SolverGate;
        use std::sync::atomic::{AtomicUsize, Ordering};
        let dir = std::env::temp_dir().join(format!("recant-z3-slots-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        // Two independent SolverGate instances on the same slot directory
        // verify both intra-process and cross-process flock enforcement.
        let gate_a = SolverGate::new(dir.clone(), 2);
        let gate_b = SolverGate::new(dir.clone(), 2);
        let active = AtomicUsize::new(0);
        let peak = AtomicUsize::new(0);
        std::thread::scope(|s| {
            for i in 0..8 {
                let gate = if i % 2 == 0 { &gate_a } else { &gate_b };
                s.spawn(recant_meter::carry(|| {
                    let _p = gate.acquire();
                    let cur = active.fetch_add(1, Ordering::SeqCst) + 1;
                    peak.fetch_max(cur, Ordering::SeqCst);
                    std::thread::sleep(std::time::Duration::from_millis(5));
                    active.fetch_sub(1, Ordering::SeqCst);
                }));
            }
        });
        assert!(peak.load(Ordering::SeqCst) <= 2);
        assert_eq!(active.load(Ordering::SeqCst), 0);
        let _ = std::fs::remove_dir_all(&dir);

        // Unwritable slot directory falls back cleanly to in-process capping.
        let ro_gate = SolverGate::new(std::path::PathBuf::from("/dev/null/z3-slots"), 2);
        let ro_peak = AtomicUsize::new(0);
        std::thread::scope(|s| {
            for _ in 0..6 {
                s.spawn(recant_meter::carry(|| {
                    let _p = ro_gate.acquire();
                    let cur = active.fetch_add(1, Ordering::SeqCst) + 1;
                    ro_peak.fetch_max(cur, Ordering::SeqCst);
                    std::thread::sleep(std::time::Duration::from_millis(5));
                    active.fetch_sub(1, Ordering::SeqCst);
                }));
            }
        });
        assert!(ro_peak.load(Ordering::SeqCst) <= 2);
        assert_eq!(active.load(Ordering::SeqCst), 0);
    }
}
