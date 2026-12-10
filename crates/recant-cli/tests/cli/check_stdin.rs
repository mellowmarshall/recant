#![doc = "`recant check -` (#1765) checks one source from standard input,"]
#![doc = "`--stdin-filepath PATH` names it, resolves its imports and finds its project,"]
#![doc = "and `-- -` is a file named `-` that never reads standard input."]

use crate::support::{Temp, recant_in};
use recant_cli::exit::Exit;
use std::fs;
use std::path::Path;
use std::process::Command;

const CLEAN: &str = "x\nprocedure main\n  x += 1\n";
const BROKEN: &str = "x\nprocedure main\n  x += \n";
const BURN: &str = "// run: [3, 0] -> [0, 3] with horizon\na b\n\nprocedure main\n  if a == 0 then skip else b += a; burn a fi b == 0\n";
const MODULE: &str = "a b\n\nprocedure step\n  a += b\n";
const LIB: &str = "edition \"2027\"\nconst fn two() -> u32 { 2 }\n";
const IMPORTER: &str = "edition \"2027\"\nimport \"lib.rc\" as lib\nconst N: u32 = lib::two()\nx: u32\nfn main() {\n  x += N\n}\n";
const BAD_IMPORTER: &str = "edition \"2027\"\nimport \"lib.rc\" as lib\nconst N: u32 = lib::two()\nx: u32\nfn main() {\n  x += y\n}\n";
const DENIED: &str =
    "edition \"2027\"\nx: u32\n#[deny(thermodynamic_loss)]\nfn main() {\n  x += 1\n}\n";
const MANIFEST: &str = "[package]\nname = 'p'\nversion = '1'\n[energy]\nbudgets = 'p.budgets'\n";
const INVALID_UTF8: &[u8] = &[0xff, 0xfe, b'\n'];
const URIS: &str = "[r['locations'][0]['physicalLocation']['artifactLocation']['uri'] for r in s['runs'][0]['results']]";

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
}

fn writable(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let dir = path.is_dir();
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

#[doc = "What `recant check ARGS` gave in a tree with bytes as its standard input."]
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

fn check_bytes(tree: &Tree, args: &[&str], input: &[u8]) -> Piped {
    let source = Temp::new("check-stdin-input");
    fs::write(source.path(), input).expect("stdin file");
    let o = Command::new(env!("CARGO_BIN_EXE_recant"))
        .arg("check")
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

fn check(tree: &Tree, args: &[&str], input: &str) -> Piped {
    check_bytes(tree, args, input.as_bytes())
}

fn json(text: &str, assertions: &str) {
    let file = Temp::with("check-stdin.json", text);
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

#[test]
fn check_stdin_reports_in_human_json_and_sarif() {
    let tree = Tree::new("check-stdin-formats", &[]);
    let clean = check(&tree, &["-"], CLEAN);
    assert!(clean.is(Exit::Ok), "{}", clean.show());
    assert_eq!((clean.out.as_str(), clean.err.as_str()), ("", ""));
    let clean = check(&tree, &["--json", "-"], CLEAN);
    assert!(clean.is(Exit::Ok), "{}", clean.show());
    assert_eq!(clean.out, "[]\n");
    let clean = check(&tree, &["-", "--format", "sarif"], CLEAN);
    assert!(clean.is(Exit::Ok), "{}", clean.show());
    json(&clean.out, "assert s['runs'][0]['results'] == []");

    let human = check(&tree, &["-"], BROKEN);
    assert!(human.is(Exit::Diagnostics), "{}", human.show());
    assert_eq!(human.out, "");
    assert!(
        human.err.starts_with("-:3:7: R-SYN-001 syntax: "),
        "{}",
        human.show()
    );
    let found = check(&tree, &["-", "--json"], BROKEN);
    assert!(found.is(Exit::Diagnostics), "{}", found.show());
    json(
        &found.out,
        "assert [(d['code'], d['line'], d['column']) for d in s] == [('R-SYN-001', 3, 7)]",
    );
    let sarif = check(&tree, &["--format", "sarif", "-"], BROKEN);
    assert!(sarif.is(Exit::Diagnostics), "{}", sarif.show());
    json(
        &sarif.out,
        &format!("assert {URIS} == ['-'] and s['runs'][0]['results'][0]['ruleId'] == 'R-SYN-001'"),
    );
    let gated = check(&tree, &["-", "--prove", "--json"], BROKEN);
    assert!(gated.is(Exit::Diagnostics), "{}", gated.show());
    json(
        &gated.out,
        "assert not s['ok'] and s['file'] == '-' and s['proofs'] is None",
    );
    assert_eq!(fs::read_dir(tree.path()).expect("tree").count(), 0);
}

#[test]
fn check_stdin_runs_the_zero_burn_library_and_deny_gates() {
    let tree = Tree::new("check-stdin-gates", &[]);
    let passes = check(&tree, &["-"], BURN);
    assert!(passes.is(Exit::Ok), "{}", passes.show());
    let burn = check(&tree, &["-", "--zero-burn"], BURN);
    assert!(burn.is(Exit::Diagnostics), "{}", burn.show());
    assert!(
        burn.err
            .starts_with("-:5:36: R-NRG-003 over-budget: `main` contains a burn/unburn"),
        "{}",
        burn.show()
    );
    let burn = check(&tree, &["--zero-burn", "--json", "-"], BURN);
    assert!(burn.is(Exit::Diagnostics), "{}", burn.show());
    json(
        &burn.out,
        "assert [(d['code'], d['line']) for d in s] == [('R-NRG-003', 5)]",
    );
    let burn = check(&tree, &["--zero-burn", "--format", "sarif", "-"], BURN);
    assert!(burn.is(Exit::Diagnostics), "{}", burn.show());
    json(&burn.out, &format!("assert {URIS} == ['-']"));

    let module = check(&tree, &["-"], MODULE);
    assert!(module.is(Exit::Diagnostics), "{}", module.show());
    assert!(
        module.err.starts_with("-:1:1: R-WF-002 no-main: "),
        "{}",
        module.show()
    );
    let library = check(&tree, &["--library", "-"], MODULE);
    assert!(library.is(Exit::Ok), "{}", library.show());
    assert_eq!((library.out.as_str(), library.err.as_str()), ("", ""));
    let library = check(&tree, &["--library", "--json", "-"], MODULE);
    assert!(library.is(Exit::Ok), "{}", library.show());
    assert_eq!(library.out, "[]\n");
    let library = check(&tree, &["--library", "--format", "sarif", "-"], MODULE);
    assert!(library.is(Exit::Ok), "{}", library.show());
    json(&library.out, "assert s['runs'][0]['results'] == []");

    let denied = check(&tree, &["-"], DENIED);
    assert!(denied.is(Exit::Diagnostics), "{}", denied.show());
    assert!(
        denied
            .err
            .starts_with("-:4:4: R-NRG-004 thermodynamic-loss: ")
            && denied.err.contains("not verifiable from stdin"),
        "{}",
        denied.show()
    );
}

#[test]
fn check_stdin_is_gated_by_a_budget_file() {
    let tree = Tree::new(
        "check-stdin-budgets",
        &[
            ("recant.toml", "[package]\nname = 'p'\nversion = '1'\n"),
            ("tight.budgets", "virtual.rc main data<=0\n"),
            ("loose.budgets", "virtual.rc main data<=9\n"),
            ("dash.budgets", "- main data<=0\n"),
        ],
    );
    let named = ["--stdin-filepath", "virtual.rc", "-", "--budgets"];
    let loose = check(&tree, &[&named[..], &["loose.budgets"]].concat(), CLEAN);
    assert!(loose.is(Exit::Ok), "{}", loose.show());
    assert!(
        loose.out.contains("  main  within its budget: data=1 ")
            && loose.out.contains("\nvirtual.rc: ok (laws checked: "),
        "{}",
        loose.show()
    );
    let tight = check(&tree, &[&named[..], &["tight.budgets"]].concat(), CLEAN);
    assert!(tight.is(Exit::Diagnostics), "{}", tight.show());
    assert!(
        tight
            .out
            .starts_with("virtual.rc: budgets: tight.budgets (aJ ")
            && tight.out.contains("  main  over its budget: data=1 ")
            && tight
                .out
                .contains("  virtual.rc:3: R-NRG-003 over-budget: ")
            && tight.out.contains("\nvirtual.rc: FAILED (laws checked: "),
        "{}",
        tight.show()
    );
    let found = check(
        &tree,
        &[&named[..], &["tight.budgets", "--json"]].concat(),
        CLEAN,
    );
    assert!(found.is(Exit::Diagnostics), "{}", found.show());
    json(
        &found.out,
        "b = s['budgets']\nassert not s['ok'] and s['file'] == 'virtual.rc' and b['program'] == 'virtual.rc'\nassert [(r['code'], r['line']) for r in b['refusals']] == [('R-NRG-003', 3)]",
    );
    let sarif = check(
        &tree,
        &[&named[..], &["tight.budgets", "--format", "sarif"]].concat(),
        CLEAN,
    );
    assert!(sarif.is(Exit::Diagnostics), "{}", sarif.show());
    json(&sarif.out, &format!("assert {URIS} == ['virtual.rc']"));

    let dash = check(&tree, &["-", "--budgets", "dash.budgets"], CLEAN);
    assert!(dash.is(Exit::Diagnostics), "{}", dash.show());
    assert!(
        dash.out.starts_with("-: budgets: dash.budgets (aJ ")
            && dash.out.contains("\n-: FAILED (laws checked: "),
        "{}",
        dash.show()
    );
    let dash = check(&tree, &["-", "--budgets", "dash.budgets", "--json"], CLEAN);
    json(
        &dash.out,
        "assert s['file'] == '-' and s['budgets']['program'] == '-'",
    );
    let dash = check(
        &tree,
        &["-", "--budgets", "dash.budgets", "--format", "sarif"],
        CLEAN,
    );
    json(&dash.out, &format!("assert {URIS} == ['-']"));
}

#[test]
fn check_stdin_filepath_names_stdin_resolves_imports_and_finds_the_project() {
    let tree = Tree::new(
        "check-stdin-filepath",
        &[
            ("dir/lib.rc", LIB),
            ("proj/recant.toml", MANIFEST),
            ("proj/p.budgets", "src/virtual.rc main data<=0\n"),
            ("proj/src/lib.rc", LIB),
        ],
    );
    let unnamed = check(&tree, &["-"], IMPORTER);
    assert!(unnamed.is(Exit::Diagnostics), "{}", unnamed.show());
    assert!(
        unnamed.err.starts_with("-:2:1: R-WF-025 import: "),
        "{}",
        unnamed.show()
    );
    let named = ["--stdin-filepath", "dir/virtual.rc"];
    let resolved = check(&tree, &[&named[..], &["-"]].concat(), IMPORTER);
    assert!(resolved.is(Exit::Ok), "{}", resolved.show());
    assert_eq!((resolved.out.as_str(), resolved.err.as_str()), ("", ""));

    let human = check(&tree, &[&["-"], &named[..]].concat(), BAD_IMPORTER);
    assert!(human.is(Exit::Diagnostics), "{}", human.show());
    assert!(
        human.err.starts_with("dir/virtual.rc:6:8: R-") && !human.err.contains("R-WF-025"),
        "{}",
        human.show()
    );
    let found = check(
        &tree,
        &[&named[..], &["-", "--prove", "--json"]].concat(),
        BAD_IMPORTER,
    );
    assert!(found.is(Exit::Diagnostics), "{}", found.show());
    json(
        &found.out,
        "assert s['file'] == 'dir/virtual.rc' and [d['line'] for d in s['diagnostics']] == [6]",
    );
    let sarif = check(
        &tree,
        &[&named[..], &["--format", "sarif", "-"]].concat(),
        BAD_IMPORTER,
    );
    assert!(sarif.is(Exit::Diagnostics), "{}", sarif.show());
    json(&sarif.out, &format!("assert {URIS} == ['dir/virtual.rc']"));

    let project = check(
        &tree,
        &["-", "--stdin-filepath", "proj/src/virtual.rc"],
        CLEAN,
    );
    assert!(project.is(Exit::Diagnostics), "{}", project.show());
    assert!(
        project
            .out
            .contains("  src/virtual.rc:3: R-NRG-003 over-budget: ")
            && project.out.ends_with("L12)\n")
            && project.out.contains("\nproj/src/virtual.rc: FAILED "),
        "{}",
        project.show()
    );
    let nowhere = check(&tree, &["-", "--stdin-filepath", "nope/deep/v.rc"], CLEAN);
    assert!(nowhere.is(Exit::Ok), "{}", nowhere.show());
    assert_eq!((nowhere.out.as_str(), nowhere.err.as_str()), ("", ""));
    assert!(!tree.path().join("dir/virtual.rc").exists());
    assert!(!tree.path().join("nope").exists());
}

#[test]
fn check_stdin_with_files_checks_the_files_then_stdin() {
    let tree = Tree::new("check-stdin-mixed", &[("a.rc", CLEAN), ("bad.rc", BROKEN)]);
    for args in [["a.rc", "-"], ["-", "a.rc"]] {
        let both = check(&tree, &args, CLEAN);
        assert!(both.is(Exit::Ok), "{}", both.show());
        assert_eq!(
            (both.out.as_str(), both.err.as_str()),
            ("Checked 2 files: 2 ok, 0 failed\n", "")
        );
    }
    let both = check(&tree, &["-", "a.rc", "--json"], CLEAN);
    assert!(both.is(Exit::Ok), "{}", both.show());
    json(
        &both.out,
        "assert s['ok'] and s['files_checked'] == 2 and not s['stopped_early']\nassert [f['file'] for f in s['files']] == ['a.rc', '-']",
    );
    let failed = check(&tree, &["a.rc", "-"], BROKEN);
    assert!(failed.is(Exit::Diagnostics), "{}", failed.show());
    assert_eq!(failed.out, "Checked 2 files: 1 ok, 1 failed\n");
    assert!(
        failed.err.starts_with("-:3:7: R-SYN-001"),
        "{}",
        failed.show()
    );
    let named = ["-", "a.rc", "--stdin-filepath", "zz/virtual.rc", "--json"];
    let failed = check(&tree, &named, BROKEN);
    assert!(failed.is(Exit::Diagnostics), "{}", failed.show());
    json(
        &failed.out,
        "assert not s['ok'] and (s['files_passed'], s['files_failed']) == (1, 1)\nassert [(f['file'], f['ok']) for f in s['files']] == [('a.rc', True), ('zz/virtual.rc', False)]",
    );
    let sarif = check(&tree, &["bad.rc", "-", "--format", "sarif"], BROKEN);
    assert!(sarif.is(Exit::Diagnostics), "{}", sarif.show());
    json(&sarif.out, &format!("assert {URIS} == ['bad.rc', '-']"));

    let unread = check_bytes(&tree, &["a.rc", "-"], INVALID_UTF8);
    assert!(unread.is(Exit::Io), "{}", unread.show());
    let fast = ["bad.rc", "-", "--fail-fast"];
    let stopped = check_bytes(&tree, &fast, INVALID_UTF8);
    assert!(stopped.is(Exit::Diagnostics), "{}", stopped.show());
    assert_eq!(stopped.out, "Checked 1 file: 0 ok, 1 failed (1 skipped)\n");
    assert!(!stopped.err.contains("stdin"), "{}", stopped.show());
    let stopped = check_bytes(&tree, &[&fast[..], &["--json"]].concat(), INVALID_UTF8);
    assert!(stopped.is(Exit::Diagnostics), "{}", stopped.show());
    json(
        &stopped.out,
        "assert s['stopped_early'] and s['files_checked'] == 1 and [f['file'] for f in s['files']] == ['bad.rc']",
    );
}

#[test]
fn check_dash_after_the_terminator_is_a_file_named_dash() {
    let tree = Tree::new("check-stdin-literal", &[]);
    let missing = check(&tree, &["--", "-"], CLEAN);
    assert!(missing.is(Exit::Io), "{}", missing.show());
    assert_eq!(missing.out, "");
    assert!(
        missing.err.starts_with("recant: -: ") && missing.err.contains("No such file"),
        "{}",
        missing.show()
    );
    fs::write(tree.path().join("-"), BROKEN).expect("a file named -");
    let literal = check(&tree, &["--", "-"], CLEAN);
    assert!(literal.is(Exit::Diagnostics), "{}", literal.show());
    assert!(
        literal.err.starts_with("-:3:7: R-SYN-001"),
        "{}",
        literal.show()
    );
    fs::write(tree.path().join("-"), CLEAN).expect("a file named -");
    let literal = check_bytes(&tree, &["--json", "--", "-"], INVALID_UTF8);
    assert!(literal.is(Exit::Ok), "{}", literal.show());
    assert_eq!((literal.out.as_str(), literal.err.as_str()), ("[]\n", ""));
}

#[test]
fn check_stdin_conflicts_are_usage_errors() {
    let tree = Tree::new("check-stdin-usage", &[("b.rc", CLEAN)]);
    for (args, want) in [
        (vec!["-", "-"], "stdin `-` cannot be given twice"),
        (vec!["-", "b.rc", "-"], "stdin `-` cannot be given twice"),
        (vec!["--stdin-filepath", "a.rc"], "no input path"),
        (
            vec!["--stdin-filepath", "a.rc", "b.rc"],
            "--stdin-filepath requires stdin `-`",
        ),
        (
            vec!["--stdin-filepath", "a.rc", "--", "-"],
            "--stdin-filepath requires stdin `-`",
        ),
        (
            vec!["--stdin-filepath", "", "-"],
            "--stdin-filepath needs a non-empty PATH",
        ),
        (
            vec!["--stdin-filepath=", "-"],
            "`check` takes no flag `--stdin-filepath=`",
        ),
        (
            vec!["-", "--stdin-filepath"],
            "`--stdin-filepath` needs a value",
        ),
        (
            vec!["-", "--stdin-filepath", "a.rc", "--stdin-filepath", "b.rc"],
            "`--stdin-filepath` is given twice",
        ),
    ] {
        let r = check(&tree, &args, CLEAN);
        assert!(r.is(Exit::Usage), "{args:?}: {}", r.show());
        assert_eq!(r.out, "", "{args:?}");
        assert!(r.err.contains(want), "{args:?}: {}", r.show());
    }
}

#[test]
fn check_stdin_that_is_not_utf8_is_an_io_error() {
    let tree = Tree::new("check-stdin-utf8", &[]);
    for args in [
        vec!["-"],
        vec!["-", "--json"],
        vec!["--stdin-filepath", "v.rc", "-"],
    ] {
        let r = check_bytes(&tree, &args, INVALID_UTF8);
        assert!(r.is(Exit::Io), "{args:?}: {}", r.show());
        assert_eq!(r.out, "", "{args:?}");
        assert!(
            r.err.starts_with("recant: stdin: "),
            "{args:?}: {}",
            r.show()
        );
    }
}

#[test]
fn check_help_man_and_completions_list_stdin() {
    let tree = Tree::new("check-stdin-help", &[]);
    for args in [vec!["--help"], vec!["check", "--help"]] {
        let help = recant_in(tree.path(), &args);
        assert_eq!(help.code, Exit::Ok, "{help:?}");
        for want in [
            "[--stdin-filepath PATH] (inputs: PATH|-...)",
            "- reads one source from stdin (once, checked after the files); after --",
            "it is a file named -. --stdin-filepath PATH names stdin in the",
        ] {
            assert!(help.out.contains(want), "{args:?}: {}", help.out);
        }
    }
    let man = recant_in(tree.path(), &["man", "recant"]);
    assert_eq!((man.code, man.err.as_str()), (Exit::Ok, ""), "{man:?}");
    let text = man.out.replace("\\-", "-");
    for want in [
        "Passing - instead of a path checks one source from standard input\n(once, after the files); after -- it is a file named -.",
        "(also lint and check, where it resolves imports)",
    ] {
        assert!(text.contains(want), "{want}: {text}");
    }
    let named = ".BI --stdin-filepath \" PATH\"\nnames standard input in the output";
    assert_eq!(text.matches(named).count(), 2, "{text}");
    for (shell, want) in [
        ("bash", "--params --stdin-filepath --library"),
        ("zsh", "'--stdin-filepath[Name stdin (-)"),
        ("fish", "subcommand_from check' -l stdin-filepath -r -d "),
    ] {
        let r = recant_in(tree.path(), &["completions", shell]);
        assert_eq!(r.code, Exit::Ok, "{r:?}");
        assert!(r.out.contains(want), "{shell}: {}", r.out);
    }
}
