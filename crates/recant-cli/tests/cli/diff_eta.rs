//! The differential suite's η report (#53, `recant_cli::diff_eta`):
//! every no_std Rust and C99 algorithm of the two differential suites is
//! in the inventory, each runs bit-exact forward and backward on both
//! engines against its native results, and each priced figure is finite,
//! positive, labelled by its set (CALIBRATED at 10 MHz, UNCALIBRATED at
//! 1 MHz), falls with η, and stands on no CMOS count (N_CMOS_min, the
//! floor and the ceiling only). Tier 1 runs the inventory and one or two
//! algorithms of each suite; Tier 2 runs the whole report and pins its
//! summary.

use recant_cli::diff_eta::{Lang, SUITES, entries};
use recant_cli::diff_eta_md::{markdown, tsv};
use recant_cli::diff_eta_price::{SWEEP, nominal};
use recant_cli::diff_eta_report::{Line, Report, Summary, report};
use recant_cli::diff_eta_run::Fate;
use recant_cli::profile::Class;
use std::process::Command;

/// The lifter's refusal of `suite::arith::collatz_steps` (no trip-count
/// bound), the suite table's.
const COLLATZ: &str = "loop is not a reversible in-place update";

/// The words of `--only` for the slice: one or two algorithms of each
/// suite, and the refused one.
const SLICE: [&str; 7] = [
    "gray_encode",
    "collatz_steps",
    "chacha_qr_d",
    "dot4",
    "pid_step_q15",
    "crc32_table_buf8",
    "max_n8",
];

/// The checks of one priced line against the report's sets.
fn check_line(r: &Report, l: &Line) {
    let what = &l.row.name;
    let (m, p) = l
        .ran()
        .unwrap_or_else(|| panic!("{what}: {:?}", l.why_none()));
    assert!(
        m.calls() > 0 && m.pisa.steps > 0 && m.rmir.steps > 0,
        "{what}"
    );
    assert!(m.pisa_range.0 <= m.pisa_range.1, "{what}");
    assert!(
        p.sets[0]
            .label
            .starts_with("CALIBRATED (stage2-10MHz, sim inputs; gate closed)")
    );
    assert!(
        p.sets[1]
            .label
            .starts_with("UNCALIBRATED (stage2-1MHz, sim inputs; gate open)")
    );
    for (k, set) in r.sets.iter().enumerate() {
        let at = &p.sets[k].at;
        assert_eq!(at.len(), set.eta.0.len(), "{what}");
        for w in at.windows(2) {
            assert!(w[0].0 < w[1].0, "{what}: η points in order");
            assert!(
                w[1].1.lo <= w[0].1.lo && w[1].1.hi <= w[0].1.hi,
                "{what}: falls with η"
            );
        }
        for (_, n) in at {
            assert!(n.lo.is_finite() && n.hi.is_finite() && 0.0 < n.lo && n.lo <= n.hi);
            assert!(
                p.floor.lo <= n.lo && n.hi <= p.ceiling.hi,
                "{what}: within the ends"
            );
        }
    }
    // the sweep at the 10 MHz set's nominal η is the set's own figure there
    let eta = nominal(&r.sets[0]);
    let k = SWEEP
        .iter()
        .position(|e| *e == eta)
        .expect("the nominal η swept");
    let own = p.sets[0]
        .at
        .iter()
        .find(|(e, _)| *e == eta)
        .expect("nominal");
    assert_eq!(p.sweep[k].1, own.1, "{what}");
    let total: f64 = p.shares.iter().sum();
    assert!((total - 1.0).abs() < 1e-9, "{what}: shares sum to {total}");
    assert!(0.0 < p.adiabatic && p.adiabatic <= 1.0, "{what}");
    // the lifter writes no burn and no park, and the counted classes add
    // up to the engines' steps
    assert_eq!(
        m.pisa.get(Class::Burn) + m.pisa.get(Class::Park),
        0,
        "{what}"
    );
    assert_eq!(m.pisa.total(), m.pisa.steps, "{what}");
    assert_eq!(m.rmir.total(), m.rmir.steps, "{what}");
}

/// The inventory: 60 Rust functions (the suite crate's, read from
/// rustc's RV32IM IR) and 41 C99 kernels (12 scalar, 8 array, 6 struct,
/// 8 table, 7 loop), each with its golden calls and its `define`.
#[test]
fn diff_eta_inventory_has_every_rust_and_c99_algorithm() {
    let all = entries(&SUITES).expect("the golden tables read");
    let count = |suite: &str| all.iter().filter(|e| e.suite.name == suite).count();
    let counts: Vec<usize> = SUITES.iter().map(|s| count(s.name)).collect();
    assert_eq!(counts, [60, 12, 8, 6, 8, 7]);
    let by_lang = |l: Lang| all.iter().filter(|e| e.suite.lang == l).count();
    assert_eq!((by_lang(Lang::Rust), by_lang(Lang::C99)), (60, 41));
    // the Rust table names exactly the suite crate's functions in the IR
    // (the workloads' Adler-32, `suite::adler32`, is another crate's)
    let rust_ir = SUITES[0].ir;
    let mut defined: Vec<&str> = rust_ir
        .lines()
        .filter_map(|l| l.strip_prefix("; suite::"))
        .filter(|p| !p.starts_with("adler32::"))
        .collect();
    defined.sort_unstable();
    let mut named: Vec<&str> = all
        .iter()
        .filter(|e| e.suite.lang == Lang::Rust)
        .map(|e| e.name.strip_prefix("suite::").expect("a suite path"))
        .collect();
    named.sort_unstable();
    assert_eq!(named, defined);
    for e in &all {
        assert!(!e.calls.is_empty(), "{}: no call", e.name);
        if e.suite.lang == Lang::C99 {
            let define = format!("@{}(", e.name);
            assert!(
                e.suite
                    .ir
                    .lines()
                    .any(|l| l.starts_with("define ") && l.contains(&define))
            );
        }
    }
}

/// One or two algorithms of each suite through the whole report: each
/// checked on both engines both ways and priced; `collatz_steps` refused
/// with the lifter's reason and no figure.
#[test]
fn diff_eta_slice_runs_and_prices_one_algorithm_per_suite() {
    let words: Vec<String> = SLICE.iter().map(|w| w.to_string()).collect();
    let r = report(&SUITES, &words).expect("the report");
    assert_eq!(r.lines.len(), SLICE.len());
    for l in &r.lines {
        match &l.row.outcome {
            Fate::Refused(why) => {
                assert_eq!(l.row.name, "suite::arith::collatz_steps");
                assert!(why.contains(COLLATZ), "{why}");
                assert!(l.priced.is_none());
            }
            _ => check_line(&r, l),
        }
    }
    // `gray_encode` on its 11 edge words: two XOR-shift steps and HALT
    let gray = r.lines.iter().find(|l| l.row.name.ends_with("gray_encode"));
    let (m, _) = gray.and_then(Line::ran).expect("gray_encode ran");
    assert_eq!(
        (m.by_source, m.pisa.steps, m.pisa_range),
        ([0, 11, 0], 33, (3, 3))
    );
    let md = markdown(&r);
    assert!(md.contains("**No CMOS count is made up.**"), "{md}");
    assert!(
        md.contains("| rust | `suite::arith::collatz_steps` | refused: "),
        "{md}"
    );
    assert_eq!(tsv(&r).lines().count(), 1 + SLICE.len());
}

/// `recant-diff-eta`: `--help`, a refused argument, and a one-algorithm
/// TSV run.
#[test]
fn diff_eta_cli_prints_usage_refuses_unknown_and_writes_tsv() {
    let bin = env!("CARGO_BIN_EXE_recant-diff-eta");
    let help = Command::new(bin).arg("--help").output().expect("runs");
    assert!(help.status.success());
    assert!(String::from_utf8_lossy(&help.stdout).contains("usage: recant-diff-eta"));
    let bad = Command::new(bin).arg("--nope").output().expect("runs");
    assert!(!bad.status.success());
    let one = Command::new(bin)
        .args(["--tsv", "--only", "sat_add_u8"])
        .output()
        .expect("runs");
    assert!(one.status.success(), "{one:?}");
    let text = String::from_utf8(one.stdout).expect("utf-8");
    let rows: Vec<&str> = text.lines().collect();
    assert_eq!(rows.len(), 2, "{text}");
    assert!(
        rows[1].starts_with("kernels\tc99\tsat_add_u8\tpriced\t48\t"),
        "{text}"
    );
}

/// The whole report: 59 of the 60 Rust functions and all 41 C99 kernels
/// lifted, checked against native results forward and backward on both
/// engines on every call (4,748), and priced; the one refusal is
/// `collatz_steps`; the summary is pinned.
#[test]
#[ignore = "tier2"]
fn tier2_diff_eta_report_covers_every_algorithm_of_both_suites() {
    let _budget = recant_meter_budgets::budget!();
    let r = report(&SUITES, &[]).expect("the report");
    assert_eq!(r.lines.len(), 101);
    for l in &r.lines {
        match &l.row.outcome {
            Fate::Refused(why) => {
                assert_eq!(l.row.name, "suite::arith::collatz_steps", "{why}");
                assert!(why.contains(COLLATZ), "{why}");
            }
            _ => check_line(&r, l),
        }
    }
    let [rust, c99] = r.summaries();
    let counts = |s: &Summary| (s.algorithms, s.priced, s.refused, s.failed, s.calls);
    assert_eq!(counts(&rust), (60, 59, 1, 0, [438, 3270, 0]));
    assert_eq!(counts(&c99), (41, 41, 0, 0, [0, 0, 1040]));
    assert!(rust.priced + c99.priced >= 50);
    let md = markdown(&r);
    for row in [
        "| no_std Rust | 60 | 59 | 1 | 0 | 438 / 3270 / 0 | 3.00 / 68.0 / 55991 | 1.16 / 6.27 / 5367 | 1.02 / 1.79 / 2553 | 1.37 / 30.2 / 92.4 | 4.44 / 69.5 / 98.2 |",
        "| C99 | 41 | 41 | 0 | 0 | 0 / 0 / 1040 | 11.0 / 126.0 / 36195 | 1.79 / 10.3 / 4894 | 1.12 / 3.37 / 4510 | 2.41 / 23.4 / 86.9 | 9.24 / 74.5 / 93.6 |",
    ] {
        assert!(md.contains(row), "the summary row {row}\nin\n{md}");
    }
    assert_eq!(tsv(&r).lines().count(), 102);
}
