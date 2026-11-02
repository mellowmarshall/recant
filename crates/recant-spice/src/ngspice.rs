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

/// The columns of the tables that `print` writes for vectors with more than
/// one point (a `.dc` sweep): each table starts with a header line
/// `Index   v-sweep   name ...` and has one row per point, `index value ...`.
/// ngspice splits wide prints into several tables, each repeating the sweep
/// column; this merges them by column name (lower-cased). Fails if a column
/// has a gap in its indices or two different values at one index.
pub fn table(output: &str) -> Result<BTreeMap<String, Vec<f64>>, String> {
    let mut cols: BTreeMap<String, BTreeMap<usize, f64>> = BTreeMap::new();
    let mut header: Vec<String> = Vec::new();
    for line in output.lines() {
        let words: Vec<&str> = line.split_whitespace().collect();
        if words.first() == Some(&"Index") {
            header = words[1..].iter().map(|w| w.to_ascii_lowercase()).collect();
            continue;
        }
        let Some(index) = words.first().and_then(|w| w.parse::<usize>().ok()) else {
            continue;
        };
        if header.is_empty() || words.len() != header.len() + 1 {
            continue;
        }
        let Ok(row) = words[1..]
            .iter()
            .map(|w| w.parse::<f64>())
            .collect::<Result<Vec<f64>, _>>()
        else {
            continue;
        };
        for (name, v) in header.iter().zip(row) {
            let col = cols.entry(name.clone()).or_default();
            if let Some(old) = col.insert(index, v)
                && old != v
            {
                return Err(format!("{name}[{index}] is both {old} and {v}"));
            }
        }
    }
    cols.into_iter()
        .map(|(name, col)| {
            if col.keys().copied().ne(0..col.len()) {
                return Err(format!("{name}: rows are not 0..{}", col.len()));
            }
            Ok((name, col.into_values().collect()))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_merges_split_prints() {
        // a real output (see the file's head): 18 vectors and the sweep in six tables
        let t = table(include_str!("../tests/data/tgate_rvt_ss_0v40.txt")).expect("table");
        assert_eq!(t.len(), 19);
        assert_eq!(
            t["v-sweep"],
            [0.0, 0.05, 0.1, 0.15, 0.2, 0.25, 0.3, 0.35, 0.4]
        );
        assert_eq!(t["g_t1"][4], 5.036199e-06);
        assert_eq!(t["f_t3p2"][0], 3.295811e-01);
        let clash = "Index v-sweep x\n0 0 1\nIndex v-sweep y\n0 1 2\n";
        assert_eq!(table(clash).unwrap_err(), "v-sweep[0] is both 0 and 1");
        let gap = "Index v-sweep x\n0 0 1\n2 0.2 3\n";
        assert_eq!(table(gap).unwrap_err(), "v-sweep: rows are not 0..2");
    }
}
