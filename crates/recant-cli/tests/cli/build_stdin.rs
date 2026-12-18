#![doc = "`recant build -` (#1810) compiles one source from standard input,"]
#![doc = "`--stdin-filepath PATH` names it, resolves its imports and finds its project,"]
#![doc = "and `-- -` is a file named `-` that never reads standard input."]

use crate::support::{Temp, recant_in};
use recant_cli::exit::Exit;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const CLEAN: &str = "x\nprocedure main\n  x += 1\n";
const BROKEN: &str = "x\nprocedure main\n  x += \n";
const BROKEN_2027: &str = "edition \"2027\"\nx: u32\nfn main() {\n  x += y\n}\n";
const BURN: &str = "x\ny\nprocedure main\n  x += 1;\n  burn x\n";
const RAW: &str = "i t\nprocedure main\n  t <=> m[i]\n";
const ARRAYS: &str = "edition \"2027\"\n\narr: [u32; 4]\ntotal: u32\n\nfn main() {\n  local scratch: [u32; 3] {\n    scratch[1] += 3\n    arr[1] += 5\n    total += arr[1]\n    scratch[1] -= 3\n  } delocal scratch\n}\n";
const LIB: &str = "edition \"2027\"\nconst fn two() -> u32 { 2 }\n";
const IMPORTER: &str = "edition \"2027\"\nimport \"lib.rc\" as lib\nconst N: u32 = lib::two()\nx: u32\nfn main() {\n  x += N\n}\n";
const BUDGETED: &str = "edition \"2027\"\nx: u32\n#[budget(data <= 0)]\nfn main() {\n  x += 1\n}\n";
const MANIFEST: &str = "[package]\nname = 'p'\nversion = '1'\n[energy]\nbudgets = 'p.budgets'\n";
const REPO_BUDGETS: &str =
    "sub/real.rc main data<=0\nsub/v.rc main data<=0\nsub/- main data<=0\n- main data<=0\n";
const INVALID_UTF8: &[u8] = &[0xff, 0xfe, b'\n'];
const REFUSED: &str =
    "recant: error: --zero-burn failed: compiled program contains 2 burn instruction(s)\n";
const OVER: &str = ": R-NRG-003 over-budget: `main` is over its budget data<=0 (";

#[doc = "A scratch directory outside any checkout, removed with all that is in it when dropped."]
struct Tree(PathBuf);

impl Tree {
    fn new(tag: &str, files: &[(&str, &str)]) -> Self {
        let path = std::env::temp_dir().join(format!("recant-cli-{}-{tag}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("scratch directory");
        let tree = Tree(path);
        for (name, src) in files {
            let file = tree.path().join(name);
            fs::create_dir_all(file.parent().expect("a parent")).expect("parent directory");
            fs::write(file, src).expect("scratch file");
        }
        tree
    }

    fn path(&self) -> &Path {
        &self.0
    }

    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.path().join(name)).expect("a scratch file")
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

impl Drop for Tree {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[doc = "What `recant build ARGS` gave in a directory with bytes as its standard input."]
struct Piped {
    code: Option<i32>,
    out: String,
    err: String,
}

impl Piped {
    fn show(&self) -> String {
        format!("{:?}\n{}\n{}", self.code, self.out, self.err)
    }

    #[doc = "It ended with exit 0, wrote nothing on standard error, and this is its standard output."]
    #[track_caller]
    fn ok(&self) -> &str {
        assert_eq!(self.code, Some(Exit::Ok as i32), "{}", self.show());
        assert_eq!(self.err, "", "{}", self.show());
        &self.out
    }

    #[doc = "It ended with `exit`, printed nothing and its standard error starts with `want`."]
    #[track_caller]
    fn says(&self, exit: Exit, want: &str) {
        self.holds(exit, want);
        assert!(self.err.starts_with(want), "{want}: {}", self.show());
    }

    #[doc = "It ended with `exit`, printed nothing and its standard error holds `want`."]
    #[track_caller]
    fn holds(&self, exit: Exit, want: &str) {
        assert_eq!(self.code, Some(exit as i32), "{}", self.show());
        assert_eq!(self.out, "", "{}", self.show());
        assert!(self.err.contains(want), "{want}: {}", self.show());
    }

    #[doc = "Its exit code, standard output and standard error, with `from` renamed to `to`."]
    fn renamed(&self, from: &str, to: &str) -> (Option<i32>, String, String) {
        (
            self.code,
            self.out.replace(from, to),
            self.err.replace(from, to),
        )
    }
}

fn build_at(dir: &Path, args: &[&str], input: &[u8]) -> Piped {
    let source = Temp::new("build-stdin-input");
    fs::write(source.path(), input).expect("stdin file");
    let o = Command::new(env!("CARGO_BIN_EXE_recant"))
        .arg("build")
        .args(args)
        .current_dir(dir)
        .stdin(fs::File::open(source.path()).expect("stdin file"))
        .output()
        .expect("the binary runs");
    Piped {
        code: o.status.code(),
        out: String::from_utf8(o.stdout).expect("UTF-8"),
        err: String::from_utf8(o.stderr).expect("UTF-8"),
    }
}

fn build(tree: &Tree, args: &[&str], input: &str) -> Piped {
    build_at(tree.path(), args, input.as_bytes())
}

#[test]
fn build_stdin_is_byte_identical_to_the_file_in_every_form() {
    let tree = Tree::new(
        "build-stdin-forms",
        &[("old.rc", CLEAN), ("new.rc", ARRAYS), ("raw.rc", RAW)],
    );
    let all: &[&[&str]] = &[
        &[],
        &["--opt"],
        &["--msize", "32"],
        &["--stats"],
        &["--json"],
        &["--json", "--opt", "--msize", "32", "--stats"],
    ];
    let sized: &[&[&str]] = &[&["--msize", "4"], &["--msize", "4", "--json"]];
    for (file, src, forms) in [
        ("old.rc", CLEAN, all),
        ("new.rc", ARRAYS, all),
        ("raw.rc", RAW, sized),
    ] {
        for flags in forms {
            let on_disk = build(&tree, &[&[file], &flags[..]].concat(), "");
            assert_eq!(on_disk.code, Some(Exit::Ok as i32), "{}", on_disk.show());
            assert!(!on_disk.out.is_empty(), "{file} {flags:?}");
            let want = on_disk.renamed(file, "-");
            let after = build(&tree, &[&["-"], &flags[..]].concat(), src);
            assert_eq!(after.renamed("", ""), want, "{file} {flags:?}");
            let before = build(&tree, &[&flags[..], &["-"]].concat(), src);
            assert_eq!(before.renamed("", ""), want, "{file} {flags:?}");
            let named = [&flags[..], &["--stdin-filepath", "sub/v.rc", "-"]].concat();
            let named = build(&tree, &named, src);
            let want = on_disk.renamed(file, "sub/v.rc");
            assert_eq!(named.renamed("", ""), want, "{file} {flags:?}");
            if flags.contains(&"--json") {
                assert!(after.out.contains("\"file\":\"-\","), "{}", after.show());
                assert!(named.out.contains("\"file\":\"sub/v.rc\","), "{file}");
            } else {
                recant_emu::asm::assemble(&after.out).expect("the assembly assembles");
            }
            if flags.contains(&"--stats") && !flags.contains(&"--json") {
                assert!(after.err.starts_with("build: -: "), "{}", after.show());
                let head = "build: sub/v.rc: ";
                assert!(named.err.starts_with(head), "{}", named.show());
            }

            let to_file = [&[file, "-o", "out.s"], &flags[..]].concat();
            let on_disk = build(&tree, &to_file, "");
            let want = on_disk.renamed(file, "-");
            let asm = tree.read("out.s");
            fs::remove_file(tree.path().join("out.s")).expect("the output is removed");
            assert!(asm.contains("main_b0:"), "{file} {flags:?}: {asm}");
            let written = build(&tree, &[&["-", "-o", "out.s"], &flags[..]].concat(), src);
            assert_eq!(written.renamed("", ""), want, "{file} {flags:?}");
            assert_eq!(tree.read("out.s"), asm, "{file} {flags:?}");
            fs::remove_file(tree.path().join("out.s")).expect("the output is removed");
        }
    }
    let small = build(&tree, &["-", "--msize", "6"], ARRAYS);
    small.says(
        Exit::Usage,
        "recant: --msize 6 is below the declared array memory size 7 (",
    );
    let unsized_raw = build(&tree, &["-"], RAW);
    unsized_raw.holds(Exit::Usage, "give its size with --msize N");
    assert_eq!(tree.names(), ["new.rc", "old.rc", "raw.rc"]);
}

#[test]
fn build_stdin_zero_burn_refuses_a_burn_and_writes_nothing() {
    let tree = Tree::new("build-stdin-zero-burn", &[("burn.rc", BURN)]);
    let plain = build(&tree, &["-"], CLEAN);
    assert_eq!(build(&tree, &["-", "--zero-burn"], CLEAN).ok(), plain.ok());
    let clean = build(&tree, &["-", "--zero-burn", "--json"], CLEAN);
    assert!(clean.ok().contains("\"ok\":true,\"file\":\"-\","));
    let burning = build(&tree, &["-", "--stats"], BURN);
    assert_eq!(burning.code, Some(Exit::Ok as i32), "{}", burning.show());
    let count = "\nzero-burn: no (2 burn instructions)\n";
    assert!(burning.err.contains(count), "{}", burning.show());

    let named = ["--stdin-filepath", "sub/v.rc"];
    for flags in [&[][..], &["--stats"], &["--opt"], &["-o", "out.s"]] {
        let args = [&["-", "--zero-burn"], flags].concat();
        build(&tree, &args, BURN).says(Exit::Diagnostics, REFUSED);
        let args = [&args[..], &named[..]].concat();
        build(&tree, &args, BURN).says(Exit::Diagnostics, REFUSED);
    }
    for flags in [&[][..], &["-o", "out.s"]] {
        let args = [&["-", "--zero-burn", "--json"], flags].concat();
        let on_disk = [&["burn.rc", "--zero-burn", "--json"], flags].concat();
        let on_disk = build(&tree, &on_disk, "");
        let r = build(&tree, &args, BURN);
        assert_eq!(r.renamed("", ""), on_disk.renamed("burn.rc", "-"));
        assert_eq!(r.code, Some(Exit::Diagnostics as i32), "{}", r.show());
        assert_eq!(r.err, "", "{}", r.show());
        let wants = "\"ok\":false,\"file\":\"-\",";
        assert!(r.out.contains(wants), "{}", r.show());
        let wants = "\"burn_instructions\":2,\"zero_burn\":false,\"asm\":null}";
        assert!(r.out.contains(wants), "{}", r.show());
        let r = build(&tree, &[&args[..], &named[..]].concat(), BURN);
        assert_eq!(r.code, Some(Exit::Diagnostics as i32), "{}", r.show());
        let wants = "\"ok\":false,\"file\":\"sub/v.rc\",";
        assert!(r.out.contains(wants), "{}", r.show());
    }
    assert_eq!(tree.names(), ["burn.rc"]);
    fs::write(tree.path().join("out.s"), "keep\n").expect("an earlier output");
    let kept = build(&tree, &["-", "--zero-burn", "-o", "out.s"], BURN);
    kept.says(Exit::Diagnostics, REFUSED);
    assert_eq!(tree.read("out.s"), "keep\n");
    assert_eq!(tree.names(), ["burn.rc", "out.s"]);
}

#[test]
fn build_stdin_filepath_names_stdin_and_resolves_imports() {
    let tree = Tree::new(
        "build-stdin-filepath",
        &[("dir/lib.rc", LIB), ("dir/real.rc", IMPORTER)],
    );
    let named = ["-", "--stdin-filepath", "sub/virtual.rc"];
    for (src, at) in [
        (BROKEN, "3:7: R-SYN-001 syntax: "),
        (BROKEN_2027, "4:8: R-WF-003 undeclared: "),
    ] {
        for flags in [
            vec![],
            vec!["--json"],
            vec!["--opt"],
            vec!["--stats"],
            vec!["--zero-burn"],
            vec!["-o", "out.s"],
        ] {
            let r = build(&tree, &[&["-"], &flags[..]].concat(), src);
            r.says(Exit::Diagnostics, &format!("-:{at}"));
            let r = build(&tree, &[&named[..], &flags[..]].concat(), src);
            r.says(Exit::Diagnostics, &format!("sub/virtual.rc:{at}"));
        }
    }
    for args in [
        vec!["-"],
        vec!["-", "--json"],
        vec!["--stdin-filepath", "v.rc", "-"],
        vec!["-", "-o", "out.s"],
    ] {
        build_at(tree.path(), &args, INVALID_UTF8).says(Exit::Io, "recant: stdin: ");
    }

    let other = tree.path().join("other");
    fs::create_dir(&other).expect("another directory");
    build(&tree, &["-"], IMPORTER).says(Exit::Diagnostics, "-:2:1: R-WF-025 import: ");
    let named = ["--stdin-filepath", "dir/virtual.rc"];
    for flags in [
        &[][..],
        &["--json"],
        &["--stats"],
        &["--opt", "--zero-burn"],
    ] {
        let on_disk = build(&tree, &[&["dir/real.rc"], flags].concat(), "");
        assert_eq!(on_disk.code, Some(Exit::Ok as i32), "{}", on_disk.show());
        let piped = build(&tree, &[&named[..], &["-"], flags].concat(), IMPORTER);
        let want = on_disk.renamed("dir/real.rc", "dir/virtual.rc");
        assert_eq!(piped.renamed("", ""), want, "{flags:?}");
    }
    let on_disk = build(&tree, &["dir/real.rc"], "");
    let want = on_disk.ok();
    let abs = tree.path().join("dir/virtual.rc");
    let abs = abs.to_str().expect("UTF-8 path");
    let away = build_at(&other, &["-", "--stdin-filepath", abs], IMPORTER.as_bytes());
    assert_eq!(away.ok(), want);
    let wrong = ["-", "--stdin-filepath", "dir/virtual.rc"];
    let wrong = build_at(&other, &wrong, IMPORTER.as_bytes());
    wrong.says(Exit::Diagnostics, "dir/virtual.rc:2:1: R-WF-025 import: ");
    let nowhere = build(&tree, &["-", "--stdin-filepath", "nope/deep/v.rc"], CLEAN);
    assert_eq!(nowhere.ok(), build(&tree, &["-"], CLEAN).ok());
    assert_eq!(tree.names(), ["dir", "other"]);
    assert!(!tree.path().join("dir/virtual.rc").exists());
    assert!(!tree.path().join("nope").exists());
}

#[test]
fn build_stdin_is_gated_by_budgets_and_the_project() {
    let tree = Tree::new(
        "build-stdin-budgets",
        &[
            ("tight.budgets", "v.rc main data<=0\n"),
            ("loose.budgets", "v.rc main data<=9\n"),
            ("dash.budgets", "- main data<=0\n"),
            ("proj/recant.toml", MANIFEST),
            ("proj/p.budgets", "src/virtual.rc main data<=0\n"),
            ("repo/config/energy.budgets", REPO_BUDGETS),
            ("repo/sub/real.rc", CLEAN),
            ("repo/sub/-", BROKEN),
        ],
    );
    let asm = build(&tree, &["-"], CLEAN);
    let asm = asm.ok();
    let named = ["--stdin-filepath", "v.rc", "-", "--budgets"];
    let loose = build(&tree, &[&named[..], &["loose.budgets"]].concat(), CLEAN);
    assert_eq!(loose.ok(), asm);
    for flags in [&[][..], &["--json"], &["-o", "out.s"], &["--stats"]] {
        let tight = [&named[..], &["tight.budgets"], flags].concat();
        let tight = build(&tree, &tight, CLEAN);
        tight.says(Exit::Diagnostics, &format!("v.rc:3{OVER}tight.budgets:1)"));
        let dash = [&["-", "--budgets", "dash.budgets"], flags].concat();
        let dash = build(&tree, &dash, CLEAN);
        dash.says(Exit::Diagnostics, &format!("-:3{OVER}dash.budgets:1)"));
    }
    let missing = build(&tree, &["-", "--budgets", "nope.budgets"], CLEAN);
    missing.says(Exit::Usage, "recant: nope.budgets: ");

    let unnamed = build(&tree, &["-"], BUDGETED);
    unnamed.says(Exit::Diagnostics, &format!("-:5{OVER}-:3)"));
    let named = build(&tree, &["-", "--stdin-filepath", "v.rc"], BUDGETED);
    named.says(Exit::Diagnostics, &format!("v.rc:5{OVER}v.rc:3)"));

    let project = ["-", "--stdin-filepath", "proj/src/virtual.rc"];
    let refused = build(&tree, &project, CLEAN);
    refused.holds(Exit::Diagnostics, &format!("\nsrc/virtual.rc:3{OVER}"));
    assert!(refused.err.contains("p.budgets:1): "), "{}", refused.show());
    let flag = [&project[..], &["--budgets", "loose.budgets"]].concat();
    let passed = build(&tree, &flag, CLEAN);
    assert_eq!(passed.code, Some(Exit::Ok as i32), "{}", passed.show());
    assert_eq!(passed.out, asm);

    let sub = tree.path().join("repo/sub");
    let on_disk = build_at(&sub, &["real.rc"], b"");
    on_disk.holds(Exit::Diagnostics, &format!("\nsub/real.rc:3{OVER}"));
    for flags in [&[][..], &["--json"], &["-o", "out.s"]] {
        let named = [&["-", "--stdin-filepath", "v.rc"], flags].concat();
        let named = build_at(&sub, &named, CLEAN.as_bytes());
        named.holds(Exit::Diagnostics, &format!("\nsub/v.rc:3{OVER}"));
        assert!(
            named.err.contains("energy.budgets:2): "),
            "{}",
            named.show()
        );
        let unnamed = build_at(&sub, &[&["-"], flags].concat(), CLEAN.as_bytes());
        assert_eq!(unnamed.code, Some(Exit::Ok as i32), "{}", unnamed.show());
        assert_eq!(unnamed.err, "", "{}", unnamed.show());
    }
    assert_eq!(fs::read_to_string(sub.join("out.s")).expect("asm"), asm);
    let unnamed = build_at(&sub, &["-"], CLEAN.as_bytes());
    assert_eq!(unnamed.ok(), asm);
    let found = build_at(&sub, &["-", "--json"], CLEAN.as_bytes());
    assert!(found.ok().contains("\"ok\":true,\"file\":\"-\","));
    let free = ["-", "--stdin-filepath", "free.rc"];
    let free = build_at(&sub, &free, CLEAN.as_bytes());
    assert_eq!(free.code, Some(Exit::Ok as i32), "{}", free.show());
    assert_eq!(free.out, asm);
    let literal = build_at(&sub, &["--", "-"], CLEAN.as_bytes());
    literal.holds(Exit::Diagnostics, "-:3:7: R-SYN-001");
    assert_eq!(fs::read_to_string(sub.join("-")).expect("the file"), BROKEN);
    assert!(!sub.join("v.rc").exists() && !sub.join("free.rc").exists());
    assert!(!tree.path().join("proj/src").exists());
    assert!(!tree.path().join("v.rc").exists() && !tree.path().join("out.s").exists());
}

#[test]
fn build_dash_after_the_terminator_is_a_file_named_dash() {
    let tree = Tree::new("build-stdin-literal", &[("burn.rc", BURN)]);
    let missing = build(&tree, &["--", "-"], CLEAN);
    missing.says(Exit::Io, "recant: -: ");
    assert!(missing.err.contains("No such file"), "{}", missing.show());
    fs::write(tree.path().join("-"), BROKEN).expect("a file named -");
    build(&tree, &["--", "-"], CLEAN).says(Exit::Diagnostics, "-:3:7: R-SYN-001");
    let piped_beside_dash = build(&tree, &["-"], CLEAN);
    assert!(piped_beside_dash.ok().contains("main_b0:"));
    fs::write(tree.path().join("-"), BURN).expect("a file named -");
    let on_disk = build(&tree, &["burn.rc", "--json"], "");
    let literal = build_at(tree.path(), &["--json", "--", "-"], INVALID_UTF8);
    assert!(literal.ok().contains("\"burn_instructions\":2,"));
    assert_eq!(literal.renamed("", ""), on_disk.renamed("burn.rc", "-"));
    let piped = build(&tree, &["-", "--json"], CLEAN);
    assert!(piped.ok().contains("\"burn_instructions\":0,"));
    for out in ["-", "./-"] {
        let r = build_at(tree.path(), &["-o", out, "--", "-"], INVALID_UTF8);
        let want = format!("recant: `-o {out}` would overwrite the input (");
        r.says(Exit::Usage, &want);
    }
    assert_eq!(tree.read("-"), BURN);
    let over = build(&tree, &["-", "-o", "-"], CLEAN);
    assert_eq!(over.ok(), "");
    assert_eq!(tree.read("-"), piped_beside_dash.out);
    assert_eq!(tree.names(), ["-", "burn.rc"]);
}

#[test]
fn build_stdin_conflicts_are_usage_errors() {
    let tree = Tree::new("build-stdin-usage", &[("b.rc", CLEAN), ("c.rc", CLEAN)]);
    fs::hard_link(tree.path().join("b.rc"), tree.path().join("link.rc")).expect("a hard link");
    let both = "stdin `-` and the file `b.rc` together: `build` takes one input";
    let needs = "--stdin-filepath requires stdin `-`";
    for (args, want) in [
        (vec![], "no input file"),
        (vec!["-", "-"], "stdin `-` cannot be given twice"),
        (vec!["b.rc", "-"], both),
        (vec!["-", "b.rc"], both),
        (vec!["b.rc", "c.rc"], "a second file `c.rc`"),
        (vec!["--", "b.rc", "-"], "a second file `-`"),
        (vec!["--stdin-filepath", "a.rc"], "no input file"),
        (vec!["--stdin-filepath", "a.rc", "b.rc"], needs),
        (vec!["--stdin-filepath", "a.rc", "--", "-"], needs),
        (
            vec!["--stdin-filepath", "", "-"],
            "--stdin-filepath needs a non-empty PATH",
        ),
        (
            vec!["--stdin-filepath=", "-"],
            "`build` takes no flag `--stdin-filepath=`",
        ),
        (
            vec!["-", "--stdin-filepath"],
            "`--stdin-filepath` needs a value",
        ),
        (
            vec!["-", "--stdin-filepath", "a.rc", "--stdin-filepath", "b.rc"],
            "`--stdin-filepath` is given twice",
        ),
        (vec!["-", "-o", ""], "-o needs a file path"),
        (
            vec!["b.rc", "-o", "b.rc"],
            "`-o b.rc` would overwrite the input",
        ),
        (
            vec!["-o", "-", "--", "-"],
            "`-o -` would overwrite the input",
        ),
        (
            vec!["-", "--stdin-filepath", "b.rc", "-o", "b.rc"],
            "`-o b.rc` would overwrite the input",
        ),
        (
            vec!["-", "--stdin-filepath", "b.rc", "-o", "./b.rc"],
            "`-o ./b.rc` would overwrite the input",
        ),
        (
            vec!["-", "--stdin-filepath", "b.rc", "-o", "link.rc"],
            "`-o link.rc` would overwrite the input",
        ),
        (
            vec!["-", "--stdin-filepath", "virtual.rc", "-o", "virtual.rc"],
            "`-o virtual.rc` would overwrite the input",
        ),
    ] {
        let r = build_at(tree.path(), &args, INVALID_UTF8);
        r.says(Exit::Usage, &format!("recant: {want}"));
        assert!(r.err.contains(" (`recant --help` "), "{}", r.show());
    }
    assert_eq!(tree.read("b.rc"), CLEAN);
    assert_eq!(tree.names(), ["b.rc", "c.rc", "link.rc"]);
}

#[test]
fn build_help_man_and_completions_list_stdin() {
    let tree = Tree::new("build-stdin-help", &[]);
    let help = recant_in(tree.path(), &["--help"]);
    assert_eq!(help.code, Exit::Ok, "{help:?}");
    for want in [
        "  recant build FILE.rc [-o OUT] [--emit asm|c] [--opt [--opt-pebble]] [--opt-park] [--opt-sched] [--msize N] [--budgets FILE]\n                   [--stats] [--json] [--zero-burn] [--stdin-filepath PATH] (input: FILE.rc|-)\n",
        "output (exit 1); - reads the one source from stdin, after -- it is a file\n             named -; --stdin-filepath PATH names stdin in diagnostics, --stats and --json\n             and resolves its imports and project from PATH's directory\n",
    ] {
        assert!(help.out.contains(want), "{want}: {}", help.out);
    }
    let man = recant_in(tree.path(), &["man", "recant"]);
    assert_eq!((man.code, man.err.as_str()), (Exit::Ok, ""), "{man:?}");
    let text = man.out.replace("\\-", "-");
    for want in [
        ".B build\nCompile a Recant program to PISA-T assembly or native C99\nPassing - instead of a file builds one source from standard input;\nafter -- it is a file named -.\n.BI --stdin-filepath \" PATH\"\nnames that source in diagnostics, statistics and JSON and resolves\nits imports and its project from the directory of PATH.\n",
        "or in mir, where it resolves imports, or in build, where it resolves imports and the project",
    ] {
        assert!(text.contains(want), "{want}: {text}");
    }
    for (shell, want) in [
        (
            "bash",
            "\"-o --emit --opt --opt-pebble --opt-park --opt-sched --msize --budgets --stats --json --zero-burn --stdin-filepath\"",
        ),
        (
            "fish",
            "subcommand_from build' -l stdin-filepath -r -d 'Name stdin (-)",
        ),
    ] {
        let r = recant_in(tree.path(), &["completions", shell]);
        assert_eq!(r.code, Exit::Ok, "{r:?}");
        assert!(r.out.contains(want), "{shell}: {}", r.out);
    }
    let zsh = recant_in(tree.path(), &["completions", "zsh"]);
    assert_eq!(zsh.code, Exit::Ok, "{zsh:?}");
    let branch = zsh
        .out
        .split_once("        build)\n")
        .and_then(|(_, rest)| rest.split_once("\n          ;;"))
        .map(|(body, _)| body)
        .expect("zsh build branch");
    assert!(
        branch.contains("'-o[Write the output to a file")
            && branch.contains("'--stdin-filepath[")
            && branch.contains("or in build, where it resolves imports and the project"),
        "zsh build branch: {branch}"
    );
    assert!(tree.names().is_empty(), "{:?}", tree.names());
}
