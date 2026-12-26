use crate::cli_fixture::{BROKEN, DIRTY, Temp, piped, run, status, text};
use recant_fmt::format_str;
use std::process::Output;

fn batch(temp: &Temp, flags: &[&str], jobs: &[&str], input: &str) -> Output {
    let paths = ["e.rc", "d.rc", "a.rc", "c.rc", "b.rc", "a.rc", "-"];
    piped(temp, &[flags, jobs, &paths].concat(), input)
}

fn compare(temp: &Temp, flags: &[&str], code: i32, input: &str) -> Output {
    let serial = batch(temp, flags, &["--jobs", "1"], input);
    status(&serial, code);
    for jobs in [&["--jobs=4"][..], &["--jobs", "4"], &[]] {
        let other = batch(temp, flags, jobs, input);
        status(&other, code);
        assert_eq!(other.stdout, serial.stdout, "{flags:?} {jobs:?}");
        assert_eq!(other.stderr, serial.stderr, "{flags:?} {jobs:?}");
    }
    serial
}

#[test]
fn parallel_reports_match_serial_in_path_order_with_stdin_last() {
    let temp = Temp::new();
    let clean = format_str(DIRTY).unwrap();
    for name in ["b.rc", "d.rc"] {
        temp.put(name, &clean);
    }
    for (name, value) in [("a.rc", "1"), ("c.rc", "2"), ("e.rc", "3")] {
        temp.put(name, &DIRTY.replace('1', value));
    }
    let check = compare(&temp, &["--check"], 1, DIRTY);
    assert_eq!(text(&check.stderr), "a.rc\nc.rc\ne.rc\n-\n");
    let stdout = compare(&temp, &["--stdout"], 0, DIRTY);
    let mut expected = String::new();
    for name in ["a.rc", "b.rc", "c.rc", "d.rc", "e.rc"] {
        expected.push_str(&format_str(&temp.read(name)).unwrap());
    }
    expected.push_str(&clean);
    assert_eq!(text(&stdout.stdout), expected);
    for flags in [
        &["--diff"][..],
        &["--check", "--json"],
        &["--diff", "--json", "--edits"],
    ] {
        compare(&temp, flags, 1, DIRTY);
    }
    let write = batch(&temp, &[], &["--jobs=4"], DIRTY);
    status(&write, 0);
    assert_eq!(text(&write.stdout), clean);
    compare(&temp, &["--check", "--json", "--edits"], 0, &clean);
}

#[test]
fn parallel_rewrite_matches_serial_file_bytes_and_json() {
    let temp = Temp::new();
    let names = ["a.rc", "b.rc", "c.rc", "d.rc"];
    let rewrite = |jobs| {
        for (i, name) in names.iter().enumerate() {
            temp.put(name, &DIRTY.replace('1', &i.to_string()));
        }
        let out = run(&temp, &["--jobs", jobs, "--json", "--edits", "."]);
        status(&out, 0);
        assert!(out.stderr.is_empty());
        let written = names.map(|name| temp.read(name));
        for (i, actual) in written.iter().enumerate() {
            assert_eq!(
                actual,
                &format_str(&DIRTY.replace('1', &i.to_string())).unwrap()
            );
        }
        (out.stdout, written)
    };
    assert_eq!(rewrite("1"), rewrite("4"));
}

#[test]
fn syntax_errors_stay_ordered_and_block_all_writes() {
    let temp = Temp::new();
    for name in ["a.rc", "c.rc", "e.rc"] {
        temp.put(name, BROKEN);
    }
    temp.put("b.rc", DIRTY);
    temp.put("d.rc", &format_str(DIRTY).unwrap());
    for flags in [&[][..], &["--stdout"], &["--diff", "--json", "--edits"]] {
        let output = compare(&temp, flags, 2, BROKEN);
        assert!(output.stdout.is_empty());
        let diagnostics = text(&output.stderr);
        let labels: Vec<_> = diagnostics
            .lines()
            .filter(|line| line.ends_with(':'))
            .collect();
        assert_eq!(labels, ["a.rc:", "c.rc:", "e.rc:", "-:"]);
        assert_eq!(temp.read("b.rc"), DIRTY);
    }
}

#[test]
fn invalid_job_counts_are_usage_errors() {
    let temp = Temp::new();
    temp.put("a.rc", DIRTY);
    for args in [
        &["--jobs"][..],
        &["--jobs="],
        &["--jobs", "0"],
        &["--jobs=0"],
        &["--jobs=-1"],
        &["--jobs=invalid"],
        &["--jobs", "2.5"],
        &["--jobs=9999999999999999999999999"],
        &["--jobs=1", "--jobs", "2"],
    ] {
        let output = run(&temp, args);
        status(&output, 2);
        assert!(
            text(&output.stderr).starts_with("--jobs")
                || text(&output.stderr).starts_with("use --jobs")
        );
        assert!(output.stdout.is_empty());
    }
    assert_eq!(temp.read("a.rc"), DIRTY);
}
