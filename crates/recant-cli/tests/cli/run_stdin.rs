#![doc = "`recant run -` (#1839) executes one source from standard input,"]
#![doc = "`--stdin-filepath PATH` names it and resolves its imports,"]
#![doc = "and `-- -` is a file named `-` that never reads standard input."]

use crate::support::{Temp, recant_in};
use recant_cli::exit::Exit;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const CLEAN_2027: &str = "edition \"2027\"\nx: u32\nfn main() {\n  x += 1\n}\n";
const ARRAY_2027: &str = "edition \"2027\"\na: [u32; 4]\nfn main() {\n  a[2] += 9\n}\n";
const IO_2027: &str =
    "edition \"2027\"\nx: u32\nfn main() {\n  in_exch x\n  x += 1\n  out_commit x\n}\n";
const BURN: &str = "a b\n\nprocedure main\n  if a == 0 then skip else b += a; burn a fi b == 0\n";
const BROKEN_2027: &str = "edition \"2027\"\nx: u32\nfn main() {\n  x += y\n}\n";
const LIB: &str =
    "edition \"2027\"\nconst fn two() -> u32 { 2 }\nfn bump(v: &mut u32) {\n  v += two()\n}\n";
const IMPORTER: &str = "edition \"2027\"\nimport \"lib.rc\" as lib\nx: u32\nfn main() {\n  cant lib::bump(&mut x)\n}\n";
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

#[doc = "Result of running `recant run ARGS` with bytes piped to standard input."]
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

fn run_bytes(dir: &Path, args: &[&str], input: &[u8]) -> Piped {
    let source = Temp::new("run-stdin-input");
    fs::write(source.path(), input).expect("stdin file");
    let o = Command::new(env!("CARGO_BIN_EXE_recant"))
        .arg("run")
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

fn run_bytes_metered(dir: &Path, args: &[&str], input: &[u8]) -> (Piped, u64) {
    let source = Temp::new("run-stdin-input");
    let meter = Temp::new("run-stdin-meter");
    fs::write(source.path(), input).expect("stdin file");
    let o = Command::new(env!("CARGO_BIN_EXE_recant"))
        .arg("run")
        .args(args)
        .current_dir(dir)
        .env("RECANT_METER_OUT", meter.path())
        .stdin(fs::File::open(source.path()).expect("stdin file"))
        .output()
        .expect("the binary runs");
    let raw = fs::read_to_string(meter.path()).expect("read meter");
    let work = recant_meter::read_work(&raw).expect("parse meter");
    (
        Piped {
            code: o.status.code(),
            out: String::from_utf8_lossy(&o.stdout).into_owned(),
            err: String::from_utf8_lossy(&o.stderr).into_owned(),
        },
        work.get(recant_meter::Unit::Parse),
    )
}

fn run_pipe_metered(tree: &Tree, args: &[&str], src: &str) -> (Piped, u64) {
    run_bytes_metered(tree.path(), args, src.as_bytes())
}

fn run_pipe(tree: &Tree, args: &[&str], src: &str) -> Piped {
    run_bytes(tree.path(), args, src.as_bytes())
}

#[doc = "Run `recant run ARGS` with an open stdin pipe that never closes, proving stdin is unread."]
fn run_unread_stdin(tree: &Tree, args: &[&str]) -> Piped {
    let mut child = Command::new(env!("CARGO_BIN_EXE_recant"))
        .arg("run")
        .args(args)
        .current_dir(tree.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the binary runs");
    let _keep_open = child.stdin.take();
    let deadline = Instant::now() + Duration::from_secs(5);
    let status = loop {
        if let Some(status) = child.try_wait().expect("poll child status") {
            break status;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("`recant run {args:?}` blocked waiting on stdin");
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    let mut out = String::new();
    let mut err = String::new();
    use std::io::Read as _;
    child
        .stdout
        .take()
        .unwrap()
        .read_to_string(&mut out)
        .unwrap();
    child
        .stderr
        .take()
        .unwrap()
        .read_to_string(&mut err)
        .unwrap();
    Piped {
        code: status.code(),
        out,
        err,
    }
}

#[test]
fn run_stdin_matches_file_across_engines_sets_named_trace_io_and_arrays() {
    let tree = Tree::new(
        "run-stdin-parity",
        &[
            ("clean.rc", CLEAN_2027),
            ("arr.rc", ARRAY_2027),
            ("io.rc", IO_2027),
        ],
    );

    for flags in [
        &[][..],
        &["--engine", "emu"],
        &["--engine", "both", "--round-trip"],
        &["--engine", "both", "--round-trip", "--json"],
        &["--backward", "--store", "1"],
        &["--opt"],
        &["--set", "x=5", "--named"],
        &["--set", "x=5", "--named", "--json"],
        &["--trace", "--trace-limit", "5"],
        &["--trace", "--trace-limit", "5", "--json"],
        &[
            "--set",
            "x=5",
            "--named",
            "--engine",
            "both",
            "--round-trip",
        ],
    ] {
        let stdin_args = [&["-"], flags].concat();
        let file_args = [&["clean.rc"], flags].concat();
        assert_eq!(
            run_pipe(&tree, &stdin_args, CLEAN_2027).ok(),
            run_pipe(&tree, &file_args, "").ok(),
            "flags: {flags:?}"
        );
    }

    for flags in [
        &[][..],
        &["--named"],
        &["--engine", "emu", "--named"],
        &["--engine", "both", "--round-trip", "--named"],
        &["--set", "a[2]=1", "--named", "--json"],
    ] {
        let stdin_args = [&["-"], flags].concat();
        let file_args = [&["arr.rc"], flags].concat();
        let got = run_pipe(&tree, &stdin_args, ARRAY_2027);
        assert_eq!(
            got.ok(),
            run_pipe(&tree, &file_args, "").ok(),
            "array flags: {flags:?}"
        );
    }

    for flags in [
        &["--input", "7"][..],
        &["--input", "7", "--engine", "emu"],
        &["--input", "7", "--json"],
    ] {
        let stdin_args = [&["-"], flags].concat();
        let file_args = [&["io.rc"], flags].concat();
        assert_eq!(
            run_pipe(&tree, &stdin_args, IO_2027).ok(),
            run_pipe(&tree, &file_args, "").ok(),
            "io flags: {flags:?}"
        );
    }
}

#[test]
fn run_stdin_filepath_resolves_imports_and_names_diagnostics_and_zero_burn() {
    let tree = Tree::new(
        "run-stdin-imports",
        &[("dir/lib.rc", LIB), ("dir/real.rc", IMPORTER)],
    );

    run_pipe(&tree, &["-"], IMPORTER).says(Exit::Diagnostics, "-:2:1: R-WF-025 import: ");

    for flags in [
        &[][..],
        &["--zero-burn"],
        &["--set", "x=3", "--named"],
        &[
            "--engine",
            "both",
            "--round-trip",
            "--named",
            "--json",
            "--zero-burn",
        ],
        &["--trace", "--zero-burn"],
    ] {
        let stdin_args = [&["-", "--stdin-filepath", "dir/virtual.rc"], flags].concat();
        let file_args = [&["dir/real.rc"], flags].concat();
        assert_eq!(
            run_pipe(&tree, &stdin_args, IMPORTER).ok(),
            run_pipe(&tree, &file_args, "").ok(),
            "import flags: {flags:?}"
        );
    }

    run_pipe(&tree, &["-"], BROKEN_2027).says(Exit::Diagnostics, "-:4:");
    run_pipe(
        &tree,
        &["-", "--stdin-filepath", "dir/virtual.rc"],
        BROKEN_2027,
    )
    .says(Exit::Diagnostics, "dir/virtual.rc:4:");

    run_pipe(&tree, &["-", "--zero-burn"], BURN)
        .says(Exit::Diagnostics, &format!("{REFUSED}-{COUNT}"));
    run_pipe(
        &tree,
        &["-", "--stdin-filepath", "dir/virtual.rc", "--zero-burn"],
        BURN,
    )
    .says(
        Exit::Diagnostics,
        &format!("{REFUSED}dir/virtual.rc{COUNT}"),
    );

    run_bytes(tree.path(), &["-"], INVALID_UTF8).says(Exit::Io, "recant: stdin:");
}

#[test]
fn run_literal_dash_reads_on_disk_file_and_never_reads_stdin() {
    let tree = Tree::new("run-stdin-literal", &[("-", CLEAN_2027)]);
    let got = run_pipe(&tree, &["--", "-"], BROKEN_2027);
    assert_eq!(got.ok(), "[1]\n");
    let open_pipe = run_unread_stdin(&tree, &["--", "-"]);
    assert_eq!(open_pipe.ok(), "[1]\n");
}

#[test]
fn run_stdin_usage_errors_fail_before_reading_stdin() {
    let tree = Tree::new("run-stdin-usage", &[("a.rc", CLEAN_2027)]);
    for (args, want) in [
        (&["-", "-"][..], "recant: stdin `-` cannot be given twice"),
        (
            &["-", "a.rc"],
            "recant: stdin `-` and the file `a.rc` together: `run` takes one input",
        ),
        (
            &["a.rc", "-"],
            "recant: stdin `-` and the file `a.rc` together: `run` takes one input",
        ),
        (
            &["-", "--", "-"],
            "recant: stdin `-` and the file `-` together: `run` takes one input",
        ),
        (
            &["a.rc", "--stdin-filepath", "x.rc"],
            "recant: --stdin-filepath requires stdin `-`",
        ),
        (
            &["--stdin-filepath", "x.rc", "--", "-"],
            "recant: --stdin-filepath requires stdin `-`",
        ),
        (
            &["-", "--stdin-filepath", ""],
            "recant: --stdin-filepath needs a non-empty PATH",
        ),
        (
            &["-", "--stdin-filepath"],
            "recant: `--stdin-filepath` needs a value",
        ),
        (
            &["-", "--stdin-filepath", "a.rc", "--stdin-filepath", "b.rc"],
            "recant: `--stdin-filepath` is given twice",
        ),
        (
            &["-", "--set", "x=1", "--store", "0"],
            "recant: --set cannot be combined with --store",
        ),
        (
            &["-", "--round-trip", "--backward"],
            "recant: --round-trip cannot be combined with --backward",
        ),
        (
            &["-", "--engine", "emu", "--trace"],
            "recant: --trace requires --engine mir",
        ),
    ] {
        run_unread_stdin(&tree, args).says(Exit::Usage, want);
    }
}

#[test]
fn run_help_man_and_completions_list_stdin() {
    let tree = Tree::new("run-stdin-help", &[]);
    let help = recant_in(tree.path(), &["--help"]);
    assert_eq!(help.code, Exit::Ok, "{help:?}");
    for want in [
        "  recant run FILE.rc [--store W,W,... | --set PATH=VALUE ...] [--input W,W,...] [--backward]\n                     [--engine mir|emu|both|native] [--fuel N] [--budget N] [--steps N] [--opt [--opt-pebble]] [--opt-park] [--opt-sched]\n                     [--trace [--trace-limit N]] [--round-trip] [--json] [--named] [--zero-burn]\n                     [--stdin-filepath PATH] (input: FILE.rc|-)\n",
        "module with a burn or unburn before it runs. - reads the one source from stdin,\n             after -- it is a file named -; --stdin-filepath PATH names stdin in diagnostics\n             and refusals and resolves its imports from PATH's directory.\n",
    ] {
        assert!(help.out.contains(want), "{want}: {}", help.out);
    }
    let man = recant_in(tree.path(), &["man", "recant"]);
    assert_eq!((man.code, man.err.as_str()), (Exit::Ok, ""), "{man:?}");
    let text = man.out.replace("\\-", "-");
    for want in [
        ".B run\nExecute main forward or backward on R-MIR or the PISA-T emulator\nPassing - instead of a file runs one source from standard input;\nafter -- it is a file named -.\n.BI --stdin-filepath \" PATH\"\nnames that source in diagnostics and refusals and resolves its\nimports from the directory of PATH.\n",
        "or in bindgen, where it resolves imports, or in run, where it resolves imports",
    ] {
        assert!(text.contains(want), "{want}: {text}");
    }
    for (shell, want) in [
        (
            "bash",
            "\"--opt --opt-pebble --opt-park --opt-sched --trace --trace-limit --json --named --store --set --input --backward --round-trip --engine --fuel --budget --steps --zero-burn --stdin-filepath\"",
        ),
        (
            "fish",
            "subcommand_from run' -l stdin-filepath -r -d 'Name stdin (-)",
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
        .split_once("        run)\n")
        .and_then(|(_, rest)| rest.split_once("\n          ;;"))
        .map(|(body, _)| body)
        .expect("zsh run branch");
    assert!(
        branch.contains("'--stdin-filepath[")
            && branch.contains("or in run, where it resolves imports"),
        "zsh run branch: {branch}"
    );
    assert!(tree.names().is_empty(), "{:?}", tree.names());
}

#[test]
fn run_manifest_dependencies_set_named_trace_and_round_trip_match_file_and_stdin() {
    let manifest =
        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n\n[dependencies]\ndep = \"vendor/dep\"\n";
    let leaf = "edition \"2027\"\nconst BASE: u32 = 4\nstruct Inner { v: u32 }\n";
    let lib = "edition \"2027\"\nimport \"leaf.rc\"\nconst fn offset(k: u32) -> u32 { BASE + k }\nstruct Pair { inner: Inner, b: u32 }\nfn bump(x: &mut u32) {\n  x += BASE\n}\n";
    let main = "edition \"2027\"\nimport \"dep/lib.rc\" as dep\nconst N: u32 = dep::offset(3)\np: dep::Pair\narr: [u32; 4]\nfn main() {\n  local scratch: [u32; 2] {\n    cant dep::bump(&mut p.b)\n    arr[1] += N\n    scratch[0] += 1\n    scratch[0] -= 1\n  } delocal scratch\n}\n";
    let tree = Tree::new(
        "run-manifest-deps",
        &[
            ("recant.toml", manifest),
            ("vendor/dep/src/leaf.rc", leaf),
            ("vendor/dep/src/lib.rc", lib),
            ("main.rc", main),
        ],
    );
    let expected_parse = (main.len() + lib.len() + leaf.len()) as u64;
    for extra in [
        &[][..],
        &["--named"],
        &["--set", "p.inner.v=9", "--set", "arr[1]=2", "--named"],
        &["--set", "p.inner.v=9", "--trace", "--named"],
        &["--set", "p.inner.v=9", "--json", "--named"],
        &["--set", "p.inner.v=9", "--round-trip", "--named"],
        &["--set", "p.inner.v=9", "--engine", "both", "--named"],
        &[
            "--set",
            "p.inner.v=9",
            "--round-trip",
            "--engine",
            "both",
            "--json",
            "--named",
        ],
        &["--set", "p.inner.v=9", "--zero-burn", "--named"],
    ] {
        let mut f_args = vec!["main.rc", "--budget", "8"];
        f_args.extend_from_slice(extra);
        let mut s_args = vec!["-", "--stdin-filepath", "virtual.rc", "--budget", "8"];
        s_args.extend_from_slice(extra);
        let (from_file, file_parse) = run_pipe_metered(&tree, &f_args, "");
        let (from_stdin, stdin_parse) = run_pipe_metered(&tree, &s_args, main);
        assert_eq!(from_stdin.ok(), from_file.ok(), "{extra:?}");
        assert_eq!(file_parse, expected_parse, "file parse bytes {extra:?}");
        assert_eq!(stdin_parse, expected_parse, "stdin parse bytes {extra:?}");
    }
    let named = run_pipe(
        &tree,
        &[
            "main.rc",
            "--budget",
            "8",
            "--set",
            "p.inner.v=9",
            "--set",
            "arr[1]=2",
            "--named",
        ],
        "",
    );
    assert!(
        named.ok().contains("p = { inner: { v: 9 }, b: 4 }\n")
            && named.ok().contains("arr = [0, 9, 0, 0]\n"),
        "{}",
        named.show()
    );
    let (opt_file, opt_file_parse) = run_pipe_metered(
        &tree,
        &[
            "main.rc",
            "--budget",
            "8",
            "--opt",
            "--set",
            "p.inner.v=9",
            "--named",
        ],
        "",
    );
    let (opt_stdin, opt_stdin_parse) = run_pipe_metered(
        &tree,
        &[
            "-",
            "--stdin-filepath",
            "virtual.rc",
            "--budget",
            "8",
            "--opt",
            "--set",
            "p.inner.v=9",
            "--named",
        ],
        main,
    );
    assert_eq!(opt_file.code, Some(Exit::Ok as i32), "{}", opt_file.show());
    assert_eq!(opt_stdin.code, opt_file.code, "{}", opt_stdin.show());
    assert_eq!(opt_stdin.out, opt_file.out, "{}", opt_stdin.show());
    assert_eq!(opt_stdin.err, opt_file.err, "{}", opt_stdin.show());
    assert_eq!(opt_file_parse, expected_parse, "opt file parse bytes");
    assert_eq!(opt_stdin_parse, expected_parse, "opt stdin parse bytes");
    assert!(
        opt_file.err.is_empty()
            || (opt_file.err.starts_with(recant_cli::certify::NO_Z3)
                && opt_file.err.lines().count() == 1),
        "{}",
        opt_file.show()
    );
    assert!(!tree.path().join("virtual.rc").exists());

    fs::write(
        tree.path().join("vendor/dep/src/leaf.rc"),
        "edition \"2027\"\nconst BASE: u32 = 4\nstruct Inner { v: Missing }\n",
    )
    .expect("break imported record");
    for args in [
        vec!["main.rc", "--budget", "8", "--set", "p.b=1", "--named"],
        vec![
            "-",
            "--stdin-filepath",
            "virtual.rc",
            "--budget",
            "8",
            "--set",
            "p.b=1",
            "--named",
        ],
    ] {
        let r = run_pipe(&tree, &args, main);
        assert_eq!(r.code, Some(Exit::Diagnostics as i32), "{}", r.show());
        assert!(r.err.contains("R-WF-018"), "{}", r.show());
    }
}
