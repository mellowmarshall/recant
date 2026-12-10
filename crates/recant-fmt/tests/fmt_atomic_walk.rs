#![doc = "The formatter binary's all-or-nothing runs, hidden directory skips, and path deduplication."]

use recant_fmt::{format_str, unified_diff};
use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

const DIRTY: &str = "edition \"2027\"\nx:u32\nfn main(){\n  x+=1\n}\n";
const BROKEN: &str = "edition \"2027\"\nfn main() { if }\n";

struct Temp(PathBuf);

impl Temp {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "recant-fmt-atomic-walk-{name}-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn put(&self, name: &str, source: &str) {
        let path = self.0.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, source).unwrap();
    }

    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.0.join(name)).unwrap()
    }

    fn names(&self, dir: &str) -> Vec<String> {
        let mut names: Vec<_> = fs::read_dir(self.0.join(dir))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn piped(temp: &Temp, args: &[&str], source: &str) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_recant-fmt"))
        .args(args)
        .current_dir(&temp.0)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let _ = child.stdin.take().unwrap().write_all(source.as_bytes());
    child.wait_with_output().unwrap()
}

fn run(temp: &Temp, args: &[&str]) -> Output {
    piped(temp, args, "")
}

#[track_caller]
fn status(output: &Output, code: i32) {
    assert_eq!(output.status.code(), Some(code), "{output:?}");
}

fn text(bytes: &[u8]) -> &str {
    std::str::from_utf8(bytes).unwrap()
}

#[test]
fn a_broken_file_stops_every_mode_before_any_write() {
    for (name, flags, paths) in [
        ("rewrite", &[][..], &["a.rc", "broken.rc"][..]),
        ("stdout", &["--stdout"][..], &["a.rc", "broken.rc"][..]),
        ("diff", &["--diff"][..], &["a.rc", "broken.rc"][..]),
        ("check", &["--check"][..], &["a.rc", "broken.rc"][..]),
        ("dir", &[][..], &["."][..]),
    ] {
        let temp = Temp::new(&format!("broken-{name}"));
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
    let temp = Temp::new("all-errors");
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
        let temp = Temp::new(&format!("stdin-{name}"));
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
    let temp = Temp::new("clean");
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
    let temp = Temp::new("hidden");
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
        temp.put(&format!("{dir}/bad.rc"), BROKEN);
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
    let temp = Temp::new("explicit");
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
        let temp = Temp::new(&format!("overlap-{name}"));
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
    let temp = Temp::new("missing");
    temp.put("a.rc", DIRTY);
    let output = run(&temp, &["a.rc", "missing.rc"]);
    status(&output, 2);
    assert!(output.stdout.is_empty());
    assert!(text(&output.stderr).starts_with("missing.rc: "));
    assert_eq!(temp.read("a.rc"), DIRTY);
}
