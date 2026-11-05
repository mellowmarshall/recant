//! The solver: the pinned Z3 release binary, driven with SMT-LIB2 on its
//! standard input. The release is pinned in `scripts/smt/z3.pin`, the one
//! source of the version and of the SHA-256 of the zip and of the unpacked
//! binary (`scripts/smt/setup.sh` downloads and checks it); the binary
//! lives under `RECANT_TOOLS` (default in `config/tools-dir`), outside the
//! repository, at `z3-<version>/bin/z3`. [`Z3::from_env`] checks the
//! binary's SHA-256 and its `--version` line against the pin, so every
//! answer comes from the pinned solver.
//!
//! Every query runs under `nice -n 19` with Z3's own hard limits: at most
//! [`TIMEOUT_SECS`] seconds (`-T:`), or [`ATTEMPT_SECS`] for a
//! certificate's one attempt in each form, and [`MEMORY_MB`] MB
//! (`-memory:`).

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::time::Instant;

/// The pin file: `version`, `glibc`, `sha256` and `binary_sha256` lines.
const PIN: &str = include_str!("../../../scripts/smt/z3.pin");

/// The default tools directory, from `config/tools-dir` (the one source
/// the setup scripts read too).
const DEFAULT_TOOLS: &str = include_str!("../../../config/tools-dir");

/// The hard time limit of one query, in seconds (Z3 `-T:`): the long
/// limit, for the audit run, the counterexamples and the few claims a test
/// declares slow (`tests/certs/support.rs`, `LONG`).
pub const TIMEOUT_SECS: u32 = 120;

/// The hard time limit of a certificate's one attempt in each form (its
/// abstract form, `crate::smtlib::abstract_products`, and its exact form),
/// in seconds: a query that does not decide within it is undecided at
/// once, with no longer retry (fail-fast, `crate::cert::prove`; #160).
pub const ATTEMPT_SECS: u32 = 10;

/// The memory limit of one query, in MB (Z3 `-memory:`).
pub const MEMORY_MB: u32 = 1024;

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
    format!("{} {}", version(), pinned("binary_sha256"))
}

/// The tools directory: `RECANT_TOOLS`, or the default in
/// `config/tools-dir`.
pub fn tools_dir() -> PathBuf {
    std::env::var_os("RECANT_TOOLS")
        .map_or_else(|| PathBuf::from(DEFAULT_TOOLS.trim()), PathBuf::from)
}

/// What the solver printed for one query.
#[derive(Clone, Debug)]
pub struct Answer {
    /// Its standard output.
    pub stdout: String,
    /// The wall-clock time of the run, in seconds.
    pub secs: f64,
}

/// The pinned Z3 binary, checked.
#[derive(Clone, Debug)]
pub struct Z3 {
    bin: PathBuf,
}

/// Check that `bin` is the pinned binary: its SHA-256 and its version line.
fn verify(bin: &Path) -> Result<(), String> {
    let missing = || format!("{} is missing (run scripts/smt/setup.sh)", bin.display());
    if !bin.is_file() {
        return Err(missing());
    }
    let out = Command::new("sha256sum")
        .arg(bin)
        .output()
        .map_err(|e| format!("sha256sum: {e}"))?;
    let text = String::from_utf8_lossy(&out.stdout);
    let sum = text.split_whitespace().next().unwrap_or_default();
    if !out.status.success() || sum != pinned("binary_sha256") {
        return Err(format!(
            "{} has SHA-256 {sum}, not the pinned {} (run scripts/smt/setup.sh)",
            bin.display(),
            pinned("binary_sha256")
        ));
    }
    let out = Command::new(bin)
        .arg("--version")
        .output()
        .map_err(|e| format!("{}: {e}", bin.display()))?;
    let line = String::from_utf8_lossy(&out.stdout);
    let want = format!("Z3 version {} ", version());
    match out.status.success() && line.starts_with(&want) {
        true => Ok(()),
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
        static CHECKED: OnceLock<Result<Z3, String>> = OnceLock::new();
        CHECKED
            .get_or_init(|| {
                let bin = tools_dir().join(format!("z3-{}", version())).join("bin/z3");
                verify(&bin).map(|()| Z3 { bin })
            })
            .clone()
    }

    /// Run `script` with the limits; an error when Z3 reports one or does
    /// not exit cleanly (a `timeout` answer is an answer, not an error).
    pub fn run(&self, script: &str) -> Result<Answer, String> {
        self.run_for(script, TIMEOUT_SECS)
    }

    /// [`Z3::run`] with the time limit `secs`.
    pub fn run_for(&self, script: &str, secs: u32) -> Result<Answer, String> {
        let start = Instant::now();
        let mut child = Command::new("nice")
            .args(["-n", "19"])
            .arg(&self.bin)
            .args(["-smt2", "-in"])
            .arg(format!("-T:{secs}"))
            .arg(format!("-memory:{MEMORY_MB}"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("{}: {e}", self.bin.display()))?;
        let mut stdin = child.stdin.take().ok_or("no stdin")?;
        let query = script.to_string();
        // write from a thread, so a solver that answers before it has read
        // the whole query never blocks on a full output pipe
        let writer = std::thread::spawn(move || stdin.write_all(query.as_bytes()));
        let out = child
            .wait_with_output()
            .map_err(|e| format!("waiting for z3: {e}"))?;
        let written = writer.join().map_err(|_| "the writer thread panicked")?;
        let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
        let stderr = String::from_utf8_lossy(&out.stderr);
        if !out.status.success() || stdout.contains("(error") || !stderr.trim().is_empty() {
            return Err(format!("z3 fails ({}):\n{stdout}{stderr}", out.status));
        }
        // a solver that stops at its time limit stops reading: the rest of
        // the query has no answer, which the caller sees
        let stopped = stdout.split_whitespace().last() == Some("timeout");
        match written {
            Err(e) if !(stopped && e.kind() == std::io::ErrorKind::BrokenPipe) => {
                return Err(format!("writing the query: {e}"));
            }
            _ => {}
        }
        Ok(Answer {
            stdout,
            secs: start.elapsed().as_secs_f64(),
        })
    }
}
