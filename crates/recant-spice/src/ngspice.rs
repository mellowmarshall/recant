//! Run an ngspice deck in batch mode and read the values it prints.

use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

static SEQ: AtomicUsize = AtomicUsize::new(0);

/// Run `deck` with `ngspice -b -n` (no initialization files from the host or
/// the home directory; `lib_dir` is `SPICE_LIB_DIR`) and return its standard
/// output and error. Fails if ngspice exits with an error status.
pub fn run(ngspice: &Path, lib_dir: &Path, deck: &str) -> std::io::Result<String> {
    let path = std::env::temp_dir().join(format!(
        "recant-spice-{}-{}.cir",
        std::process::id(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::write(&path, deck)?;
    let out = Command::new(ngspice)
        .args(["-b", "-n"])
        .arg(&path)
        .env("SPICE_LIB_DIR", lib_dir)
        .output();
    let _ = std::fs::remove_file(&path);
    let out = out?;
    let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    if !out.status.success() {
        return Err(std::io::Error::other(format!(
            "ngspice exited with {}:\n{text}",
            out.status
        )));
    }
    Ok(text)
}

/// The `name = value` results in ngspice output: `.meas` lines
/// (`tphl = 1.49e-11 targ= ... trig= ...`) and `print` lines (`p0 = 2.9e-10`).
/// Names are lower-cased; the first value of a name wins.
pub fn values(output: &str) -> BTreeMap<String, f64> {
    let mut out = BTreeMap::new();
    for line in output.lines() {
        let Some((name, rest)) = line.split_once('=') else {
            continue;
        };
        let name = name.trim();
        if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            continue;
        }
        if let Some(v) = rest
            .split_whitespace()
            .next()
            .and_then(|v| v.parse::<f64>().ok())
        {
            out.entry(name.to_ascii_lowercase()).or_insert(v);
        }
    }
    out
}
