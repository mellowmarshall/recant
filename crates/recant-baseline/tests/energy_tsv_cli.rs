//! `recant-baseline energy-tsv OUT.tsv [--read-by WHO] LABEL=REPORT.md...`
//! as a command (#341): the reader the header names, with and without
//! `--read-by`, and a `--read-by` with no report refused.

use recant_baseline::model_markdown::SUITE_HEAD;
use std::path::PathBuf;
use std::process::{Command, Output};

/// A report with one gated row, as this crate writes it.
fn report() -> String {
    format!(
        "- `gated`: 1707 of 1953 flops (87.4 %) are behind\n\n## Every workload (gated)\n\n{SUITE_HEAD}\n|---|\n\
         | crc32_table | measured | 10 | 2 | 5.0 | 2.0 | 1.0 | 0.03 | x |\n\n## Next\n"
    )
}

/// Run `energy-tsv` with `args` after the output path, in a directory of
/// its own named `tag` holding the report `report.md`; the output and
/// the table it wrote, if any.
fn energy_tsv(tag: &str, args: &[&str]) -> (Output, Option<String>) {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("energy-tsv-{tag}"));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("report.md"), report()).unwrap();
    let out = dir.join("out.tsv");
    std::fs::remove_file(&out).ok();
    let o = Command::new(env!("CARGO_BIN_EXE_recant-baseline"))
        .arg("energy-tsv")
        .arg(&out)
        .args(args)
        .current_dir(&dir)
        .output()
        .unwrap();
    (o, std::fs::read_to_string(&out).ok())
}

#[test]
fn the_header_names_the_reader_given() {
    let (o, t) = energy_tsv("default", &["run=report.md"]);
    assert!(o.status.success(), "{o:?}");
    let t = t.expect("a table");
    assert!(
        t.contains("\n# scripts/generate/all.sh reads this file.\n"),
        "{t}"
    );
    assert!(t.contains("energy-tsv OUT.tsv LABEL=REPORT.md...`"), "{t}");
    assert!(t.contains("\n# report 1: run\n"), "{t}");

    let (o, t) = energy_tsv(
        "read-by",
        &["--read-by", "crates/x (its tests)", "run=report.md"],
    );
    assert!(o.status.success(), "{o:?}");
    let t = t.expect("a table");
    assert!(
        t.contains("\n# crates/x (its tests) reads this file.\n"),
        "{t}"
    );
    assert!(
        t.contains("energy-tsv OUT.tsv --read-by WHO LABEL=REPORT.md...`"),
        "{t}"
    );
    assert!(t.contains("\n# report 1: run\n"), "{t}");
    assert!(
        t.contains("\ncrc32_table\tmeasured\t10\t2\t2.0\t1.0\t0.03\t-\t1\n"),
        "{t}"
    );
}

#[test]
fn a_reader_with_no_report_is_refused() {
    let (o, t) = energy_tsv("no-report", &["--read-by", "crates/x"]);
    assert!(!o.status.success(), "{o:?}");
    assert_eq!(t, None);
}
