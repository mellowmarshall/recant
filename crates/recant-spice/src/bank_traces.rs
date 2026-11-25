//! The frozen calibration traces of the bank (issue #798): the PISA-T
//! class traces of the suite kernels `gcd`, `isqrt` and `crc32c_byte`,
//! stored in tests/data/bank_trace_*.txt and versioned in [`MANIFEST`]
//! (tests/data/bank_traces.tsv: each file's kernel, arguments, step count,
//! SHA-256, recording commit and version). `recant-bank --tsv` reads them
//! instead of recording the lifted suite live, so a change of the lifter
//! does not move the stage-2 calibration. The crate has no hash
//! dependency, so [`verify`] takes the digest function.

use crate::bank_trace::{End, costs};

/// The provenance manifest of the frozen traces.
pub const MANIFEST: &str = include_str!("../tests/data/bank_traces.tsv");

/// The manifest's column names, in order.
pub const COLUMNS: [&str; 7] = [
    "kernel", "args", "steps", "sha256", "commit", "version", "file",
];

/// The embedded trace files, by file name (the gcd trace is
/// [`crate::bank_ballast::TRACE`]).
pub const FILES: [(&str, &str); 3] = [
    ("bank_trace_gcd.txt", crate::bank_ballast::TRACE),
    (
        "bank_trace_isqrt.txt",
        include_str!("../tests/data/bank_trace_isqrt.txt"),
    ),
    (
        "bank_trace_crc32c_byte.txt",
        include_str!("../tests/data/bank_trace_crc32c_byte.txt"),
    ),
];

/// One row of the manifest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frozen {
    /// The lifted suite function, e.g. `suite::arith::gcd`.
    pub kernel: String,
    /// Its arguments (the run's store).
    pub args: Vec<u32>,
    /// The trace's steps (its lines).
    pub steps: usize,
    /// The SHA-256 of the file's bytes, lowercase hex.
    pub sha256: String,
    /// The commit the trace was recorded at.
    pub commit: String,
    /// The trace's version.
    pub version: String,
    /// The file, in tests/data.
    pub file: String,
}

/// The rows of the manifest `text` (`#` lines are comments; the first
/// other line is [`COLUMNS`]).
pub fn parse(text: &str) -> Result<Vec<Frozen>, String> {
    let mut lines = text.lines().filter(|l| !l.starts_with('#'));
    let head: Vec<&str> = lines.next().ok_or("no header")?.split('\t').collect();
    if head != COLUMNS {
        return Err(format!("the header is {head:?}, not {COLUMNS:?}"));
    }
    let mut rows = Vec::new();
    for l in lines.filter(|l| !l.is_empty()) {
        let f: Vec<&str> = l.split('\t').collect();
        let [kernel, args, steps, sha, commit, version, file] = f[..] else {
            return Err(format!("{} fields, not 7: {l}", f.len()));
        };
        let args = args
            .split(',')
            .map(|a| a.parse::<u32>().map_err(|e| format!("args {a:?}: {e}")))
            .collect::<Result<Vec<_>, _>>()?;
        let steps = steps
            .parse::<usize>()
            .map_err(|e| format!("steps {steps:?}: {e}"))?;
        let hex = |c: char| c.is_ascii_digit() || ('a'..='f').contains(&c);
        if sha.len() != 64 || !sha.chars().all(hex) {
            return Err(format!("sha256 {sha:?} is not 64 lowercase hex digits"));
        }
        if rows
            .iter()
            .any(|r: &Frozen| r.kernel == kernel || r.file == file)
        {
            return Err(format!("{kernel} ({file}) is listed twice"));
        }
        rows.push(Frozen {
            kernel: kernel.into(),
            args,
            steps,
            sha256: sha.into(),
            commit: commit.into(),
            version: version.into(),
            file: file.into(),
        });
    }
    if rows.is_empty() {
        return Err("no traces".into());
    }
    Ok(rows)
}

/// The embedded bytes of the trace file `file`, if it is one of [`FILES`].
pub fn embedded(file: &str) -> Option<&'static str> {
    FILES.iter().find(|(f, _)| *f == file).map(|(_, t)| *t)
}

/// The classes of `text`, one per line, after a check against `row`: the
/// file's `digest` is the row's, it has the row's step count, every line
/// ends with a newline and names a class with a rail load.
pub fn verify<'a>(
    row: &Frozen,
    text: &'a str,
    digest: fn(&[u8]) -> String,
) -> Result<Vec<&'a str>, String> {
    let got = digest(text.as_bytes());
    if got != row.sha256 {
        return Err(format!("{}: sha256 {got}, not {}", row.file, row.sha256));
    }
    if !text.ends_with('\n') {
        return Err(format!("{}: no final newline", row.file));
    }
    let classes: Vec<&str> = text.lines().collect();
    if classes.len() != row.steps {
        let n = classes.len();
        return Err(format!("{}: {n} steps, not {}", row.file, row.steps));
    }
    let known = costs(End::Lo);
    if let Some(c) = classes.iter().find(|c| !known.iter().any(|(k, _)| k == *c)) {
        return Err(format!("{}: no rail load for class {c:?}", row.file));
    }
    Ok(classes)
}

/// The frozen traces, in manifest order, as (kernel, classes), each
/// checked with [`verify`] against its embedded file.
pub fn load(digest: fn(&[u8]) -> String) -> Result<Vec<(String, Vec<&'static str>)>, String> {
    parse(MANIFEST)?
        .iter()
        .map(|r| {
            let text = embedded(&r.file).ok_or(format!("{} is not embedded", r.file))?;
            Ok((r.kernel.clone(), verify(r, text, digest)?))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A stand-in digest (the crate has no hash): the length in hex.
    fn len_hex(b: &[u8]) -> String {
        format!("{:064x}", b.len())
    }

    fn row(steps: usize, text: &str) -> Frozen {
        Frozen {
            kernel: "k".into(),
            args: vec![1],
            steps,
            sha256: len_hex(text.as_bytes()),
            commit: "c".into(),
            version: "v1".into(),
            file: "f.txt".into(),
        }
    }

    #[test]
    fn the_manifest_parses_and_names_the_embedded_files() {
        let rows = parse(MANIFEST).expect("manifest");
        assert_eq!(rows.len(), FILES.len());
        for (r, (f, _)) in rows.iter().zip(FILES) {
            assert_eq!(r.file, f);
            assert!(embedded(&r.file).is_some());
        }
        assert_eq!(rows[0].kernel, "suite::arith::gcd");
        assert_eq!(rows[0].args, [12, 18]);
    }

    #[test]
    fn verify_rejects_a_wrong_digest_count_or_class() {
        let t = "forward\nmemory\n";
        assert_eq!(
            verify(&row(2, t), t, len_hex),
            Ok(vec!["forward", "memory"])
        );
        assert!(
            verify(&row(3, t), t, len_hex)
                .unwrap_err()
                .contains("steps")
        );
        let mut r = row(2, t);
        r.sha256 = "0".repeat(64);
        assert!(verify(&r, t, len_hex).unwrap_err().contains("sha256"));
        let bad = "forward\nmemorx\n";
        assert!(
            verify(&row(2, bad), bad, len_hex)
                .unwrap_err()
                .contains("class")
        );
        let open = "forward\nmemory";
        assert!(
            verify(&row(2, open), open, len_hex)
                .unwrap_err()
                .contains("newline")
        );
    }

    #[test]
    fn parse_rejects_bad_rows() {
        let h = COLUMNS.join("\t");
        let sha = "a".repeat(64);
        let ok = format!("{h}\nk\t1,2\t3\t{sha}\tc\tv1\tf\n");
        assert_eq!(parse(&ok).expect("ok")[0].args, [1, 2]);
        assert!(parse("kernel\targs\n").is_err());
        assert!(parse(&format!("{h}\n")).is_err());
        assert!(parse(&format!("{h}\nk\t1\t3\t{sha}\tc\tv1\n")).is_err());
        assert!(parse(&format!("{h}\nk\tx\t3\t{sha}\tc\tv1\tf\n")).is_err());
        assert!(parse(&format!("{h}\nk\t1\t3\tABC\tc\tv1\tf\n")).is_err());
        let twice = format!("{ok}k\t1\t3\t{sha}\tc\tv1\tg\n");
        assert!(parse(&twice).unwrap_err().contains("twice"));
    }
}
