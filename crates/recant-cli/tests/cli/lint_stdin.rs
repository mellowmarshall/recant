#![doc = "`recant lint -` (#1758) lints one source from standard input,"]
#![doc = "`--stdin-filepath PATH` names it and resolves its imports, `-- -` is a file"]
#![doc = "named `-`, and `--fix` refuses a read-only file before it writes anything."]

use crate::support::{Temp, recant_in};
use recant_cli::exit::Exit;
use std::fs;
use std::path::Path;
use std::process::Command;

const FIXABLE: &str = "edition \"2027\"\nx: u32\ny: u32\nfn main() {\n  x += 0\n  x += y\n  x -= y\n}\n// run: [7, 3] -> [7, 3]\n";
const MIXED: &str = "edition \"2027\"\nx: u32\ny: u32\nfn main() {\n  x += 0\n  x += y - y\n}\n";
const CLEAN: &str = "x\nprocedure main\n  x += 1\n";
const BROKEN: &str = "x\nprocedure main\n  x += \n";
const LIB: &str = "edition \"2027\"\nconst fn two() -> u32 { 2 }\n";
const IMPORTER: &str = "edition \"2027\"\nimport \"lib.rc\" as lib\nconst N: u32 = lib::two()\nx: u32\nfn main() {\n  x += N\n  x += 0\n}\n";
const SELF_CANCEL: &str = "LINT-025 self-cancel [L1] (advisory): Subtracting a value from itself is always zero. Use two different values or replace with zero\n";

#[doc = "A scratch directory; dropping it makes every entry writable, then removes it."]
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

    fn names(&self) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(self.path())
            .expect("scratch directory")
            .map(|e| e.expect("entry").file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }
}

fn writable(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let Ok(meta) = fs::symlink_metadata(path) else {
            return;
        };
        if meta.file_type().is_symlink() {
            return;
        }
        let dir = meta.is_dir();
        let mode = if dir { 0o755 } else { 0o644 };
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(mode));
        if dir && let Ok(entries) = fs::read_dir(path) {
            for entry in entries.flatten() {
                writable(&entry.path());
            }
        }
    }
    #[cfg(not(unix))]
    let _ = path;
}

impl Drop for Tree {
    fn drop(&mut self) {
        writable(self.path());
        let _ = fs::remove_dir_all(self.path());
    }
}

#[doc = "What `recant lint ARGS` gave in `dir` with `input` as its standard input."]
struct Piped {
    code: Option<i32>,
    out: String,
    err: String,
}

impl Piped {
    fn is(&self, exit: Exit) -> bool {
        self.code == Some(exit as i32)
    }

    fn show(&self) -> String {
        format!("{:?}\n{}\n{}", self.code, self.out, self.err)
    }
}

fn lint(tree: &Tree, args: &[&str], input: &str) -> Piped {
    let source = Temp::with("lint-stdin-input", input);
    let o = Command::new(env!("CARGO_BIN_EXE_recant"))
        .arg("lint")
        .args(args)
        .current_dir(tree.path())
        .stdin(fs::File::open(source.path()).expect("stdin file"))
        .output()
        .expect("the binary runs");
    Piped {
        code: o.status.code(),
        out: String::from_utf8(o.stdout).expect("UTF-8"),
        err: String::from_utf8(o.stderr).expect("UTF-8"),
    }
}

fn json(text: &str, assertions: &str) {
    let file = Temp::with("lint-stdin.json", text);
    let parsed = Command::new("python3")
        .args([
            "-I",
            "-c",
            &format!("import json,sys\ns=json.load(sys.stdin)\n{assertions}"),
        ])
        .stdin(fs::File::open(file.path()).expect("JSON file"))
        .output()
        .expect("python3 runs");
    assert!(
        parsed.status.success(),
        "{text}\n{}",
        String::from_utf8_lossy(&parsed.stderr)
    );
}

fn diff_of(name: &str) -> String {
    format!(
        "--- a/{name}\n+++ b/{name}\n@@ -2,8 +2,7 @@\n x: u32\n y: u32\n fn main() {{\n-  x += 0\n-  x += y\n-  x -= y\n+  \n+  \n }}\n // run: [7, 3] -> [7, 3]\n"
    )
}

#[test]
fn lint_stdin_reports_in_human_json_and_sarif() {
    let tree = Tree::new("lint-stdin-formats", &[]);
    let clean = lint(&tree, &["-"], CLEAN);
    assert!(clean.is(Exit::Ok), "{}", clean.show());
    assert_eq!(
        (clean.out.as_str(), clean.err.as_str()),
        ("1 files, 0 unfixed lints, 0 fixed\n", "")
    );
    let clean = lint(&tree, &["-", "--json"], CLEAN);
    assert!(clean.is(Exit::Ok), "{}", clean.show());
    json(
        &clean.out,
        "assert s['ok'] and s['files'] == 1 and s['lints'] == []",
    );
    let clean = lint(&tree, &["--format", "sarif", "-"], CLEAN);
    assert!(clean.is(Exit::Ok), "{}", clean.show());
    json(&clean.out, "assert s['runs'][0]['results'] == []");

    let human = lint(&tree, &["-"], FIXABLE);
    assert!(human.is(Exit::Diagnostics), "{}", human.show());
    assert!(
        human.out.starts_with("-:5:3: LINT-007 zero-update "),
        "{}",
        human.show()
    );
    assert!(
        human.out.ends_with("1 files, 2 unfixed lints, 0 fixed\n"),
        "{}",
        human.show()
    );
    let found = lint(&tree, &["--json", "-"], FIXABLE);
    assert!(found.is(Exit::Diagnostics), "{}", found.show());
    json(
        &found.out,
        "assert not s['ok'] and s['files'] == 1 and s['fixed_count'] == 0\nassert [(i['file'], i['code']) for i in s['lints']] == [('-', 'LINT-007'), ('-', 'LINT-008')]",
    );
    let sarif = lint(&tree, &["-", "--format", "sarif"], FIXABLE);
    assert!(sarif.is(Exit::Diagnostics), "{}", sarif.show());
    json(
        &sarif.out,
        "r = s['runs'][0]['results']\nassert [i['ruleId'] for i in r] == ['LINT-007', 'LINT-008']\nassert {i['locations'][0]['physicalLocation']['artifactLocation']['uri'] for i in r} == {'-'}",
    );
    let broken = lint(&tree, &["-"], BROKEN);
    assert!(broken.is(Exit::Diagnostics), "{}", broken.show());
    assert!(broken.err.contains("-:3:7: R-SYN-001"), "{}", broken.show());
    assert_eq!(tree.names(), Vec::<String>::new());
}

#[test]
fn lint_stdin_diff_previews_fixes_and_keeps_unfixable_lints_on_stderr() {
    let tree = Tree::new("lint-stdin-diff", &[]);
    let fix = lint(&tree, &["-", "--diff"], FIXABLE);
    assert!(fix.is(Exit::Diagnostics), "{}", fix.show());
    assert_eq!((fix.out, fix.err.as_str()), (diff_of("-"), ""));
    let clean = lint(&tree, &["--diff", "-"], CLEAN);
    assert!(clean.is(Exit::Ok), "{}", clean.show());
    assert_eq!((clean.out.as_str(), clean.err.as_str()), ("", ""));
    let mixed = lint(&tree, &["--diff", "-"], MIXED);
    assert!(mixed.is(Exit::Diagnostics), "{}", mixed.show());
    assert_eq!(
        mixed.out,
        "--- a/-\n+++ b/-\n@@ -2,6 +2,6 @@\n x: u32\n y: u32\n fn main() {\n-  x += 0\n+  \n   x += y - y\n }\n"
    );
    assert_eq!(mixed.err, format!("-:6:8: {SELF_CANCEL}"));
    assert_eq!(tree.names(), Vec::<String>::new());
}

#[test]
fn lint_stdin_filepath_names_stdin_and_resolves_its_imports() {
    let tree = Tree::new("lint-stdin-filepath", &[("dir/lib.rc", LIB)]);
    let named = ["-", "--stdin-filepath", "dir/virtual.rc"];
    let human = lint(&tree, &named, IMPORTER);
    assert!(human.is(Exit::Diagnostics), "{}", human.show());
    assert!(
        human
            .out
            .starts_with("dir/virtual.rc:7:3: LINT-007 zero-update "),
        "{}",
        human.show()
    );
    assert_eq!(human.err, "");
    let found = lint(
        &tree,
        &["--stdin-filepath", "dir/virtual.rc", "--json", "-"],
        IMPORTER,
    );
    assert!(found.is(Exit::Diagnostics), "{}", found.show());
    json(
        &found.out,
        "assert s['files'] == 1 and [(i['file'], i['code'], i['line']) for i in s['lints']] == [('dir/virtual.rc', 'LINT-007', 7)]",
    );
    let sarif = lint(
        &tree,
        &[
            "-",
            "--stdin-filepath",
            "dir/virtual.rc",
            "--format",
            "sarif",
        ],
        IMPORTER,
    );
    assert!(sarif.is(Exit::Diagnostics), "{}", sarif.show());
    json(
        &sarif.out,
        "r, = s['runs'][0]['results']\nassert r['locations'][0]['physicalLocation']['artifactLocation']['uri'] == 'dir/virtual.rc'",
    );
    let diff = lint(
        &tree,
        &["--diff", "-", "--stdin-filepath", "dir/virtual.rc"],
        IMPORTER,
    );
    assert!(diff.is(Exit::Diagnostics), "{}", diff.show());
    assert!(
        diff.out
            .starts_with("--- a/dir/virtual.rc\n+++ b/dir/virtual.rc\n@@ "),
        "{}",
        diff.show()
    );
    assert!(diff.out.contains("-  x += 0\n"), "{}", diff.show());
    assert_eq!(diff.err, "");

    let absolute = tree.path().join("dir/virtual.rc");
    let absolute = absolute.to_str().expect("UTF-8");
    let outside = Tree::new("lint-stdin-filepath-cwd", &[]);
    let found = lint(
        &outside,
        &["-", "--stdin-filepath", absolute, "--json"],
        IMPORTER,
    );
    assert!(found.is(Exit::Diagnostics), "{}", found.show());
    let file = Temp::with("lint-stdin-absolute.txt", absolute);
    json(
        &found.out,
        &format!(
            "assert [i['file'] for i in s['lints']] == [open({:?}).read()]",
            file.path()
        ),
    );
    let unnamed = lint(&tree, &["-"], IMPORTER);
    assert!(unnamed.is(Exit::Diagnostics), "{}", unnamed.show());
    assert!(
        unnamed.err.starts_with("-:2:") && !unnamed.out.contains("LINT-"),
        "{}",
        unnamed.show()
    );
    assert_eq!(tree.names(), ["dir"]);
    assert!(!tree.path().join("dir/virtual.rc").exists());
}

#[test]
fn lint_stdin_with_files_lints_both_in_a_fixed_order() {
    let tree = Tree::new(
        "lint-stdin-mixed",
        &[("file.rc", FIXABLE), ("other.rc", CLEAN)],
    );
    for args in [["-", "file.rc", "--json"], ["file.rc", "-", "--json"]] {
        let both = lint(&tree, &args, MIXED);
        assert!(both.is(Exit::Diagnostics), "{}", both.show());
        json(
            &both.out,
            "assert s['files'] == 2\nassert [(i['file'], i['code']) for i in s['lints']] == [('-', 'LINT-007'), ('-', 'LINT-025'), ('file.rc', 'LINT-007'), ('file.rc', 'LINT-008')]",
        );
    }
    let named = lint(
        &tree,
        &["-", ".", "--stdin-filepath", "zz/virtual.rc", "--json"],
        MIXED,
    );
    json(
        &named.out,
        "assert s['files'] == 3 and [i['file'] for i in s['lints']] == ['./file.rc', './file.rc', 'zz/virtual.rc', 'zz/virtual.rc']",
    );
    for args in [["--diff", "-", "file.rc"], ["--diff", "file.rc", "-"]] {
        let diff = lint(&tree, &args, FIXABLE);
        assert!(diff.is(Exit::Diagnostics), "{}", diff.show());
        assert_eq!(diff.out, diff_of("file.rc") + &diff_of("-"));
    }
    assert_eq!(tree.read("file.rc"), FIXABLE);
    let fixed = lint(&tree, &["--fix", "file.rc"], BROKEN);
    assert!(fixed.is(Exit::Ok), "{}", fixed.show());
    assert_ne!(tree.read("file.rc"), FIXABLE);
}

#[test]
fn lint_dash_after_the_terminator_is_a_file_named_dash() {
    let tree = Tree::new("lint-stdin-literal", &[]);
    let missing = lint(&tree, &["--", "-"], FIXABLE);
    assert!(missing.is(Exit::Usage), "{}", missing.show());
    assert_eq!(missing.out, "");
    assert!(
        missing.err.starts_with("recant: -: ") && missing.err.contains("No such file"),
        "{}",
        missing.show()
    );
    fs::write(tree.path().join("-"), FIXABLE).expect("a file named -");
    let literal = lint(&tree, &["--", "-"], FIXABLE);
    assert!(literal.is(Exit::Usage), "{}", literal.show());
    assert_eq!(
        (literal.out.as_str(), literal.err.as_str()),
        ("", "recant: -: expected a .rc file or directory\n")
    );
    let both = lint(&tree, &["-", "--", "-"], FIXABLE);
    assert!(both.is(Exit::Usage), "{}", both.show());
    assert_eq!(
        (both.out.as_str(), both.err.as_str()),
        ("", "recant: -: expected a .rc file or directory\n")
    );
    let flag = lint(&tree, &["-", "--", "--stdin-filepath"], FIXABLE);
    assert!(flag.is(Exit::Usage), "{}", flag.show());
    assert!(
        flag.err.starts_with("recant: --stdin-filepath: "),
        "{}",
        flag.show()
    );
    fs::remove_file(tree.path().join("-")).expect("remove the file named -");
    fs::create_dir(tree.path().join("-")).expect("a directory named -");
    fs::write(tree.path().join("-/in.rc"), CLEAN).expect("a file in -");
    let both = lint(&tree, &["--json", "-", "--", "-"], FIXABLE);
    assert!(both.is(Exit::Diagnostics), "{}", both.show());
    json(
        &both.out,
        "assert s['files'] == 2 and {i['file'] for i in s['lints']} == {'-'}",
    );
}

#[test]
fn lint_stdin_conflicts_are_usage_errors() {
    let tree = Tree::new("lint-stdin-usage", &[("foo.rc", FIXABLE)]);
    for (args, want) in [
        (
            vec!["--fix", "-"],
            "--fix cannot be combined with stdin `-`",
        ),
        (
            vec!["-", "foo.rc", "--fix"],
            "--fix cannot be combined with stdin `-`",
        ),
        (vec!["--stdin-filepath", "foo.rc"], "no input path"),
        (
            vec!["--stdin-filepath", "virtual.rc", "foo.rc"],
            "--stdin-filepath requires stdin `-`",
        ),
        (
            vec!["--stdin-filepath", "virtual.rc", "--", "-"],
            "--stdin-filepath requires stdin `-`",
        ),
        (
            vec!["--stdin-filepath", "", "-"],
            "--stdin-filepath needs a non-empty PATH",
        ),
        (
            vec!["-", "--stdin-filepath"],
            "`--stdin-filepath` needs a value",
        ),
        (
            vec!["-", "--stdin-filepath", "a.rc", "--stdin-filepath", "b.rc"],
            "`--stdin-filepath` is given twice",
        ),
        (vec!["-", "-"], "stdin `-` cannot be given twice"),
        (vec!["-", "foo.rc", "-"], "stdin `-` cannot be given twice"),
    ] {
        let r = lint(&tree, &args, FIXABLE);
        assert!(r.is(Exit::Usage), "{args:?}: {}", r.show());
        assert_eq!(r.out, "", "{args:?}");
        assert!(r.err.contains(want), "{args:?}: {}", r.show());
    }
    assert_eq!(tree.read("foo.rc"), FIXABLE);
    assert_eq!(tree.names(), ["foo.rc"]);
}

#[cfg(unix)]
#[test]
fn lint_fix_refuses_a_read_only_file_before_writing() {
    use std::os::unix::fs::PermissionsExt;
    let tree = Tree::new(
        "lint-stdin-readonly",
        &[("readonly.rc", FIXABLE), ("writable.rc", FIXABLE)],
    );
    let path = tree.path().join("readonly.rc");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o444)).expect("read-only");
    let r = lint(&tree, &["--fix", "readonly.rc"], "");
    assert!(r.is(Exit::Io), "{}", r.show());
    assert_eq!(r.out, "");
    assert!(
        r.err.starts_with("recant: readonly.rc: ")
            && (r.err.contains("read-only") || r.err.contains("Permission denied")),
        "{}",
        r.show()
    );
    let mode = fs::metadata(&path).expect("metadata").permissions().mode() & 0o777;
    assert_eq!((mode, tree.read("readonly.rc")), (0o444, FIXABLE.into()));
    assert_eq!(tree.names(), ["readonly.rc", "writable.rc"]);
    let diff = lint(&tree, &["--diff", "readonly.rc"], "");
    assert!(diff.is(Exit::Diagnostics), "{}", diff.show());
    assert_eq!(diff.out, diff_of("readonly.rc"));
    let fixed = lint(&tree, &["--fix", "writable.rc"], "");
    assert!(fixed.is(Exit::Ok), "{}", fixed.show());
    assert_ne!(tree.read("writable.rc"), FIXABLE);
    assert_eq!(tree.names(), ["readonly.rc", "writable.rc"]);
}

#[test]
fn lint_help_man_and_completions_list_stdin() {
    let tree = Tree::new("lint-stdin-help", &[]);
    for args in [vec!["--help"], vec!["lint", "--help"]] {
        let help = recant_in(tree.path(), &args);
        assert_eq!(help.code, Exit::Ok, "{help:?}");
        for want in [
            "[--stdin-filepath PATH] PATH|-...",
            "- reads one source from stdin",
        ] {
            assert!(help.out.contains(want), "{args:?}: {}", help.out);
        }
    }
    let man = recant_in(tree.path(), &["man", "recant"]);
    assert_eq!((man.code, man.err.as_str()), (Exit::Ok, ""), "{man:?}");
    let text = man.out.replace("\\-", "-");
    for want in [
        "Passing - instead of a path reads one source from standard input",
        ".BI --stdin-filepath \" PATH\"\nnames standard input in the output",
        "Name stdin (-) in fmt diagnostics, diffs and JSON (also lint",
    ] {
        assert!(text.contains(want), "{want}: {text}");
    }
    for (shell, want) in [
        ("bash", "--params --stdin-filepath"),
        ("zsh", "'--stdin-filepath[Name stdin (-)"),
        ("fish", "subcommand_from lint' -l stdin-filepath -r -d "),
    ] {
        let r = recant_in(tree.path(), &["completions", shell]);
        assert_eq!(r.code, Exit::Ok, "{r:?}");
        assert!(r.out.contains(want), "{shell}: {}", r.out);
    }
}

#[test]
fn lint_stdin_tree_drop_removes_nested_dirs_and_readonly_files() {
    let tree = Tree::new(
        "lint-stdin-drop-clean",
        &[
            ("dir/sub/lib.rc", LIB),
            ("dir/ro.rc", FIXABLE),
            ("dir/rodir/nested.rc", CLEAN),
        ],
    );
    let root = tree.path().to_path_buf();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(root.join("dir/ro.rc"), fs::Permissions::from_mode(0o444))
            .expect("read-only file");
        fs::set_permissions(
            root.join("dir/rodir/nested.rc"),
            fs::Permissions::from_mode(0o444),
        )
        .expect("read-only nested file");
        fs::set_permissions(root.join("dir/rodir"), fs::Permissions::from_mode(0o555))
            .expect("read-only dir");
    }
    drop(tree);
    assert!(
        !root.exists(),
        "Tree::drop left scratch directory behind: {}",
        root.display()
    );
}

const VALID_MANIFEST: &str = "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2027\"\n\n[dependencies]\npkg = { path = \"vendor\" }\n";
const VENDOR_LEAF: &str = "edition \"2027\"\nconst fn bump() -> u32 { 1 }\n";
const VENDOR_LIB: &str = "edition \"2027\"\nimport \"leaf.rc\" as leaf\nstruct Boxed { v: u32 }\nconst STEP: u32 = leaf::bump()\n";
const BUDGET_NAMED_FIXABLE: &str = "edition \"2027\"\nimport \"pkg/lib.rc\" as pkg\nb: pkg::Boxed\n#[budget(data <= 40)]\nfn main() {\n  b.v += 0\n  if b.v == 0 {\n    skip\n  }\n  b.v += pkg::STEP\n}\n// run: { b.v = 4 } -> { b.v = 5 }\n";
const SECOND_FIXABLE: &str = "edition \"2027\"\nimport \"pkg/lib.rc\" as pkg\nb: pkg::Boxed\nfn main() {\n  b.v += 0\n  b.v += pkg::STEP\n}\n";
const LIB_WITH_NAMED_RUN: &str = "edition \"2027\"\nimport \"pkg/lib.rc\" as pkg\nb: pkg::Boxed\nfn helper() {\n  b.v += 0\n  b.v += pkg::STEP\n}\n// run: { b.v = 4 } -> { b.v = 5 }\n";

#[test]
fn lint_fix_with_budget_imports_and_named_runs_preserves_behavior() {
    let tree = Tree::new(
        "lint-budget-named",
        &[
            ("recant.toml", VALID_MANIFEST),
            ("vendor/leaf.rc", VENDOR_LEAF),
            ("vendor/lib.rc", VENDOR_LIB),
            ("main.rc", BUDGET_NAMED_FIXABLE),
            ("second.rc", SECOND_FIXABLE),
            ("lib_named.rc", LIB_WITH_NAMED_RUN),
        ],
    );
    let diff = lint(&tree, &["--diff", "main.rc"], "");
    assert!(diff.is(Exit::Diagnostics), "{}", diff.show());
    assert!(diff.out.contains("-  b.v += 0\n"), "{}", diff.show());
    assert!(diff.out.contains("-    skip\n"), "{}", diff.show());
    assert_eq!(diff.err, "", "{}", diff.show());

    let fixed = lint(&tree, &["--fix", "main.rc"], "");
    assert!(fixed.is(Exit::Ok), "{}", fixed.show());
    let updated = tree.read("main.rc");
    assert!(!updated.contains("b.v += 0"), "{updated}");
    assert!(updated.contains("b.v += pkg::STEP"), "{updated}");
    assert!(
        updated.contains("// run: { b.v = 4 } -> { b.v = 5 }"),
        "{updated}"
    );

    let lib_fix = lint(&tree, &["--fix", "lib_named.rc"], "");
    assert!(lib_fix.is(Exit::Diagnostics), "{}", lib_fix.show());
    assert_eq!(tree.read("lib_named.rc"), LIB_WITH_NAMED_RUN);

    let multi = lint(&tree, &["--json", "main.rc", "second.rc"], "");
    assert!(multi.is(Exit::Diagnostics), "{}", multi.show());
    json(
        &multi.out,
        "assert s['files'] == 2\nassert [(i['file'], i['code']) for i in s['lints']] == [('second.rc', 'LINT-007')]",
    );
}

#[test]
fn lint_fix_invalidates_cached_dependency_after_rewriting_it() {
    let dep = "edition \"2027\"\nfn step(x: &mut u32) {\n  x += 0\n  x += 1\n}\n";
    let user = "edition \"2027\"\nimport \"a_dep.rc\" as dep\nx: u32\nfn main() {\n  cant dep::step(&mut x)\n}\n";
    let tree = Tree::new(
        "lint-invalidate-dep",
        &[("0_first.rc", user), ("a_dep.rc", dep), ("b_last.rc", user)],
    );
    let fixed = lint(&tree, &["--fix", "0_first.rc", "a_dep.rc", "b_last.rc"], "");
    assert!(fixed.is(Exit::Ok), "{}", fixed.show());
    let updated_dep = tree.read("a_dep.rc");
    assert!(!updated_dep.contains("x += 0"), "{updated_dep}");
    assert!(updated_dep.contains("x += 1"), "{updated_dep}");
}

#[cfg(unix)]
fn mkfifo(path: &Path) {
    let status = Command::new("mkfifo")
        .arg(path)
        .status()
        .expect("mkfifo runs");
    assert!(status.success(), "mkfifo failed for {}", path.display());
}

#[cfg(unix)]
fn write_fifo_bounded(
    fifo: &Path,
    data: &[u8],
    child: &mut std::process::Child,
) -> Result<(), String> {
    use std::io::Write;
    use std::sync::mpsc;
    use std::time::Duration;

    let path = fifo.to_path_buf();
    let payload = data.to_vec();
    let (tx, rx) = mpsc::channel();
    let handle = std::thread::spawn(recant_meter::carry(move || {
        let res = (|| -> std::io::Result<()> {
            let mut file = fs::OpenOptions::new().write(true).open(&path)?;
            file.write_all(&payload)?;
            Ok(())
        })();
        let _ = tx.send(res.map_err(|e| e.to_string()));
    }));
    match rx.recv_timeout(Duration::from_secs(5)) {
        Ok(res) => {
            let _ = handle.join();
            res
        }
        Err(_) => {
            let _ = child.kill();
            let _ = child.wait();
            let _drain = fs::OpenOptions::new().read(true).write(true).open(fifo);
            let _ = handle.join();
            Err(format!("timed out feeding FIFO {}", fifo.display()))
        }
    }
}

#[cfg(unix)]
#[test]
fn lint_fifo_probes_open_manifest_and_dependency_once() {
    use std::process::Stdio;

    let tree = Tree::new(
        "lint-fifo-budget-diff",
        &[("main.rc", BUDGET_NAMED_FIXABLE)],
    );
    fs::create_dir_all(tree.path().join("vendor")).expect("vendor dir");
    let manifest_fifo = tree.path().join("recant.toml");
    mkfifo(&manifest_fifo);
    let dep_fifo = tree.path().join("vendor/lib.rc");
    mkfifo(&dep_fifo);
    let leaf_fifo = tree.path().join("vendor/leaf.rc");
    mkfifo(&leaf_fifo);

    let mut child = Command::new(env!("CARGO_BIN_EXE_recant"))
        .args(["lint", "--diff", "main.rc"])
        .current_dir(tree.path())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn recant lint --diff");

    write_fifo_bounded(&manifest_fifo, VALID_MANIFEST.as_bytes(), &mut child)
        .expect("feed manifest FIFO once");
    fs::remove_file(&manifest_fifo).expect("remove manifest FIFO");
    fs::write(&manifest_fifo, "[broken]\n").expect("replace manifest with malformed file");

    write_fifo_bounded(&dep_fifo, VENDOR_LIB.as_bytes(), &mut child).expect("feed dep FIFO once");
    fs::remove_file(&dep_fifo).expect("remove dep FIFO");
    fs::write(&dep_fifo, "broken syntax").expect("replace dep with invalid syntax");

    write_fifo_bounded(&leaf_fifo, VENDOR_LEAF.as_bytes(), &mut child)
        .expect("feed leaf FIFO once");

    let out = child.wait_with_output().expect("wait recant lint --diff");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(
        out.status.code(),
        Some(Exit::Diagnostics as i32),
        "stdout={stdout}\nstderr={stderr}"
    );
    assert!(stdout.contains("-  b.v += 0\n"), "stdout={stdout}");
    assert!(stdout.contains("-    skip\n"), "stdout={stdout}");
    assert_eq!(stderr, "", "stderr={stderr}");

    let multi = Tree::new(
        "lint-fifo-multi-valid",
        &[("a.rc", SECOND_FIXABLE), ("b.rc", SECOND_FIXABLE)],
    );
    fs::create_dir_all(multi.path().join("vendor")).expect("vendor dir");
    let m_fifo = multi.path().join("recant.toml");
    mkfifo(&m_fifo);
    let d_fifo = multi.path().join("vendor/lib.rc");
    mkfifo(&d_fifo);
    let l_fifo = multi.path().join("vendor/leaf.rc");
    mkfifo(&l_fifo);

    let mut child = Command::new(env!("CARGO_BIN_EXE_recant"))
        .args(["lint", "--json", "a.rc", "b.rc"])
        .current_dir(multi.path())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn recant lint multi");

    write_fifo_bounded(&m_fifo, VALID_MANIFEST.as_bytes(), &mut child)
        .expect("feed multi manifest FIFO once");
    fs::remove_file(&m_fifo).expect("remove multi manifest FIFO");
    fs::write(&m_fifo, "[broken]\n").expect("replace multi manifest");

    write_fifo_bounded(&d_fifo, VENDOR_LIB.as_bytes(), &mut child)
        .expect("feed multi dep FIFO once");
    fs::remove_file(&d_fifo).expect("remove multi dep FIFO");
    fs::write(&d_fifo, "broken syntax").expect("replace multi dep");

    write_fifo_bounded(&l_fifo, VENDOR_LEAF.as_bytes(), &mut child)
        .expect("feed multi leaf FIFO once");

    let out = child.wait_with_output().expect("wait recant lint multi");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(
        out.status.code(),
        Some(Exit::Diagnostics as i32),
        "stdout={stdout}\nstderr={stderr}"
    );
    assert_eq!(stderr, "", "stderr={stderr}");
    json(
        &stdout,
        "assert s['files'] == 2\nassert [(i['file'], i['code']) for i in s['lints']] == [('a.rc', 'LINT-007'), ('b.rc', 'LINT-007')]",
    );

    let bad = Tree::new(
        "lint-fifo-multi-bad",
        &[
            ("a.rc", SECOND_FIXABLE),
            ("vendor/leaf.rc", VENDOR_LEAF),
            ("vendor/lib.rc", VENDOR_LIB),
        ],
    );
    let b_fifo = bad.path().join("recant.toml");
    mkfifo(&b_fifo);

    let mut child = Command::new(env!("CARGO_BIN_EXE_recant"))
        .args(["lint", "a.rc", "-"])
        .current_dir(bad.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn recant lint bad manifest");

    write_fifo_bounded(&b_fifo, b"[broken]\n", &mut child).expect("feed bad manifest FIFO once");
    fs::remove_file(&b_fifo).expect("remove bad manifest FIFO");
    fs::write(&b_fifo, VALID_MANIFEST).expect("replace bad manifest with valid");

    {
        use std::io::Write;
        let mut stdin = child.stdin.take().expect("piped stdin");
        stdin
            .write_all(SECOND_FIXABLE.as_bytes())
            .expect("write stdin");
    }

    let out = child.wait_with_output().expect("wait bad manifest");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(
        out.status.code(),
        Some(Exit::Diagnostics as i32),
        "stdout={stdout}\nstderr={stderr}"
    );
    assert!(
        stderr.contains("a.rc:1:1: R-WF-025") && stderr.contains("-:1:1: R-WF-025"),
        "stderr={stderr}"
    );
}
