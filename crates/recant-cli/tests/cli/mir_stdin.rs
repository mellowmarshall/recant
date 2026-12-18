#![doc = "`recant mir -` (#1804) prints the R-MIR of one source from standard input,"]
#![doc = "`--stdin-filepath PATH` names it and resolves its imports,"]
#![doc = "and `-- -` is a file named `-` that never reads standard input."]

use crate::support::{Temp, recant_in};
use recant_cli::exit::Exit;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const CLEAN: &str = "x\nprocedure main\n  x += 1\n";
const CLEAN_2027: &str = "edition \"2027\"\nx: u32\nfn main() {\n  x += 1\n}\n";
const BROKEN: &str = "x\nprocedure main\n  x += \n";
const BROKEN_2027: &str = "edition \"2027\"\nx: u32\nfn main() {\n  x += y\n}\n";
const BURN: &str = "a b\n\nprocedure main\n  if a == 0 then skip else b += a; burn a fi b == 0\n";
const TWO: &str = "x0 x1\n\nprocedure xswap\n  x0 ^= x1;\n  x1 ^= x0;\n  x0 ^= x1\n\nprocedure main\n  call xswap\n";
const LIB: &str = "edition \"2027\"\nconst fn two() -> u32 { 2 }\n";
const IMPORTER: &str = "edition \"2027\"\nimport \"lib.rc\" as lib\nconst N: u32 = lib::two()\nx: u32\nfn main() {\n  x += N\n}\n";
const INVALID_UTF8: &[u8] = &[0xff, 0xfe, b'\n'];
const REFUSED: &str = "recant: error: --zero-burn failed: ";
const COUNT: &str = " contains 1 burn/unburn instruction(s)\n";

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

#[doc = "What `recant mir ARGS` gave in a directory with bytes as its standard input."]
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
        assert_eq!(self.code, Some(exit as i32), "{}", self.show());
        assert_eq!(self.out, "", "{}", self.show());
        assert!(self.err.starts_with(want), "{want}: {}", self.show());
    }
}

fn mir_at(dir: &Path, args: &[&str], input: &[u8]) -> Piped {
    let source = Temp::new("mir-stdin-input");
    fs::write(source.path(), input).expect("stdin file");
    let o = Command::new(env!("CARGO_BIN_EXE_recant"))
        .arg("mir")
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

fn mir(tree: &Tree, args: &[&str], input: &str) -> Piped {
    mir_at(tree.path(), args, input.as_bytes())
}

#[test]
fn mir_stdin_is_byte_identical_to_the_file_in_every_form() {
    let tree = Tree::new(
        "mir-stdin-forms",
        &[("old.rc", TWO), ("new.rc", CLEAN_2027)],
    );
    for (file, src, proc, head) in [
        ("old.rc", TWO, "xswap", "vars x0 x1\n"),
        ("new.rc", CLEAN_2027, "main", "vars x\n"),
    ] {
        assert!(mir(&tree, &["-"], src).ok().starts_with(head), "{file}");
        for flags in [
            &[][..],
            &["--opt"],
            &["--dot"],
            &["--json"],
            &["--proc", proc],
            &["--proc", proc, "--json"],
            &["--stats"],
            &["--stats", "--json"],
            &["--callgraph"],
            &["--callgraph", "--dot"],
            &["--invert"],
            &["--invert", "--opt", "--proc", proc],
            &["--zero-burn"],
        ] {
            let on_disk = mir(&tree, &[&[file], flags].concat(), "");
            let want = on_disk.ok();
            assert!(!want.is_empty(), "{file} {flags:?}");
            let after = mir(&tree, &[&["-"], flags].concat(), src);
            assert_eq!(after.ok(), want, "{file} {flags:?}");
            let before = mir(&tree, &[flags, &["-"]].concat(), src);
            assert_eq!(before.ok(), want, "{file} {flags:?}");
            let named = [flags, &["--stdin-filepath", "sub/v.rc", "-"]].concat();
            assert_eq!(mir(&tree, &named, src).ok(), want, "{file} {flags:?}");
            let written = mir(&tree, &[&["-", "-o", "out.txt"], flags].concat(), src);
            assert_eq!(written.ok(), "", "{file} {flags:?}");
            let out = tree.path().join("out.txt");
            assert_eq!(fs::read_to_string(&out).expect("the output"), want);
            fs::remove_file(out).expect("the output is removed");
        }
    }
    let none = mir(&tree, &["-", "--proc", "nope"], TWO);
    none.says(
        Exit::Diagnostics,
        "recant: no procedure `nope`; available: main, xswap",
    );
    assert_eq!(tree.names(), ["new.rc", "old.rc"]);
}

#[test]
fn mir_stdin_zero_burn_refuses_a_burn_and_writes_nothing() {
    let tree = Tree::new("mir-stdin-zero-burn", &[]);
    let plain = mir(&tree, &["-"], CLEAN);
    assert_eq!(mir(&tree, &["-", "--zero-burn"], CLEAN).ok(), plain.ok());
    assert!(mir(&tree, &["-", "--stats"], BURN).ok().contains("burn"));
    let named = ["--stdin-filepath", "sub/v.rc"];
    for flags in [&[][..], &["--json"], &["--invert"], &["-o", "out.txt"]] {
        let args = [&["-", "--zero-burn"], flags].concat();
        let r = mir(&tree, &args, BURN);
        r.says(Exit::Diagnostics, &format!("{REFUSED}-{COUNT}"));
        let r = mir(&tree, &[&args[..], &named[..]].concat(), BURN);
        r.says(Exit::Diagnostics, &format!("{REFUSED}sub/v.rc{COUNT}"));
        let one = [&args[..], &["--proc", "main"]].concat();
        let r = mir(&tree, &one, BURN);
        let place = format!("{REFUSED}procedure `main` of -{COUNT}");
        r.says(Exit::Diagnostics, &place);
        let r = mir(&tree, &[&one[..], &named[..]].concat(), BURN);
        let place = format!("{REFUSED}procedure `main` of sub/v.rc{COUNT}");
        r.says(Exit::Diagnostics, &place);
    }
    assert!(tree.names().is_empty(), "{:?}", tree.names());
    fs::write(tree.path().join("out.txt"), "keep\n").expect("an earlier output");
    let kept = mir(&tree, &["-", "--zero-burn", "-o", "out.txt"], BURN);
    kept.says(Exit::Diagnostics, REFUSED);
    let out = fs::read_to_string(tree.path().join("out.txt")).expect("the earlier output");
    assert_eq!(out, "keep\n");
    assert_eq!(tree.names(), ["out.txt"]);
}

#[test]
fn mir_stdin_names_stdin_in_its_diagnostics() {
    let tree = Tree::new("mir-stdin-broken", &[]);
    let named = ["-", "--stdin-filepath", "sub/virtual.rc"];
    for (src, at) in [
        (BROKEN, "3:7: R-SYN-001 syntax: "),
        (BROKEN_2027, "4:8: R-WF-003 undeclared: "),
    ] {
        for flags in [
            vec![],
            vec!["--json"],
            vec!["--dot"],
            vec!["--opt"],
            vec!["--stats"],
            vec!["--zero-burn"],
            vec!["-o", "out.txt"],
        ] {
            let r = mir(&tree, &[&["-"], &flags[..]].concat(), src);
            r.says(Exit::Diagnostics, &format!("-:{at}"));
            let r = mir(&tree, &[&named[..], &flags[..]].concat(), src);
            r.says(Exit::Diagnostics, &format!("sub/virtual.rc:{at}"));
        }
    }
    for args in [
        vec!["-"],
        vec!["-", "--json"],
        vec!["--stdin-filepath", "v.rc", "-"],
        vec!["-", "-o", "out.txt"],
    ] {
        mir_at(tree.path(), &args, INVALID_UTF8).says(Exit::Io, "recant: stdin: ");
    }
    assert!(tree.names().is_empty(), "{:?}", tree.names());
}

#[test]
fn mir_stdin_filepath_resolves_imports_from_its_directory() {
    let tree = Tree::new(
        "mir-stdin-filepath",
        &[("dir/lib.rc", LIB), ("dir/real.rc", IMPORTER)],
    );
    let other = tree.path().join("other");
    fs::create_dir(&other).expect("another directory");
    mir(&tree, &["-"], IMPORTER).says(Exit::Diagnostics, "-:2:1: R-WF-025 import: ");
    let on_disk = mir(&tree, &["dir/real.rc"], "");
    let want = on_disk.ok();
    assert!(want.contains("+= 2\n"), "{want}");
    let named = ["--stdin-filepath", "dir/virtual.rc"];
    for flags in [&[][..], &["--json"], &["--stats"], &["--opt", "--invert"]] {
        let on_disk = mir(&tree, &[&["dir/real.rc"], flags].concat(), "");
        let piped = mir(&tree, &[&named[..], &["-"], flags].concat(), IMPORTER);
        assert_eq!(piped.ok(), on_disk.ok(), "{flags:?}");
    }

    let abs = tree.path().join("dir/virtual.rc");
    let abs = abs.to_str().expect("UTF-8 path");
    let away = mir_at(&other, &["-", "--stdin-filepath", abs], IMPORTER.as_bytes());
    assert_eq!(away.ok(), want);
    let wrong = ["-", "--stdin-filepath", "dir/virtual.rc"];
    let wrong = mir_at(&other, &wrong, IMPORTER.as_bytes());
    wrong.says(Exit::Diagnostics, "dir/virtual.rc:2:1: R-WF-025 import: ");
    let nowhere = mir(&tree, &["-", "--stdin-filepath", "nope/deep/v.rc"], CLEAN);
    assert_eq!(nowhere.ok(), mir(&tree, &["-"], CLEAN).ok());
    assert_eq!(tree.names(), ["dir", "other"]);
    assert!(!tree.path().join("dir/virtual.rc").exists());
    assert!(!tree.path().join("nope").exists());
}

#[test]
fn mir_dash_after_the_terminator_is_a_file_named_dash() {
    let tree = Tree::new("mir-stdin-literal", &[("two.rc", TWO)]);
    let missing = mir(&tree, &["--", "-"], CLEAN);
    missing.says(Exit::Io, "recant: -: ");
    assert!(missing.err.contains("No such file"), "{}", missing.show());
    fs::write(tree.path().join("-"), BROKEN).expect("a file named -");
    mir(&tree, &["--", "-"], CLEAN).says(Exit::Diagnostics, "-:3:7: R-SYN-001");
    fs::write(tree.path().join("-"), TWO).expect("a file named -");
    let on_disk = mir(&tree, &["two.rc", "--json"], "");
    let literal = mir_at(tree.path(), &["--json", "--", "-"], INVALID_UTF8);
    assert_eq!(literal.ok(), on_disk.ok());
    for out in ["-", "./-"] {
        let r = mir_at(tree.path(), &["-o", out, "--", "-"], INVALID_UTF8);
        let want = format!("recant: `-o {out}` would overwrite the input (");
        r.says(Exit::Usage, &want);
    }
    let dash = fs::read_to_string(tree.path().join("-")).expect("the file named -");
    assert_eq!(dash, TWO);
    let piped_beside_dash = mir(&tree, &["-"], CLEAN);
    assert_eq!(piped_beside_dash.ok(), mir(&tree, &["-"], CLEAN).ok());
    assert!(piped_beside_dash.out.starts_with("vars x\n"));
    let over = mir(&tree, &["-", "-o", "-"], CLEAN);
    assert_eq!(over.ok(), "");
    let dash = fs::read_to_string(tree.path().join("-")).expect("the file named -");
    assert_eq!(dash, piped_beside_dash.out);
    assert_eq!(tree.names(), ["-", "two.rc"]);
}

#[test]
fn mir_stdin_conflicts_are_usage_errors() {
    let tree = Tree::new("mir-stdin-usage", &[("b.rc", CLEAN), ("c.rc", CLEAN)]);
    let both = "stdin `-` and the file `b.rc` together: `mir` takes one input";
    for (args, want) in [
        (vec![], "no input file"),
        (vec!["--json"], "no input file"),
        (vec!["-", "-"], "stdin `-` cannot be given twice"),
        (vec!["b.rc", "-"], both),
        (vec!["-", "b.rc"], both),
        (vec!["b.rc", "c.rc"], "a second file `c.rc`"),
        (vec!["--", "b.rc", "-"], "a second file `-`"),
        (vec!["--stdin-filepath", "a.rc"], "no input file"),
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
            "`mir` takes no flag `--stdin-filepath=`",
        ),
        (
            vec!["-", "--stdin-filepath"],
            "`--stdin-filepath` needs a value",
        ),
        (
            vec!["-", "--stdin-filepath", "a.rc", "--stdin-filepath", "b.rc"],
            "`--stdin-filepath` is given twice",
        ),
        (
            vec!["-", "--dot", "--json"],
            "--dot and --json cannot be combined",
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
            vec!["-", "--stdin-filepath", "virtual.rc", "-o", "virtual.rc"],
            "`-o virtual.rc` would overwrite the input",
        ),
    ] {
        let r = mir_at(tree.path(), &args, INVALID_UTF8);
        r.says(Exit::Usage, &format!("recant: {want} ("));
    }
    assert_eq!(fs::read_to_string(tree.path().join("b.rc")).unwrap(), CLEAN);
    assert_eq!(tree.names(), ["b.rc", "c.rc"]);
}

#[test]
fn mir_help_man_and_completions_list_stdin() {
    let tree = Tree::new("mir-stdin-help", &[]);
    let help = recant_in(tree.path(), &["--help"]);
    assert_eq!(help.code, Exit::Ok, "{help:?}");
    for want in [
        "  recant mir FILE.rc [--opt [--opt-pebble]] [--opt-park] [--opt-sched] [--dot | --json] [--proc NAME] [--stats | --callgraph]\n                 [--invert] [--zero-burn] [-o OUT]\n                 [--stdin-filepath PATH] (input: FILE.rc|-)\n",
        "-o OUT writes the output to OUT.\n             - reads the one source from stdin, after -- it is a file named -;\n             --stdin-filepath PATH names stdin in diagnostics and refusals and resolves\n             its imports from PATH's directory\n",
    ] {
        assert!(help.out.contains(want), "{want}: {}", help.out);
    }
    let man = recant_in(tree.path(), &["man", "recant"]);
    assert_eq!((man.code, man.err.as_str()), (Exit::Ok, ""), "{man:?}");
    let text = man.out.replace("\\-", "-");
    for want in [
        ".B mir\nPrint a program's lowered R-MIR representation\nPassing - instead of a file reads one source from standard input;\nafter -- it is a file named -.\n.BI --stdin-filepath \" PATH\"\nnames that source in diagnostics and refusals and resolves its\nimports from the directory of PATH.\n",
        "the project, or in mir, where it resolves imports",
    ] {
        assert!(text.contains(want), "{want}: {text}");
    }
    for (shell, want) in [
        (
            "bash",
            "\"--opt --opt-pebble --opt-park --opt-sched --dot --json --proc --stats --callgraph --invert --zero-burn -o --stdin-filepath\"",
        ),
        ("zsh", "'--stdin-filepath[Name stdin (-)"),
        (
            "fish",
            "subcommand_from mir' -l stdin-filepath -r -d 'Name stdin (-)",
        ),
    ] {
        let r = recant_in(tree.path(), &["completions", shell]);
        assert_eq!(r.code, Exit::Ok, "{r:?}");
        assert!(r.out.contains(want), "{shell}: {}", r.out);
    }
    assert!(tree.names().is_empty(), "{:?}", tree.names());
}

#[test]
fn mir_manifest_dependencies_stats_and_json_match_file_and_stdin() {
    let manifest =
        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n\n[dependencies]\ndep = \"vendor/dep\"\n";
    let leaf = "edition \"2027\"\nconst BASE: u32 = 10\nstruct Inner { v: u32 }\n";
    let lib = "edition \"2027\"\nimport \"leaf.rc\"\nconst fn offset(k: u32) -> u32 { BASE + k }\nstruct Pair { a: Inner, b: u32 }\nfn bump(x: &mut u32) {\n  x += BASE\n}\n";
    let main = "edition \"2027\"\nimport \"dep/lib.rc\" as dep\nconst N: u32 = dep::offset(5)\np: dep::Pair\narr: [u32; 4]\nfn main() {\n  local scratch: [u32; 2] {\n    cant dep::bump(&mut p.b)\n    arr[0] += N\n    scratch[0] += 1\n    scratch[0] -= 1\n  } delocal scratch\n}\n";
    let tree = Tree::new(
        "mir-manifest-deps",
        &[
            ("recant.toml", manifest),
            ("vendor/dep/src/leaf.rc", leaf),
            ("vendor/dep/src/lib.rc", lib),
            ("main.rc", main),
        ],
    );
    for extra in [
        &["--stats"][..],
        &["--json"],
        &["--stats", "--json"],
        &["--invert", "--json"],
        &["--zero-burn", "--stats"],
    ] {
        let mut f_args = vec!["main.rc"];
        f_args.extend_from_slice(extra);
        let mut s_args = vec!["-", "--stdin-filepath", "virtual.rc"];
        s_args.extend_from_slice(extra);
        let from_file = mir(&tree, &f_args, "");
        let from_stdin = mir(&tree, &s_args, main);
        assert_eq!(from_stdin.ok(), from_file.ok(), "{extra:?}");
    }
    let opt_file = mir(&tree, &["main.rc", "--opt", "--stats"], "");
    let opt_stdin = mir(
        &tree,
        &["-", "--stdin-filepath", "virtual.rc", "--opt", "--stats"],
        main,
    );
    assert_eq!(opt_file.code, Some(Exit::Ok as i32), "{}", opt_file.show());
    assert_eq!(opt_stdin.code, opt_file.code, "{}", opt_stdin.show());
    assert_eq!(opt_stdin.out, opt_file.out, "{}", opt_stdin.show());
    assert_eq!(opt_stdin.err, opt_file.err, "{}", opt_stdin.show());
    assert!(
        opt_file.err.is_empty() || opt_file.err.starts_with(recant_cli::certify::NO_Z3),
        "{}",
        opt_file.show()
    );
    let json = mir(&tree, &["main.rc", "--json"], "");
    assert!(json.ok().contains("\"memory\":6"), "{}", json.show());
    let stats = mir(&tree, &["main.rc", "--stats", "--json"], "");
    assert!(stats.ok().contains("\"memory\":6"), "{}", stats.show());
    assert!(!tree.path().join("virtual.rc").exists());
}

#[test]
fn mir_raw_memory_with_named_and_flat_runs_computes_memory_once() {
    let manifest =
        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n\n[dependencies]\ndep = \"vendor/dep\"\n";
    let lib = "const STEP = 1\n";
    let raw = "// run: { r = 0 } -> { r = 0 }\n// run: [0, 0, 0] m [5, 6, 7] -> [12, 0, 0] m [5, 6, 7]\nimport \"dep/lib.rc\"\nr s t\nprocedure main\n  s ^= m[0];\n  t ^= m[2];\n  r += s + t;\n  t ^= m[2];\n  s ^= m[0]\n";
    let tree = Tree::new(
        "mir-raw-named-runs",
        &[
            ("recant.toml", manifest),
            ("vendor/dep/src/lib.rc", lib),
            ("raw.rc", raw),
        ],
    );
    for extra in [&["--json"][..], &["--stats"], &["--stats", "--json"]] {
        let mut f_args = vec!["raw.rc"];
        f_args.extend_from_slice(extra);
        let mut s_args = vec!["-", "--stdin-filepath", "virtual.rc"];
        s_args.extend_from_slice(extra);
        let from_file = mir(&tree, &f_args, "");
        let from_stdin = mir(&tree, &s_args, raw);
        assert_eq!(from_stdin.ok(), from_file.ok(), "{extra:?}");
    }
    let json = mir(&tree, &["raw.rc", "--json"], "");
    assert!(json.ok().contains("\"memory\":3"), "{}", json.show());
    let stats_json = mir(&tree, &["raw.rc", "--stats", "--json"], "");
    assert!(
        stats_json.ok().contains("\"memory\":3"),
        "{}",
        stats_json.show()
    );
    assert!(!tree.path().join("virtual.rc").exists());
}
