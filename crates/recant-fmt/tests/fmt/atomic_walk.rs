use crate::cli_fixture::{BROKEN, DIRTY, Temp, piped, run, status, text};
use recant_fmt::{format_str, unified_diff};
use std::fs;

#[test]
fn a_broken_file_stops_every_mode_before_any_write() {
    for (name, flags, paths) in [
        ("rewrite", &[][..], &["a.rc", "broken.rc"][..]),
        ("stdout", &["--stdout"][..], &["a.rc", "broken.rc"][..]),
        ("diff", &["--diff"][..], &["a.rc", "broken.rc"][..]),
        ("check", &["--check"][..], &["a.rc", "broken.rc"][..]),
        ("dir", &[][..], &["."][..]),
    ] {
        let temp = Temp::new();
        temp.put("a.rc", DIRTY);
        temp.put("broken.rc", BROKEN);
        let output = run(&temp, &[flags, paths].concat());
        status(&output, 2);
        assert!(output.stdout.is_empty(), "{name}: {output:?}");
        let error = text(&output.stderr);
        assert!(
            error.contains("broken.rc:\n") && error.contains("R-SYN-001"),
            "{name}: {error}"
        );
        assert!(!error.contains("a.rc"), "{name}: {error}");
        assert_eq!(temp.read("a.rc"), DIRTY, "{name}");
        assert_eq!(temp.read("broken.rc"), BROKEN, "{name}");
        assert_eq!(temp.names("."), ["a.rc", "broken.rc"], "{name}");
    }
}

#[test]
fn every_broken_input_is_reported() {
    let temp = Temp::new();
    temp.put("a.rc", DIRTY);
    temp.put("b.rc", BROKEN);
    temp.put("c.rc", BROKEN);
    let output = run(&temp, &["a.rc", "b.rc", "c.rc"]);
    status(&output, 2);
    let error = text(&output.stderr);
    assert!(
        error.contains("b.rc:\n") && error.contains("c.rc:\n"),
        "{error}"
    );
    assert_eq!(temp.read("a.rc"), DIRTY);
}

#[test]
fn broken_stdin_stops_file_writes() {
    for (name, flags) in [("rewrite", &[][..]), ("stdout", &["--stdout"][..])] {
        let temp = Temp::new();
        temp.put("a.rc", DIRTY);
        let output = piped(&temp, &[flags, &["a.rc", "-"][..]].concat(), BROKEN);
        status(&output, 2);
        assert!(output.stdout.is_empty(), "{name}: {output:?}");
        let error = text(&output.stderr);
        assert!(
            error.starts_with("-:\n") && error.contains("R-SYN-001"),
            "{name}: {error}"
        );
        assert_eq!(temp.read("a.rc"), DIRTY, "{name}");
        assert_eq!(temp.names("."), ["a.rc"], "{name}");
    }
}

#[test]
fn clean_inputs_rewrite_files_and_print_stdin() {
    let temp = Temp::new();
    let formatted = format_str(DIRTY).unwrap();
    temp.put("a.rc", DIRTY);
    temp.put("b.rc", &formatted);
    let before = fs::metadata(temp.0.join("b.rc"))
        .unwrap()
        .modified()
        .unwrap();
    let output = piped(&temp, &["a.rc", "b.rc", "-"], DIRTY);
    status(&output, 0);
    assert_eq!(text(&output.stdout), formatted);
    assert!(output.stderr.is_empty(), "{output:?}");
    assert_eq!(temp.read("a.rc"), formatted);
    let after = fs::metadata(temp.0.join("b.rc"))
        .unwrap()
        .modified()
        .unwrap();
    assert_eq!(before, after);
    assert_eq!(temp.names("."), ["a.rc", "b.rc"]);
}

#[test]
fn recursive_walk_skips_hidden_directories_and_target() {
    let temp = Temp::new();
    let formatted = format_str(DIRTY).unwrap();
    temp.put("a.rc", DIRTY);
    temp.put("sub/b.rc", DIRTY);
    for dir in [
        ".hidden",
        ".cache",
        ".git",
        "target",
        "sub/.deep",
        "sub/target",
    ] {
        temp.put(format!("{dir}/bad.rc"), BROKEN);
    }
    let check = run(&temp, &["--check"]);
    status(&check, 1);
    assert_eq!(text(&check.stderr), "./a.rc\n./sub/b.rc\n");
    status(&run(&temp, &[]), 0);
    assert_eq!(temp.read("a.rc"), formatted);
    assert_eq!(temp.read("sub/b.rc"), formatted);
    assert_eq!(temp.read(".hidden/bad.rc"), BROKEN);
}

#[test]
fn explicit_hidden_and_target_roots_are_walked() {
    let temp = Temp::new();
    let formatted = format_str(DIRTY).unwrap();
    temp.put(".hidden/a.rc", DIRTY);
    temp.put(".hidden/.nested/bad.rc", BROKEN);
    temp.put("target/b.rc", DIRTY);
    status(&run(&temp, &["--check", "."]), 0);
    let check = run(&temp, &["--check", ".hidden", "target"]);
    status(&check, 1);
    assert_eq!(text(&check.stderr), ".hidden/a.rc\ntarget/b.rc\n");
    status(&run(&temp, &[".hidden"]), 0);
    assert_eq!(temp.read(".hidden/a.rc"), formatted);
    assert_eq!(temp.read("target/b.rc"), DIRTY);
    let broken = run(&temp, &[".hidden/.nested"]);
    status(&broken, 2);
    assert!(text(&broken.stderr).contains("R-SYN-001"), "{broken:?}");
}

#[test]
fn overlapping_paths_select_a_file_once() {
    let formatted = format_str(DIRTY).unwrap();
    for (name, paths, label) in [
        ("dot", ["a.rc", "./a.rc"], "./a.rc"),
        ("dir", ["dir/a.rc", "dir"], "dir/a.rc"),
        ("up", ["dir/a.rc", "dir/../dir/a.rc"], "dir/../dir/a.rc"),
    ] {
        let temp = Temp::new();
        let file = paths[0];
        temp.put(file, DIRTY);
        let check = run(&temp, &["--check", paths[0], paths[1]]);
        status(&check, 1);
        assert_eq!(text(&check.stderr), format!("{label}\n"), "{name}");
        let diff = run(&temp, &["--diff", paths[0], paths[1]]);
        status(&diff, 1);
        assert_eq!(
            text(&diff.stdout),
            unified_diff(label, DIRTY, &formatted),
            "{name}"
        );
        let stdout = run(&temp, &["--stdout", paths[0], paths[1]]);
        status(&stdout, 0);
        assert_eq!(text(&stdout.stdout), formatted, "{name}");
        assert_eq!(temp.read(file), DIRTY, "{name}");
        let rewrite = run(&temp, &[paths[0], paths[1]]);
        status(&rewrite, 0);
        assert!(rewrite.stdout.is_empty() && rewrite.stderr.is_empty());
        assert_eq!(temp.read(file), formatted, "{name}");
        status(&run(&temp, &["--check", paths[0], paths[1]]), 0);
    }
}

#[test]
fn a_missing_path_stops_the_run_before_any_write() {
    let temp = Temp::new();
    temp.put("a.rc", DIRTY);
    let output = run(&temp, &["a.rc", "missing.rc"]);
    status(&output, 2);
    assert!(output.stdout.is_empty());
    assert!(text(&output.stderr).starts_with("missing.rc: "));
    assert_eq!(temp.read("a.rc"), DIRTY);
}
