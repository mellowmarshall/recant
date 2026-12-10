#![doc = "`recant lint --diff` (#1707) previews verified rewrites as a unified diff"]
#![doc = "without editing files, and `lint`, `check` and `doctor --project` skip hidden"]
#![doc = "dot-directories unless a path names them."]

use crate::support::{Ran, Temp, recant_in};
use recant_cli::exit::Exit;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const FIXABLE: &str = "edition \"2027\"\nx: u32\ny: u32\nfn main() {\n  x += 0\n  x += y\n  x -= y\n}\n// run: [7, 3] -> [7, 3]\n";
const FIXED: &str =
    "edition \"2027\"\nx: u32\ny: u32\nfn main() {\n  \n  \n}\n// run: [7, 3] -> [7, 3]\n";
const ADVISORY: &str = "edition \"2027\"\nx: u32\ny: u32\nfn main() {\n  x += y - y\n}\n";
const MIXED: &str = "edition \"2027\"\nx: u32\ny: u32\nfn main() {\n  x += 0\n  x += y - y\n}\n";
const CLEAN: &str = "x\nprocedure main\n  x += 1\n";
const BROKEN: &str = "x\nprocedure main\n  x += \n";
const SELF_CANCEL: &str = "LINT-025 self-cancel [L1] (advisory): Subtracting a value from itself is always zero. Use two different values or replace with zero\n";

#[doc = "A scratch directory, removed with its contents when dropped."]
struct Tree(Temp);

impl Tree {
    fn new(tag: &str, files: &[(&str, &str)]) -> Self {
        let tree = Tree(Temp::new(tag));
        fs::create_dir(tree.path()).expect("scratch directory");
        for (name, src) in files {
            let path = tree.path().join(name);
            fs::create_dir_all(path.parent().expect("a parent")).expect("parent directory");
            fs::write(path, src).expect("scratch file");
        }
        tree
    }

    fn path(&self) -> &Path {
        self.0.path()
    }

    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.path().join(name)).expect("read scratch file")
    }
}

impl Drop for Tree {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(self.path());
    }
}

fn diff_of(tree: &Tree, args: &[&str]) -> Ran {
    let mut all = vec!["lint", "--diff"];
    all.extend_from_slice(args);
    recant_in(tree.path(), &all)
}

fn fix_diff() -> &'static str {
    "--- a/fix.rc\n+++ b/fix.rc\n@@ -2,8 +2,7 @@\n x: u32\n y: u32\n fn main() {\n-  x += 0\n-  x += y\n-  x -= y\n+  \n+  \n }\n // run: [7, 3] -> [7, 3]\n"
}

#[test]
fn lint_diff_previews_fixes_without_editing() {
    let tree = Tree::new("lint-diff-fix", &[("fix.rc", FIXABLE)]);
    let r = diff_of(&tree, &["fix.rc"]);
    assert_eq!(
        (r.code, r.out.as_str(), r.err.as_str()),
        (Exit::Diagnostics, fix_diff(), "")
    );
    assert_eq!(tree.read("fix.rc"), FIXABLE);
    let patched = Command::new("patch")
        .args(["-p1", "-s", "-i", "-"])
        .current_dir(tree.path())
        .stdin(fs::File::open(Temp::with("lint-diff.patch", &r.out).path()).unwrap())
        .status()
        .expect("run patch");
    assert!(patched.success());
    assert_eq!(tree.read("fix.rc"), FIXED);
    let again = diff_of(&tree, &["fix.rc"]);
    assert_eq!(
        (again.code, again.out.as_str(), again.err.as_str()),
        (Exit::Ok, "", "")
    );
}

#[test]
fn lint_diff_on_clean_and_advisory_sources() {
    let tree = Tree::new(
        "lint-diff-advisory",
        &[("clean.rc", CLEAN), ("adv.rc", ADVISORY), ("mix.rc", MIXED)],
    );
    let clean = diff_of(&tree, &["clean.rc"]);
    assert_eq!(
        (clean.code, clean.out.as_str(), clean.err.as_str()),
        (Exit::Ok, "", "")
    );
    let advisory = diff_of(&tree, &["adv.rc"]);
    assert_eq!(advisory.code, Exit::Diagnostics, "{advisory:?}");
    assert_eq!(advisory.out, "");
    assert_eq!(advisory.err, format!("adv.rc:5:8: {SELF_CANCEL}"));
    let mixed = diff_of(&tree, &["mix.rc"]);
    assert_eq!(mixed.code, Exit::Diagnostics, "{mixed:?}");
    assert_eq!(
        mixed.out,
        "--- a/mix.rc\n+++ b/mix.rc\n@@ -2,6 +2,6 @@\n x: u32\n y: u32\n fn main() {\n-  x += 0\n+  \n   x += y - y\n }\n"
    );
    assert_eq!(mixed.err, format!("mix.rc:6:8: {SELF_CANCEL}"));
    assert_eq!(tree.read("mix.rc"), MIXED);
}

#[test]
fn lint_diff_respects_rule_filters_order_and_errors() {
    let tree = Tree::new(
        "lint-diff-filters",
        &[("fix.rc", FIXABLE), ("b/bad.rc", BROKEN), ("mix.rc", MIXED)],
    );
    let excluded = diff_of(&tree, &["--exclude", "zero-update,inverse-pair", "fix.rc"]);
    assert_eq!(
        (excluded.code, excluded.out.as_str(), excluded.err.as_str()),
        (Exit::Ok, "", "")
    );
    let only = diff_of(&tree, &["--rule", "zero-update", "fix.rc"]);
    assert_eq!(only.code, Exit::Diagnostics, "{only:?}");
    assert!(
        only.out.starts_with("--- a/fix.rc\n+++ b/fix.rc\n"),
        "{only:?}"
    );
    assert!(
        only.out.contains("-  x += 0\n") && !only.out.contains("-  x += y\n"),
        "{only:?}"
    );
    assert_eq!(only.err, "");
    let all = diff_of(&tree, &["mix.rc", "b", "fix.rc"]);
    assert_eq!(all.code, Exit::Diagnostics, "{all:?}");
    let first = all.out.find("--- a/fix.rc").expect("fix.rc diff");
    let second = all.out.find("--- a/mix.rc").expect("mix.rc diff");
    assert!(first < second, "{all:?}");
    assert!(all.out.starts_with(fix_diff()), "{all:?}");
    assert!(all.err.contains("b/bad.rc:3:7: R-SYN-001"), "{all:?}");
    assert!(
        all.err.ends_with(&format!("mix.rc:6:8: {SELF_CANCEL}")),
        "{all:?}"
    );
    assert_eq!(
        (tree.read("fix.rc"), tree.read("mix.rc")),
        (FIXABLE.into(), MIXED.into())
    );
}

#[cfg(unix)]
#[test]
fn lint_diff_reads_read_only_files() {
    use std::os::unix::fs::PermissionsExt;
    let tree = Tree::new("lint-diff-readonly", &[("fix.rc", FIXABLE)]);
    let path = tree.path().join("fix.rc");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o444)).unwrap();
    let r = diff_of(&tree, &["fix.rc"]);
    let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
    fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
    assert_eq!(
        (r.code, r.out.as_str(), r.err.as_str()),
        (Exit::Diagnostics, fix_diff(), "")
    );
    assert_eq!((mode, tree.read("fix.rc")), (0o444, FIXABLE.into()));
}

#[test]
fn lint_diff_conflicts_are_usage_errors() {
    let tree = Tree::new("lint-diff-conflicts", &[("fix.rc", FIXABLE)]);
    for (flags, message) in [
        (vec!["--fix"], "--diff and --fix cannot be combined"),
        (
            vec!["--json"],
            "--diff cannot be combined with --json or --format",
        ),
        (
            vec!["--format", "human"],
            "--diff cannot be combined with --json or --format",
        ),
        (
            vec!["--format", "json"],
            "--diff cannot be combined with --json or --format",
        ),
        (
            vec!["--format", "sarif"],
            "--diff cannot be combined with --json or --format",
        ),
    ] {
        let mut args = flags.clone();
        args.push("fix.rc");
        let r = diff_of(&tree, &args);
        assert_eq!(
            (r.code, r.out.as_str()),
            (Exit::Usage, ""),
            "{flags:?}: {r:?}"
        );
        assert!(r.err.contains(message), "{flags:?}: {r:?}");
    }
    assert_eq!(tree.read("fix.rc"), FIXABLE);
}

fn project() -> Tree {
    Tree::new(
        "lint-diff-dotdirs",
        &[
            ("recant.toml", "[package]\nname = 'app'\nversion = '1'\n"),
            ("src/main.rc", CLEAN),
            (".hidden/bad.rc", BROKEN),
            (".jj/bad.rc", BROKEN),
            (".worktrees/w/bad.rc", BROKEN),
        ],
    )
}

fn sources(dir: &Path) -> String {
    let path: PathBuf = dir.to_path_buf();
    let r = recant_in(
        dir,
        &["doctor", "--project", path.to_str().unwrap(), "--json"],
    );
    let code = "import json,sys\ns=json.load(sys.stdin)\nprint([c for c in s['checks'] if c['name']=='sources'][0]['version'])";
    let out = Command::new("python3")
        .args(["-I", "-c", code])
        .stdin(fs::File::open(Temp::with("doctor.json", &r.out).path()).unwrap())
        .output()
        .unwrap();
    assert!(out.status.success(), "{r:?}");
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn lint_check_and_doctor_skip_hidden_dot_directories() {
    let tree = project();
    let dir = tree.path();
    let lint = recant_in(dir, &["lint", "."]);
    assert_eq!((lint.code, lint.err.as_str()), (Exit::Ok, ""), "{lint:?}");
    assert_eq!(lint.out, "1 files, 0 unfixed lints, 0 fixed\n");
    let check = recant_in(dir, &["check", "."]);
    assert_eq!(check.code, Exit::Ok, "{check:?}");
    assert!(
        check.out.contains("Checked 1 file: 1 ok, 0 failed"),
        "{check:?}"
    );
    let diff = recant_in(dir, &["lint", "--diff", "."]);
    assert_eq!(
        (diff.code, diff.out.as_str(), diff.err.as_str()),
        (Exit::Ok, "", "")
    );
    assert_eq!(sources(dir), "1 .rc file\n");
    for hidden in [".hidden", ".jj", ".worktrees"] {
        for command in ["lint", "check"] {
            let r = recant_in(dir, &[command, hidden]);
            assert_eq!(r.code, Exit::Diagnostics, "{command} {hidden}: {r:?}");
            assert!(
                r.err.contains("bad.rc:3:7: R-SYN-001"),
                "{command} {hidden}: {r:?}"
            );
        }
    }
}

#[test]
fn lint_completions_and_man_list_diff() {
    let tree = Tree::new("lint-diff-help", &[]);
    for (shell, want) in [
        ("bash", "--fix --diff --json"),
        ("zsh", "'--diff[Print a unified diff"),
        ("fish", "subcommand_from lint' -l diff"),
    ] {
        let r = recant_in(tree.path(), &["completions", shell]);
        assert_eq!(r.code, Exit::Ok, "{r:?}");
        assert!(r.out.contains(want), "{shell}: {}", r.out);
    }
    let man = recant_in(tree.path(), &["man", "recant"]);
    assert_eq!(man.code, Exit::Ok, "{man:?}");
    let text = man.out.replace("\\-", "-");
    assert!(text.contains("verified lint rewrites (lint)"), "{text}");
    let help = recant_in(tree.path(), &["lint", "--help"]);
    assert_eq!(help.code, Exit::Ok, "{help:?}");
    assert!(
        help.out.contains("recant lint [--fix | --diff]"),
        "{help:?}"
    );
}
