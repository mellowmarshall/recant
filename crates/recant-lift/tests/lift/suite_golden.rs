//! The differential suite's native golden table (#53): every call the
//! suite's published vectors (`support/suite_vectors.rs`) make, then the
//! edge tuples of each algorithm's sweep (`support/suite.rs`, the part of
//! [`sweep`] before its seeded words), each with native code's result.
//! The table is committed (`tests/data/suite_golden.tsv`) so a reader
//! without the suite crate (recant-cli's differential η report,
//! `recant_cli::diff_eta`) checks the RV32IM lifts against native code;
//! this test pins it to native code, row for row.

use crate::suite::{SWEEP, algos, sweep};
use crate::suite_vectors::vectors;
use std::collections::BTreeSet;
use std::fmt::Write;

/// The committed table.
const GOLDEN: &str = include_str!("../data/suite_golden.tsv");

/// The table's header lines.
const HEADER: &str = "# The differential suite's native golden table (#53): pinned by crates/recant-lift/tests/lift/suite_golden.rs, do not edit.
# Each row: Rust path, source (`published`: a call of a published vector of tests/support/suite_vectors.rs; `edge`: an edge tuple of tests/support/suite.rs's sweep), argument words, native code's result (hex).
";

/// The table native code gives: published calls first (in vector order,
/// each (path, arguments) once), then each algorithm's edge tuples not
/// already published.
fn table() -> String {
    let mut seen: BTreeSet<(String, Vec<u32>)> = BTreeSet::new();
    let mut rows: Vec<(String, &str, Vec<u32>, u32)> = Vec::new();
    for v in vectors() {
        let got = (v.run)(&mut |p, args| {
            let out = crate::suite::algo(p).native.call(args);
            if seen.insert((p.to_string(), args.to_vec())) {
                rows.push((p.to_string(), "published", args.to_vec(), out));
            }
            out
        });
        assert_eq!(got, v.want, "{}: native", v.source);
    }
    for a in algos() {
        let all = sweep(a.native.arity(), 0);
        for args in &all[..all.len() - SWEEP] {
            if seen.insert((a.path.to_string(), args.clone())) {
                let out = a.native.call(args);
                rows.push((a.path.to_string(), "edge", args.clone(), out));
            }
        }
    }
    let mut out = HEADER.to_string();
    for (path, source, args, want) in rows {
        let args: Vec<String> = args.iter().map(|w| format!("{w:08x}")).collect();
        let _ = writeln!(out, "{path}\t{source}\t{}\t{want:08x}", args.join(","));
    }
    out
}

/// The committed table is native code's, row for row; on a difference
/// the table native code gives is written to the test's scratch
/// directory, to be reviewed and copied over the committed file.
#[test]
fn the_suite_golden_table_is_native_codes() {
    let want = table();
    if GOLDEN != want {
        let path = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("suite_golden.tsv");
        std::fs::write(&path, &want).expect("write the native table");
        let first = GOLDEN
            .lines()
            .zip(want.lines())
            .position(|(a, b)| a != b)
            .map_or("a row count".to_string(), |i| format!("line {}", i + 1));
        panic!(
            "tests/data/suite_golden.tsv differs from native code at {first}: native code's table is at {}",
            path.display()
        );
    }
    // every algorithm of the table has rows
    for a in algos() {
        let prefix = format!("{}\t", a.path);
        assert!(
            GOLDEN.lines().any(|l| l.starts_with(&prefix)),
            "{}: no golden row",
            a.path
        );
    }
}
