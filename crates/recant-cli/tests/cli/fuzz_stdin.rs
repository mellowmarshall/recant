#![doc = "`recant fuzz -` (#1852) fuzzes one source from standard input,"]
#![doc = "`--stdin-filepath PATH` names it and resolves imports and projects,"]
#![doc = "and `-- -` is a file named `-` that never reads standard input."]

use crate::support::{Temp, recant_in};
use recant_cli::exit::Exit;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const CLEAN_2027: &str = "\
edition \"2027\"
x: u32
y: u32
fn main()
  ensures x == old(x)
{
  x += y
  x -= y
}
";

const BUGGY_2027: &str = "\
edition \"2027\"
x: u32
y: u32
fn main()
  ensures old(x) < 7
{
  x += y
  x -= y
}
";

const BURN_2027: &str = "\
edition \"2027\"
x: u32
fn main() {
  burn x
}
";

const BROKEN_2027: &str = "\
edition \"2027\"
x: u32
fn main() {
  x += z
}
";

const LIB: &str = "\
edition \"2027\"
const K: u32 = 3
struct Pair {
  a: u32,
  b: u32,
}
fn step(p: &mut Pair) {
  p.a += K
  p.a -= K
}
";

const IMPORTER_CLEAN: &str = "\
edition \"2027\"
import \"lib.rc\" as lib
p: lib::Pair
arr: [u32; 4]
fn main()
  ensures p.a == old(p.a)
{
  cant lib::step(&mut p)
  arr[0] += lib::K
  arr[0] -= lib::K
}
";

const IMPORTER_BUGGY: &str = "\
edition \"2027\"
import \"lib.rc\" as lib
p: lib::Pair
fn main()
  ensures old(p.a) < 5
{
  cant lib::step(&mut p)
}
";

const PKG_MANIFEST: &str = "\
[package]
name = 'app'
version = '1'
[dependencies]
dep = 'vendor'
";

const PKG_IMPORTER: &str = "\
edition \"2027\"
import \"dep/lib.rc\" as lib
p: lib::Pair
fn main()
  ensures p.a == old(p.a)
{
  cant lib::step(&mut p)
}
";

const INVALID_UTF8: &[u8] = &[0xff, 0xfe, b'\n'];

#[doc = "Fresh scratch directory created exclusively for one test and removed on drop."]
struct Tree(PathBuf);

impl Tree {
    fn new(tag: &str, files: &[(&str, &str)]) -> Self {
        let base = std::env::temp_dir();
        let pid = std::process::id();
        let path = (0..1024u32)
            .find_map(|attempt| {
                let candidate = base.join(format!("recant-cli-{tag}-{pid}-{attempt}"));
                match fs::create_dir(&candidate) {
                    Ok(()) => Some(candidate),
                    Err(e) if e.kind() == io::ErrorKind::AlreadyExists => None,
                    Err(e) => panic!("create scratch {}: {e}", candidate.display()),
                }
            })
            .expect("unique scratch directory");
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

#[doc = "Result of running `recant fuzz ARGS` with bytes piped to standard input."]
struct Piped {
    code: Option<i32>,
    out: String,
    err: String,
}

impl Piped {
    fn show(&self) -> String {
        format!("{:?}\n{}\n{}", self.code, self.out, self.err)
    }

    #[track_caller]
    fn ok(&self) -> &str {
        assert_eq!(self.code, Some(Exit::Ok as i32), "{}", self.show());
        assert_eq!(self.err, "", "{}", self.show());
        &self.out
    }

    #[track_caller]
    fn says(&self, exit: Exit, want: &str) {
        assert_eq!(self.code, Some(exit as i32), "{}", self.show());
        assert_eq!(self.out, "", "{}", self.show());
        assert!(self.err.starts_with(want), "{want}: {}", self.show());
    }
}

fn fuzz_bytes(dir: &Path, args: &[&str], input: &[u8]) -> Piped {
    let source = Temp::new("fuzz-stdin-input");
    fs::write(source.path(), input).expect("stdin file");
    let o = Command::new(env!("CARGO_BIN_EXE_recant"))
        .arg("fuzz")
        .args(args)
        .current_dir(dir)
        .stdin(fs::File::open(source.path()).expect("stdin file"))
        .output()
        .expect("the binary runs");
    Piped {
        code: o.status.code(),
        out: String::from_utf8_lossy(&o.stdout).into_owned(),
        err: String::from_utf8_lossy(&o.stderr).into_owned(),
    }
}

fn fuzz_pipe(tree: &Tree, args: &[&str], src: &str) -> Piped {
    fuzz_bytes(tree.path(), args, src.as_bytes())
}

#[doc = "Run `recant fuzz ARGS` with an open stdin pipe and a 5s bound, proving stdin stays unread."]
fn fuzz_unread_stdin(tree: &Tree, args: &[&str]) -> Piped {
    let mut child = Command::new(env!("CARGO_BIN_EXE_recant"))
        .arg("fuzz")
        .args(args)
        .current_dir(tree.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn recant fuzz");
    let _hold_stdin = child.stdin.take().expect("piped stdin");
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if child.try_wait().expect("poll child").is_some() {
            break;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("recant fuzz {args:?} blocked reading stdin");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let o = child.wait_with_output().expect("collect output");
    Piped {
        code: o.status.code(),
        out: String::from_utf8_lossy(&o.stdout).into_owned(),
        err: String::from_utf8_lossy(&o.stderr).into_owned(),
    }
}

fn parse_replay_args(line: &str) -> Vec<String> {
    let rest = line
        .strip_prefix("replay: recant fuzz ")
        .expect("replay command prefix");
    let mut out = Vec::new();
    let mut current = String::new();
    let mut in_quote = false;
    for ch in rest.chars() {
        match ch {
            '\'' => in_quote = !in_quote,
            ' ' if !in_quote => {
                if !current.is_empty() {
                    out.push(std::mem::take(&mut current));
                }
            }
            _ => current.push(ch),
        }
    }
    if !current.is_empty() {
        out.push(current);
    }
    out
}

#[test]
fn fuzz_stdin_matches_file_across_pass_json_opt_sets_replay_and_corpus() {
    let tree = Tree::new(
        "fuzz-stdin-parity",
        &[("clean.rc", CLEAN_2027), ("buggy.rc", BUGGY_2027)],
    );

    for flags in [
        &["--iterations", "8", "--engine", "mir"][..],
        &["--iterations", "8", "--engine", "both", "--json"],
        &["--iterations", "8", "--engine", "mir", "--opt", "--json"],
        &[
            "--iterations",
            "8",
            "--engine",
            "mir",
            "--set",
            "x=5",
            "--named",
            "--json",
        ],
        &["--engine", "mir", "--replay", "3,4", "--json"],
        &[
            "--engine",
            "mir",
            "--replay",
            "{ x = 3, y = 4 }",
            "--named",
            "--json",
        ],
        &[
            "--iterations",
            "4",
            "--engine",
            "mir",
            "--zero-burn",
            "--json",
        ],
    ] {
        let stdin_args = [&["-", "--stdin-filepath", "clean.rc"], flags].concat();
        let file_args = [&["clean.rc"], flags].concat();
        assert_eq!(
            fuzz_pipe(&tree, &stdin_args, CLEAN_2027).ok(),
            fuzz_pipe(&tree, &file_args, "").ok(),
            "clean.rc flags={flags:?}"
        );
    }

    let bare_pass = fuzz_pipe(
        &tree,
        &["-", "--iterations", "4", "--engine", "mir", "--json"],
        CLEAN_2027,
    );
    assert!(
        bare_pass.ok().contains("\"passed\":true"),
        "{}",
        bare_pass.out
    );

    let corpus_dir = tree.path().join("seeds");
    let corpus_str = corpus_dir.to_str().expect("utf8 path");
    let saved_fail = fuzz_pipe(
        &tree,
        &[
            "-",
            "--iterations",
            "16",
            "--engine",
            "mir",
            "--named",
            "--corpus",
            corpus_str,
        ],
        BUGGY_2027,
    );
    assert_eq!(saved_fail.code, Some(Exit::Diagnostics as i32));
    assert!(saved_fail.out.contains("FAIL "), "{}", saved_fail.out);
    assert!(
        saved_fail.out.contains("named_input: "),
        "{}",
        saved_fail.out
    );
    assert!(
        saved_fail.out.contains("corpus saved: "),
        "{}",
        saved_fail.out
    );

    let replay_line = saved_fail
        .out
        .lines()
        .find(|l| l.starts_with("replay: "))
        .expect("replay line");
    assert!(
        replay_line.starts_with("replay: recant fuzz - --seed "),
        "{replay_line}"
    );
    let replay_args_owned = parse_replay_args(replay_line);
    let replay_args: Vec<&str> = replay_args_owned.iter().map(String::as_str).collect();
    let replayed = fuzz_pipe(&tree, &replay_args, BUGGY_2027);
    assert_eq!(replayed.code, Some(Exit::Diagnostics as i32));
    assert!(
        replayed.out.contains("replay start store:"),
        "{}",
        replayed.out
    );

    let replayed_corpus = fuzz_pipe(
        &tree,
        &[
            "-",
            "--iterations",
            "4",
            "--engine",
            "mir",
            "--corpus",
            corpus_str,
        ],
        BUGGY_2027,
    );
    assert_eq!(replayed_corpus.code, Some(Exit::Diagnostics as i32));
    assert!(
        replayed_corpus.out.contains("corpus_replayed=1")
            && replayed_corpus.out.contains("corpus file: "),
        "{}",
        replayed_corpus.out
    );
}

#[test]
fn fuzz_stdin_filepath_resolves_imports_packages_replay_diagnostics_and_zero_burn() {
    let tree = Tree::new(
        "fuzz-stdin-filepath",
        &[
            ("dir/lib.rc", LIB),
            ("proj/recant.toml", PKG_MANIFEST),
            ("proj/vendor/lib.rc", LIB),
        ],
    );

    let on_disk = {
        let f = tree.path().join("dir/real.rc");
        fs::write(&f, IMPORTER_CLEAN).expect("write dir/real.rc");
        let out = fuzz_pipe(
            &tree,
            &[
                "dir/real.rc",
                "--iterations",
                "8",
                "--engine",
                "mir",
                "--opt",
                "--set",
                "p.a=4",
                "--named",
                "--json",
            ],
            "",
        )
        .ok()
        .to_owned();
        fs::remove_file(&f).expect("remove dir/real.rc");
        out
    };
    let piped = fuzz_pipe(
        &tree,
        &[
            "-",
            "--stdin-filepath",
            "dir/real.rc",
            "--iterations",
            "8",
            "--engine",
            "mir",
            "--opt",
            "--set",
            "p.a=4",
            "--named",
            "--json",
        ],
        IMPORTER_CLEAN,
    );
    assert_eq!(piped.ok(), on_disk);

    let flag_before_dash = fuzz_pipe(
        &tree,
        &[
            "--stdin-filepath",
            "proj/src/virtual.rc",
            "-",
            "--iterations",
            "4",
            "--engine",
            "mir",
            "--json",
        ],
        PKG_IMPORTER,
    );
    assert!(
        flag_before_dash.ok().contains("\"passed\":true"),
        "{}",
        flag_before_dash.out
    );

    let dual_alias_src = "\
edition \"2027\"
import \"lib.rc\" as a
import \"lib.rc\" as b
p: a::Pair
q: b::Pair
fn main()
  ensures p.a == old(p.a) && q.a == old(q.a)
{
  cant a::step(&mut p)
  cant b::step(&mut q)
}
";
    let dual_alias = fuzz_pipe(
        &tree,
        &[
            "-",
            "--stdin-filepath",
            "dir/virtual.rc",
            "--iterations",
            "4",
            "--engine",
            "mir",
            "--json",
        ],
        dual_alias_src,
    );
    assert!(
        dual_alias.ok().contains("\"passed\":true"),
        "{}",
        dual_alias.out
    );

    let fail_virtual = fuzz_pipe(
        &tree,
        &[
            "-",
            "--stdin-filepath",
            "dir/virtual.rc",
            "--iterations",
            "16",
            "--engine",
            "mir",
            "--named",
        ],
        IMPORTER_BUGGY,
    );
    assert_eq!(fail_virtual.code, Some(Exit::Diagnostics as i32));
    let replay_line = fail_virtual
        .out
        .lines()
        .find(|l| l.starts_with("replay: "))
        .expect("virtual replay line");
    assert!(
        replay_line.starts_with("replay: recant fuzz - --stdin-filepath 'dir/virtual.rc' --seed "),
        "{replay_line}"
    );
    let replay_args_owned = parse_replay_args(replay_line);
    let replay_args: Vec<&str> = replay_args_owned.iter().map(String::as_str).collect();
    let replayed = fuzz_pipe(&tree, &replay_args, IMPORTER_BUGGY);
    assert_eq!(replayed.code, Some(Exit::Diagnostics as i32));
    assert!(
        replayed.out.contains("replay start store:"),
        "{}",
        replayed.out
    );

    let zb_bare = fuzz_pipe(&tree, &["-", "--engine", "mir", "--zero-burn"], BURN_2027);
    assert_eq!(zb_bare.code, Some(Exit::Diagnostics as i32));
    assert!(
        zb_bare
            .out
            .contains("zero_burn: - contains 1 burn/unburn instruction(s)"),
        "{}",
        zb_bare.out
    );
    assert!(
        zb_bare.out.contains("replay: recant fuzz - --seed "),
        "{}",
        zb_bare.out
    );

    let zb_named = fuzz_pipe(
        &tree,
        &[
            "-",
            "--stdin-filepath",
            "dir/virtual.rc",
            "--engine",
            "mir",
            "--zero-burn",
            "--json",
        ],
        BURN_2027,
    );
    assert_eq!(zb_named.code, Some(Exit::Diagnostics as i32));
    assert!(
        zb_named
            .out
            .contains("dir/virtual.rc contains 1 burn/unburn instruction(s)"),
        "{}",
        zb_named.out
    );
    assert!(
        zb_named
            .out
            .contains("recant fuzz - --stdin-filepath 'dir/virtual.rc'"),
        "{}",
        zb_named.out
    );

    fuzz_pipe(&tree, &["-"], BROKEN_2027).says(Exit::Diagnostics, "-:4:8: ");
    fuzz_pipe(
        &tree,
        &["-", "--stdin-filepath", "dir/virtual.rc"],
        BROKEN_2027,
    )
    .says(Exit::Diagnostics, "dir/virtual.rc:4:8: ");
    fuzz_bytes(tree.path(), &["-"], INVALID_UTF8).says(Exit::Io, "recant: stdin:");
}

#[test]
fn fuzz_literal_dash_reads_file_emits_runnable_replay_and_errors_precede_stdin() {
    let tree = Tree::new(
        "fuzz-stdin-usage",
        &[
            ("-", BUGGY_2027),
            ("a.rc", CLEAN_2027),
            ("not_a_dir", "plain file\n"),
            ("broken_proj/recant.toml", "[package\n"),
        ],
    );

    let literal = fuzz_unread_stdin(&tree, &["--iterations", "16", "--engine", "mir", "--", "-"]);
    assert_eq!(literal.code, Some(Exit::Diagnostics as i32));
    assert_eq!(literal.err, "");
    let replay_line = literal
        .out
        .lines()
        .find(|l| l.starts_with("replay: "))
        .expect("literal dash replay line");
    assert!(
        replay_line.starts_with("replay: recant fuzz --seed ") && replay_line.ends_with(" -- '-'"),
        "{replay_line}"
    );
    let replay_args_owned = parse_replay_args(replay_line);
    let replay_args: Vec<&str> = replay_args_owned.iter().map(String::as_str).collect();
    let replayed = fuzz_unread_stdin(&tree, &replay_args);
    assert_eq!(replayed.code, Some(Exit::Diagnostics as i32));
    assert_eq!(replayed.err, "");
    assert!(
        replayed.out.contains("replay start store:"),
        "{}",
        replayed.out
    );

    for (args, exit, want) in [
        (
            &["-", "-"][..],
            Exit::Usage,
            "recant: stdin `-` cannot be given twice",
        ),
        (
            &["-", "a.rc"],
            Exit::Usage,
            "recant: stdin `-` and the file `a.rc` together: `fuzz` takes one input",
        ),
        (
            &["a.rc", "-"],
            Exit::Usage,
            "recant: stdin `-` and the file `a.rc` together: `fuzz` takes one input",
        ),
        (
            &["-", "--", "-"],
            Exit::Usage,
            "recant: stdin `-` and the file `-` together: `fuzz` takes one input",
        ),
        (
            &["a.rc", "--stdin-filepath", "x.rc"],
            Exit::Usage,
            "recant: --stdin-filepath requires stdin `-`",
        ),
        (
            &["--stdin-filepath", "x.rc", "--", "-"],
            Exit::Usage,
            "recant: --stdin-filepath requires stdin `-`",
        ),
        (
            &["-", "--stdin-filepath", ""],
            Exit::Usage,
            "recant: --stdin-filepath needs a non-empty PATH",
        ),
        (
            &["-", "--stdin-filepath"],
            Exit::Usage,
            "recant: --stdin-filepath needs a value",
        ),
        (
            &["-", "--stdin-filepath", "a.rc", "--stdin-filepath", "b.rc"],
            Exit::Usage,
            "recant: --stdin-filepath is given twice",
        ),
        (
            &["-", "--replay", "0", "--set", "x=1"],
            Exit::Usage,
            "recant: --set cannot be combined with --replay",
        ),
        (
            &["-", "--replay", "0", "--corpus", "seeds"],
            Exit::Usage,
            "recant: --corpus cannot be combined with --replay",
        ),
        (
            &["-", "--corpus", "not_a_dir"],
            Exit::Usage,
            "recant: --corpus not_a_dir is not a directory",
        ),
        (
            &["-", "--replay", "{"],
            Exit::Usage,
            "recant: --replay `{`: want `{ PATH = VALUE, ... }`",
        ),
        (
            &["-", "--replay", "{ x }"],
            Exit::Usage,
            "recant: --replay: `x`: want `PATH = VALUE`",
        ),
        (
            &["-", "--replay", "{ x = }"],
            Exit::Usage,
            "recant: --replay: `x =`: empty value",
        ),
        (
            &["-", "--replay", "{ x == 1 }"],
            Exit::Usage,
            "recant: --replay: `x == 1`: want `PATH = VALUE`",
        ),
        (
            &["-", "--replay", "{ x = 1 = 2 }"],
            Exit::Usage,
            "recant: --replay: `x = 1 = 2`: want `PATH = VALUE`",
        ),
        (
            &["-", "--replay", "{ = 1 }"],
            Exit::Usage,
            "recant: --replay: `= 1`: empty path",
        ),
        (
            &["-", "--replay", "{ , }"],
            Exit::Usage,
            "recant: --replay: empty entry: want `{ PATH = VALUE, ... }`",
        ),
        (
            &["-", "--stdin-filepath", "broken_proj/src/a.rc"],
            Exit::Diagnostics,
            "recant: ",
        ),
    ] {
        fuzz_unread_stdin(&tree, args).says(exit, want);
    }

    for args in [
        &["-", "--corpus", "not_a_dir"][..],
        &["-", "--replay", "{"],
        &["-", "--replay", "{ x }"],
        &["-", "--replay", "{ x = }"],
        &["-", "--replay", "{ x == 1 }"],
        &["-", "--replay", "{ x = 1 = 2 }"],
        &["-", "--stdin-filepath", "broken_proj/src/a.rc"],
    ] {
        let res = fuzz_bytes(tree.path(), args, INVALID_UTF8);
        assert_ne!(
            res.code,
            Some(Exit::Io as i32),
            "should fail before reading stdin: {}",
            res.show()
        );
    }
}

#[test]
fn fuzz_help_man_and_completions_list_stdin() {
    let tree = Tree::new("fuzz-stdin-help", &[]);
    let help = recant_in(tree.path(), &["--help"]);
    assert_eq!(help.code, Exit::Ok, "{help:?}");
    for want in [
        "  recant fuzz FILE.rc [--iterations N] [--seed S] [--engine mir|emu|both] [--max-steps K] [--opt]\n                     [--set PATH=VALUE ... | --replay W,W,... | --replay '{ PATH = VALUE, ... }']\n                     [--corpus DIR] [--no-shrink] [--max-attempts N] [--named] [--json] [--zero-burn]\n                     [--stdin-filepath PATH] (input: FILE.rc|-)\n",
        "- reads the one source from stdin, after -- it is a file named -;\n             --stdin-filepath PATH names stdin in diagnostics, refusals and replay commands\n             and resolves its imports and project from PATH's directory.\n",
    ] {
        assert!(help.out.contains(want), "{want}: {}", help.out);
    }
    let man = recant_in(tree.path(), &["man", "recant"]);
    assert_eq!((man.code, man.err.as_str()), (Exit::Ok, ""), "{man:?}");
    let text = man.out.replace("\\-", "-");
    for want in [
        ".B fuzz\nFuzz contracts, reversal, engines and optimizer equivalence with shrinking\nPassing - instead of a file fuzzes one source from standard input;\nafter -- it is a file named -.\n.BI --stdin-filepath \" PATH\"\nnames that source in diagnostics, refusals and replay commands\nand resolves its imports and its project from the directory of PATH.\n",
        "or in fuzz, where it resolves imports and the project",
    ] {
        assert!(text.contains(want), "{want}: {text}");
    }
    for (shell, want) in [
        (
            "bash",
            "\"--opt --replay --set --named --iterations --seed --engine --max-steps --corpus --no-shrink --max-attempts --json --zero-burn --stdin-filepath\"",
        ),
        (
            "fish",
            "subcommand_from fuzz' -l stdin-filepath -r -d 'Name stdin (-)",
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
        .split_once("        fuzz)\n")
        .and_then(|(_, rest)| rest.split_once("\n          ;;"))
        .map(|(body, _)| body)
        .expect("zsh fuzz branch");
    assert!(
        branch.contains("'--stdin-filepath[")
            && branch.contains("or in fuzz, where it resolves imports and the project"),
        "zsh fuzz branch: {branch}"
    );
    assert!(tree.names().is_empty(), "{:?}", tree.names());
}
