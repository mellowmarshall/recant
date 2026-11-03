//! The solver: the pinned Z3 release binary, driven with SMT-LIB2 on its
//! standard input. The release is pinned in `scripts/smt/z3.pin`, the one
//! source of the version (`scripts/smt/setup.sh` downloads it); the binary
//! lives under `RECANT_TOOLS` (default `/data/Dev/recant-tools`), outside
//! the repository, at `z3-<version>/bin/z3`.
//!
//! Every query runs under `nice -n 19` with Z3's own hard limits: at most
//! [`TIMEOUT_SECS`] seconds (`-T:`) and [`MEMORY_MB`] MB (`-memory:`).

use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::Instant;

/// The pin file: `version`, `glibc` and `sha256` lines.
const PIN: &str = include_str!("../../../scripts/smt/z3.pin");

/// The hard time limit of one query, in seconds (Z3 `-T:`).
pub const TIMEOUT_SECS: u32 = 60;

/// The memory limit of one query, in MB (Z3 `-memory:`).
pub const MEMORY_MB: u32 = 2048;

/// The pinned Z3 version.
pub fn version() -> &'static str {
    PIN.lines()
        .filter_map(|l| l.strip_prefix("version "))
        .map(str::trim)
        .next()
        .expect("scripts/smt/z3.pin names a version")
}

/// What the solver printed for one query.
#[derive(Clone, Debug)]
pub struct Answer {
    /// Its standard output.
    pub stdout: String,
    /// The wall-clock time of the run, in seconds.
    pub secs: f64,
}

/// The Z3 binary.
#[derive(Clone, Debug)]
pub struct Z3 {
    bin: PathBuf,
}

impl Z3 {
    /// The pinned binary under `RECANT_TOOLS` (default
    /// `/data/Dev/recant-tools`); an error if it is not there.
    pub fn from_env() -> Result<Z3, String> {
        let root = std::env::var_os("RECANT_TOOLS")
            .map_or_else(|| PathBuf::from("/data/Dev/recant-tools"), PathBuf::from);
        let bin = root.join(format!("z3-{}", version())).join("bin/z3");
        match bin.is_file() {
            true => Ok(Z3 { bin }),
            false => Err(format!(
                "{} is missing (run scripts/smt/setup.sh)",
                bin.display()
            )),
        }
    }

    /// Run `script` with the limits; an error when Z3 reports one.
    pub fn run(&self, script: &str) -> Result<Answer, String> {
        let start = Instant::now();
        let mut child = Command::new("nice")
            .args(["-n", "19"])
            .arg(&self.bin)
            .args(["-smt2", "-in"])
            .arg(format!("-T:{TIMEOUT_SECS}"))
            .arg(format!("-memory:{MEMORY_MB}"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("{}: {e}", self.bin.display()))?;
        let mut stdin = child.stdin.take().ok_or("no stdin")?;
        stdin
            .write_all(script.as_bytes())
            .map_err(|e| format!("writing the query: {e}"))?;
        drop(stdin);
        let out = child
            .wait_with_output()
            .map_err(|e| format!("waiting for z3: {e}"))?;
        let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
        let stderr = String::from_utf8_lossy(&out.stderr);
        if stdout.contains("(error") || !stderr.trim().is_empty() {
            return Err(format!("z3 reports an error:\n{stdout}{stderr}"));
        }
        Ok(Answer {
            stdout,
            secs: start.elapsed().as_secs_f64(),
        })
    }
}
