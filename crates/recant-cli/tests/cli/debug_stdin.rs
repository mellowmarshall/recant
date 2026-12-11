#![doc = "`recant debug -` (#1861) debugs one program from standard input (with `--commands` or `--script FILE`),"]
#![doc = "`--stdin-filepath PATH` names it and resolves imports and projects,"]
#![doc = "and `-- -` is a file named `-` that reads from disk."]

use crate::support::recant_in;
use recant_cli::exit::Exit;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const CLEAN_2027: &str = "\
edition \"2027\"
x: u32
fn main() {
  x += 1
}
";

const LIB: &str = "\
edition \"2027\"
const K: u32 = 2
struct Pair {
  a: u32,
  b: u32,
}
";

const IMPORTER: &str = "\
edition \"2027\"
import \"lib.rc\" as L
import \"lib.rc\" as M
p: L::Pair
fn main() {
  p.a += L::K
  p.b += M::K
}
";

const ARRAY_2027: &str = "\
edition \"2027\"
a: [u32; 4]
fn main() {
  a[2] += 9
}
";

const IO_2027: &str = "\
edition \"2027\"
x: u32
fn main() {
  in_exch x
  x += 1
  out_commit x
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
  x += y
}
";

const PKG_HELPER: &str = "\
edition \"2027\"
const STEP: u32 = 3
";

const PKG_IMPORTER: &str = "\
edition \"2027\"
import \"pkg/helper.rc\" as H
x: u32
fn main() {
  x += H::STEP
}
";

const INVALID_UTF8: &[u8] = &[0xff, 0xfe, b'\n'];

struct Tree(PathBuf);

impl Tree {
    fn new(tag: &str, files: &[(&str, &str)]) -> Self {
        let base = std::env::temp_dir();
        let pid = std::process::id();
        let mut dir = None;
        for attempt in 0..1024u32 {
            let candidate = base.join(format!("recant-cli-debug-stdin-{pid}-{tag}-{attempt}"));
            match fs::create_dir(&candidate) {
                Ok(()) => {
                    dir = Some(candidate);
                    break;
                }
                Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(err) => panic!("create temp dir {}: {err}", candidate.display()),
            }
        }
        let dir = dir.expect("allocate unique temp directory");
        let guard = Self(dir);
        for (rel, body) in files {
            let full = guard.0.join(rel);
            if let Some(parent) = full.parent() {
                fs::create_dir_all(parent).expect("create parent dir");
            }
            fs::write(&full, body).expect("write fixture");
        }
        guard
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Tree {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct Res {
    code: Option<i32>,
    out: String,
    err: String,
}

impl Res {
    fn show(&self) -> String {
        format!("{:?}\n{}\n{}", self.code, self.out, self.err)
    }

    fn ok(&self) -> &str {
        assert_eq!(self.code, Some(Exit::Ok as i32), "{}", self.show());
        assert!(self.err.is_empty(), "unexpected stderr: {}", self.show());
        &self.out
    }

    fn says(&self, exit: Exit, prefix: &str) {
        assert_eq!(self.code, Some(exit as i32), "{}", self.show());
        assert!(
            self.out.is_empty(),
            "stdout should be empty: {}",
            self.show()
        );
        assert!(
            self.err.starts_with(prefix),
            "expected stderr prefix `{prefix}`: {}",
            self.show()
        );
    }
}

fn debug_bytes(dir: &Path, args: &[&str], stdin: &[u8]) -> Res {
    let mut child = Command::new(env!("CARGO_BIN_EXE_recant"))
        .current_dir(dir)
        .arg("debug")
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("run recant debug");
    let mut pipe = child.stdin.take().expect("piped stdin");
    let _ = pipe.write_all(stdin);
    drop(pipe);
    let out = child.wait_with_output().expect("wait for recant debug");
    Res {
        code: out.status.code(),
        out: String::from_utf8(out.stdout).expect("utf-8 stdout"),
        err: String::from_utf8(out.stderr).expect("utf-8 stderr"),
    }
}

fn debug_pipe(tree: &Tree, args: &[&str], stdin: &str) -> Res {
    debug_bytes(tree.path(), args, stdin.as_bytes())
}

fn debug_unread_stdin(tree: &Tree, args: &[&str]) -> Res {
    let mut child = Command::new(env!("CARGO_BIN_EXE_recant"))
        .current_dir(tree.path())
        .arg("debug")
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("run recant debug with open stdin");
    let held_stdin = child.stdin.take().expect("piped stdin");
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if child.try_wait().expect("poll recant debug").is_some() {
            let out = child.wait_with_output().expect("collect output");
            drop(held_stdin);
            return Res {
                code: out.status.code(),
                out: String::from_utf8(out.stdout).expect("utf-8 stdout"),
                err: String::from_utf8(out.stderr).expect("utf-8 stderr"),
            };
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            drop(held_stdin);
            panic!("recant debug blocked on stdin for args={args:?}");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn section<'a>(text: &'a str, start: &str, end: &str) -> &'a str {
    let from = text
        .find(start)
        .unwrap_or_else(|| panic!("missing `{start}` in:\n{text}"));
    let tail = &text[from..];
    let to = tail
        .find(end)
        .unwrap_or_else(|| panic!("missing `{end}` after `{start}` in:\n{tail}"));
    &tail[..to]
}

#[test]
fn debug_stdin_matches_file_across_commands_script_named_sets_arrays_opt_and_zero_burn() {
    let tree = Tree::new(
        "parity",
        &[
            ("clean.rc", CLEAN_2027),
            ("lib.rc", LIB),
            ("imp.rc", IMPORTER),
            ("arr.rc", ARRAY_2027),
            ("io.rc", IO_2027),
            ("burn.rc", BURN_2027),
            ("broken.rc", BROKEN_2027),
            ("cmds.dbg", "step\nstatus\nwhere\n"),
        ],
    );

    for (file, src, flags, exit) in [
        (
            "clean.rc",
            CLEAN_2027,
            &[
                "--commands",
                "step; status; where; burns; parks; mems; swaps",
            ][..],
            Exit::Ok,
        ),
        (
            "clean.rc",
            CLEAN_2027,
            &["--commands", "step; status; where", "--json"],
            Exit::Ok,
        ),
        ("clean.rc", CLEAN_2027, &["--script", "cmds.dbg"], Exit::Ok),
        (
            "clean.rc",
            CLEAN_2027,
            &["--script", "cmds.dbg", "--json"],
            Exit::Ok,
        ),
        (
            "clean.rc",
            CLEAN_2027,
            &["--store", "5", "--backward", "--commands", "step; status"],
            Exit::Ok,
        ),
        (
            "clean.rc",
            CLEAN_2027,
            &["--opt", "--commands", "step; status", "--json"],
            Exit::Ok,
        ),
        (
            "clean.rc",
            CLEAN_2027,
            &["--zero-burn", "--commands", "step; status"],
            Exit::Ok,
        ),
        (
            "imp.rc",
            IMPORTER,
            &[
                "--set",
                "p.a=4",
                "--named",
                "--commands",
                "step; print p; status",
            ],
            Exit::Ok,
        ),
        (
            "imp.rc",
            IMPORTER,
            &[
                "--set",
                "p.a=4",
                "--named",
                "--commands",
                "step; print p; status",
                "--json",
            ],
            Exit::Ok,
        ),
        (
            "arr.rc",
            ARRAY_2027,
            &["--commands", "step; print a[2]; mems", "--json"],
            Exit::Ok,
        ),
        (
            "arr.rc",
            ARRAY_2027,
            &[
                "--set",
                "a[2]=7",
                "--named",
                "--commands",
                "step; print a[2]; status",
                "--json",
            ],
            Exit::Ok,
        ),
        (
            "io.rc",
            IO_2027,
            &[
                "--input",
                "10",
                "--commands",
                "step; step; step; status",
                "--json",
            ],
            Exit::Ok,
        ),
        (
            "burn.rc",
            BURN_2027,
            &["--zero-burn", "--commands", "status"],
            Exit::Diagnostics,
        ),
        (
            "broken.rc",
            BROKEN_2027,
            &["--commands", "status"],
            Exit::Diagnostics,
        ),
    ] {
        let file_args = [&[file][..], flags].concat();
        let stdin_args = [&["-", "--stdin-filepath", file][..], flags].concat();
        let from_file = debug_pipe(&tree, &file_args, "");
        let from_stdin = debug_pipe(&tree, &stdin_args, src);
        assert_eq!(from_stdin.code, Some(exit as i32), "{stdin_args:?}");
        assert_eq!(
            (from_stdin.code, &from_stdin.out, &from_stdin.err),
            (from_file.code, &from_file.out, &from_file.err),
            "parity file={file} flags={flags:?}"
        );
    }

    let bare_cmd = debug_pipe(&tree, &["-", "--commands", "step; where"], CLEAN_2027);
    assert!(bare_cmd.ok().contains("-:4:3"), "{}", bare_cmd.out);

    let bare_script = debug_pipe(&tree, &["-", "--script", "cmds.dbg", "--json"], CLEAN_2027);
    assert!(
        bare_script
            .ok()
            .contains("\"file\":\"-\",\"line\":4,\"col\":3"),
        "{}",
        bare_script.out
    );

    debug_pipe(&tree, &["-", "--commands", "status"], BROKEN_2027)
        .says(Exit::Diagnostics, "-:4:8: ");
    debug_pipe(
        &tree,
        &["-", "--zero-burn", "--commands", "status"],
        BURN_2027,
    )
    .says(
        Exit::Diagnostics,
        "recant: error: --zero-burn failed: - contains 1 burn/unburn instruction(s)",
    );

    let dotted = debug_pipe(
        &tree,
        &[
            "-",
            "--stdin-filepath",
            "./--json",
            "--commands",
            "step; where",
            "--json",
        ],
        CLEAN_2027,
    );
    assert!(
        dotted
            .ok()
            .contains("\"file\":\"./--json\",\"line\":4,\"col\":3"),
        "{}",
        dotted.out
    );

    let dash_name = debug_pipe(
        &tree,
        &["-", "--stdin-filepath", "-", "--commands", "step; where"],
        CLEAN_2027,
    );
    assert!(dash_name.ok().contains("-:4:3"), "{}", dash_name.out);
}

#[cfg(unix)]
struct Reap(Option<std::process::Child>);

#[cfg(unix)]
impl Reap {
    fn wait_until(&mut self, deadline: Instant) -> Option<std::process::ExitStatus> {
        let child = self.0.as_mut()?;
        loop {
            if let Some(status) = child.try_wait().expect("poll child") {
                self.0 = None;
                return Some(status);
            }
            if Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                self.0 = None;
                return None;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

#[cfg(unix)]
impl Drop for Reap {
    fn drop(&mut self) {
        if let Some(mut child) = self.0.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

#[test]
fn debug_stdin_filepath_resolves_virtual_imports_packages_fifos_and_symlinks() {
    let tree = Tree::new(
        "virtual",
        &[
            ("dir/lib.rc", LIB),
            (
                "proj/recant.toml",
                "[package]\nname = 'app'\nversion = '1'\n[dependencies]\npkg = { path = '../pkg' }\n",
            ),
            ("pkg/helper.rc", PKG_HELPER),
            ("cmds.dbg", "step\nprint x\n"),
        ],
    );

    let rel = debug_pipe(
        &tree,
        &[
            "-",
            "--stdin-filepath",
            "dir/virtual.rc",
            "--set",
            "p.a=4",
            "--named",
            "--commands",
            "step; step; print p; where",
            "--json",
        ],
        IMPORTER,
    );
    let rel_out = rel.ok();
    assert!(rel_out.contains("\"a\":6"), "{rel_out}");
    assert!(rel_out.contains("\"b\":2"), "{rel_out}");
    assert!(rel_out.contains("dir/virtual.rc:"), "{rel_out}");
    assert!(!tree.path().join("dir/virtual.rc").exists());

    let pkg = debug_pipe(
        &tree,
        &[
            "-",
            "--stdin-filepath",
            "proj/src/sub/virtual.rc",
            "--script",
            "cmds.dbg",
            "--named",
        ],
        PKG_IMPORTER,
    );
    let pkg_out = pkg.ok();
    assert!(pkg_out.contains("x = 3"), "{pkg_out}");
    assert!(!tree.path().join("proj/src").exists());

    debug_pipe(
        &tree,
        &[
            "-",
            "--stdin-filepath",
            "dir/virtual.rc",
            "--commands",
            "status",
        ],
        BROKEN_2027,
    )
    .says(Exit::Diagnostics, "dir/virtual.rc:4:8: ");

    debug_pipe(
        &tree,
        &[
            "-",
            "--stdin-filepath",
            "dir/virtual.rc",
            "--zero-burn",
            "--commands",
            "status",
        ],
        BURN_2027,
    )
    .says(
        Exit::Diagnostics,
        "recant: error: --zero-burn failed: dir/virtual.rc contains 1 burn/unburn instruction(s)",
    );

    #[cfg(unix)]
    {
        let fifo = tree.path().join("dir/unopened_virtual.rc");
        let status = Command::new("mkfifo")
            .arg(&fifo)
            .status()
            .expect("run mkfifo");
        assert!(status.success());

        let mut child = Command::new(env!("CARGO_BIN_EXE_recant"))
            .current_dir(tree.path())
            .args([
                "debug",
                "-",
                "--stdin-filepath",
                "dir/unopened_virtual.rc",
                "--set",
                "p.a=4",
                "--named",
                "--commands",
                "step; print p",
                "--json",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("run debug on unopened virtual fifo");
        let mut pipe = child.stdin.take().expect("piped stdin");
        let _ = pipe.write_all(IMPORTER.as_bytes());
        drop(pipe);
        let deadline = Instant::now() + Duration::from_secs(5);
        let out = loop {
            if child.try_wait().expect("poll debug").is_some() {
                break child.wait_with_output().expect("collect output");
            }
            if Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                panic!("debug attempted to open virtual --stdin-filepath fifo");
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        assert_eq!(out.status.code(), Some(Exit::Ok as i32));

        let sym_dir = Tree::new("dash-symlink-import", &[("lib.rc", LIB)]);
        std::os::unix::fs::symlink("lib.rc", sym_dir.path().join("-"))
            .expect("symlink - to lib.rc");
        let sym_out = debug_pipe(
            &sym_dir,
            &[
                "-",
                "--set",
                "p.a=4",
                "--named",
                "--commands",
                "step; print p",
            ],
            IMPORTER,
        );
        assert!(sym_out.ok().contains("a: 6"), "{}", sym_out.out);

        let prog_pipe = tree.path().join("program.pipe");
        let cmd_pipe = tree.path().join("commands.pipe");
        for p in [&prog_pipe, &cmd_pipe] {
            let st = Command::new("mkfifo").arg(p).status().expect("mkfifo");
            assert!(st.success());
        }
        let mut producer = Reap(Some(
            Command::new("sh")
                .args([
                    "-c",
                    "printf 'edition \"2027\"\\nx: u32\\nfn main() { x += 1 }\\n' > \"$1\" && printf 'step\\nstatus\\n' > \"$2\"",
                    "_",
                    prog_pipe.to_str().unwrap(),
                    cmd_pipe.to_str().unwrap(),
                ])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .expect("start fifo producer"),
        ));
        let mut dbg_child = Command::new(env!("CARGO_BIN_EXE_recant"))
            .current_dir(tree.path())
            .args([
                "debug",
                prog_pipe.to_str().unwrap(),
                "--script",
                cmd_pipe.to_str().unwrap(),
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("start debug on two fifos");
        let deadline = Instant::now() + Duration::from_secs(5);
        let out = loop {
            if dbg_child.try_wait().expect("poll debug").is_some() {
                break dbg_child.wait_with_output().expect("collect output");
            }
            if Instant::now() >= deadline {
                let _ = dbg_child.kill();
                let _ = dbg_child.wait();
                drop(producer);
                panic!("recant debug deadlocked opening --script before file input");
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        if out.status.success() {
            let st = producer
                .wait_until(deadline)
                .expect("fifo producer timed out");
            assert!(st.success(), "fifo producer failed: {st}");
        } else {
            drop(producer);
        }
        assert_eq!(
            out.status.code(),
            Some(Exit::Ok as i32),
            "stdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        let text = String::from_utf8(out.stdout).expect("utf8");
        assert!(text.contains("x: 0 -> 1"), "{text}");
    }
}

#[test]
fn debug_literal_dash_reads_file_and_errors_precede_stdin() {
    let tree = Tree::new(
        "usage",
        &[
            ("-", CLEAN_2027),
            ("a.rc", CLEAN_2027),
            ("cmds.dbg", "step\n"),
            ("sub/keep.txt", "ok\n"),
            ("broken_proj/recant.toml", "[package\n"),
        ],
    );

    let literal_cmd = debug_unread_stdin(&tree, &["--commands", "step; status", "--", "-"]);
    assert!(
        literal_cmd.ok().contains("x: 0 -> 1"),
        "{}",
        literal_cmd.out
    );

    let literal_interactive = debug_pipe(&tree, &["--", "-"], "step\nstatus\n");
    assert!(
        literal_interactive.ok().contains("x: 0 -> 1"),
        "{}",
        literal_interactive.out
    );

    let literal_script_dash = debug_pipe(&tree, &["--script", "-", "--", "-"], "step\nstatus\n");
    assert!(
        literal_script_dash.ok().contains("x: 0 -> 1"),
        "{}",
        literal_script_dash.out
    );

    let cases: &[(&[&str], Exit, &str)] = &[
        (
            &["-"],
            Exit::Usage,
            "recant: stdin cannot supply both the program and debugger commands: pass --commands or --script FILE",
        ),
        (
            &["-", "--script", "-"],
            Exit::Usage,
            "recant: stdin cannot supply both the program and debugger commands: pass --commands or --script FILE",
        ),
        (
            &["-", "-", "--commands", "status"],
            Exit::Usage,
            "recant: stdin `-` cannot be given twice",
        ),
        (
            &["-", "a.rc", "--commands", "status"],
            Exit::Usage,
            "recant: stdin `-` and the file `a.rc` together: `debug` takes one input",
        ),
        (
            &["a.rc", "-", "--commands", "status"],
            Exit::Usage,
            "recant: stdin `-` and the file `a.rc` together: `debug` takes one input",
        ),
        (
            &["-", "--commands", "status", "--", "-"],
            Exit::Usage,
            "recant: stdin `-` and the file `-` together: `debug` takes one input",
        ),
        (
            &["a.rc", "--stdin-filepath", "v.rc", "--commands", "status"],
            Exit::Usage,
            "recant: --stdin-filepath requires stdin `-`",
        ),
        (
            &[
                "--stdin-filepath",
                "v.rc",
                "--commands",
                "status",
                "--",
                "-",
            ],
            Exit::Usage,
            "recant: --stdin-filepath requires stdin `-`",
        ),
        (
            &["-", "--stdin-filepath", "", "--commands", "status"],
            Exit::Usage,
            "recant: --stdin-filepath needs a non-empty PATH",
        ),
        (
            &["-", "--commands", "status", "--stdin-filepath"],
            Exit::Usage,
            "recant: --stdin-filepath needs a value",
        ),
        (
            &["-", "--stdin-filepath", "--json", "--commands", "status"],
            Exit::Usage,
            "recant: --stdin-filepath needs a value",
        ),
        (
            &[
                "-",
                "--stdin-filepath",
                "--stdin-filepath",
                "--commands",
                "status",
            ],
            Exit::Usage,
            "recant: --stdin-filepath needs a value",
        ),
        (
            &["-", "--stdin-filepath", "--commands", "status"],
            Exit::Usage,
            "recant: --stdin-filepath needs a value",
        ),
        (
            &["-", "--stdin-filepath", "--", "-"],
            Exit::Usage,
            "recant: --stdin-filepath needs a value",
        ),
        (
            &[
                "-",
                "--stdin-filepath",
                "a.rc",
                "--stdin-filepath",
                "b.rc",
                "--commands",
                "status",
            ],
            Exit::Usage,
            "recant: --stdin-filepath is given twice",
        ),
        (
            &["-", "--set", "x[=1", "--commands", "status"],
            Exit::Usage,
            "recant: --set `x[`: malformed index in `x[`",
        ),
        (
            &["-", "--set", "a[x]=1", "--commands", "status"],
            Exit::Usage,
            "recant: --set `a[x]`: index `x` is not a non-negative integer",
        ),
        (
            &["-", "--set", "p..x=1", "--commands", "status"],
            Exit::Usage,
            "recant: --set `p..x`: malformed path segment ``",
        ),
        (
            &["-", "--set", "x=1", "--store", "0", "--commands", "status"],
            Exit::Usage,
            "recant: --set cannot be combined with --store",
        ),
        (
            &["-", "--script", "cmds.dbg", "--commands", "status"],
            Exit::Usage,
            "recant: --script and --commands cannot be combined",
        ),
        (
            &["-", "--script", ""],
            Exit::Usage,
            "recant: --script needs a file",
        ),
        (
            &["-", "--max-events", "0", "--commands", "status"],
            Exit::Usage,
            "recant: --max-events must be a positive integer",
        ),
        (
            &["-", "--script", "missing.dbg"],
            Exit::Io,
            "recant: missing.dbg: ",
        ),
        (&["-", "--script", "sub"], Exit::Io, "recant: sub: "),
    ];

    for (args, exit, want) in cases {
        debug_unread_stdin(&tree, args).says(*exit, want);
        let bin = debug_bytes(tree.path(), args, INVALID_UTF8);
        bin.says(*exit, want);
        assert!(!bin.err.starts_with("recant: stdin:"), "{}", bin.show());
    }

    let manifest_args = [
        "-",
        "--stdin-filepath",
        "broken_proj/src/a.rc",
        "--commands",
        "status",
    ];
    let open_m = debug_unread_stdin(&tree, &manifest_args);
    open_m.says(Exit::Diagnostics, "recant: ");
    assert!(open_m.err.contains("recant.toml"), "{}", open_m.show());
    let bin_m = debug_bytes(tree.path(), &manifest_args, INVALID_UTF8);
    bin_m.says(Exit::Diagnostics, "recant: ");
    assert!(bin_m.err.contains("recant.toml"), "{}", bin_m.show());

    debug_bytes(tree.path(), &["-", "--commands", "status"], INVALID_UTF8)
        .says(Exit::Io, "recant: stdin:");
}

#[test]
fn debug_help_man_and_completions_list_stdin() {
    let tree = Tree::new("help", &[]);
    let help = recant_in(tree.path(), &["--help"]);
    assert_eq!(help.code, Exit::Ok, "{help:?}");
    for want in [
        "  recant debug FILE.rc [--store W,W,... | --set PATH=VALUE ...] [--input W,W,...] [--backward]\n                       [--fuel N] [--budget N] [--opt] [--max-events N]\n                       [--script FILE | --commands CMDS] [--json] [--named] [--zero-burn]\n                       [--stdin-filepath PATH] (input: FILE.rc|-)\n",
        "- reads the program from stdin\n             (requires --commands or --script FILE), after -- it is a file named -;\n             --stdin-filepath PATH names stdin in diagnostics, refusals, locations and JSON\n             and resolves its imports and project from PATH's directory.",
    ] {
        assert!(
            help.out.contains(want),
            "missing `{want}` in:\n{}",
            help.out
        );
    }

    let man = recant_in(tree.path(), &["man", "recant"]);
    assert_eq!((man.code, man.err.as_str()), (Exit::Ok, ""), "{man:?}");
    let text = man.out.replace("\\-", "-");
    for want in [
        "Passing - instead of a file debugs one program from standard input\n(requires --commands or --script FILE); after -- it is a file named -.\n.BI --stdin-filepath \" PATH\"\nnames that program in diagnostics, refusals, source locations and JSON\nand resolves its imports and its project from the directory of PATH.\n",
        "or in debug, where it resolves imports and the project",
    ] {
        assert!(text.contains(want), "missing `{want}` in man page");
    }

    let bash = recant_in(tree.path(), &["completions", "bash"]);
    assert_eq!(bash.code, Exit::Ok, "{bash:?}");
    let bash_part = section(&bash.out, "\n    debug)\n", "\n      ;;\n");
    assert!(
        bash_part.contains(
            "--opt --zero-burn --max-events --stdin-filepath --commands --script --json --named\""
        ),
        "{bash_part}"
    );

    let zsh = recant_in(tree.path(), &["completions", "zsh"]);
    assert_eq!(zsh.code, Exit::Ok, "{zsh:?}");
    let zsh_part = section(&zsh.out, "\n        debug)\n", "\n          ;;\n");
    assert!(zsh_part.contains("'--stdin-filepath["), "{zsh_part}");
    assert!(
        zsh_part.contains("or in debug, where it resolves imports and the project"),
        "{zsh_part}"
    );

    let fish = recant_in(tree.path(), &["completions", "fish"]);
    assert_eq!(fish.code, Exit::Ok, "{fish:?}");
    assert!(
        fish.out
            .contains("-n '__fish_seen_subcommand_from debug' -l stdin-filepath -r -d "),
        "{}",
        fish.out
    );
}

#[test]
fn debug_reports_single_pass_host_layout_diagnostics_for_named_and_set() {
    const EDGE: &str = "\
edition \"2027\"
struct Pair { v: u32 }
x: u32
fn f<const N: u32>() {
  local a: [Pair; N] {} delocal a
}
fn main() { x += 5 }
";
    const EDGE_BURN: &str = "\
edition \"2027\"
struct Pair { v: u32 }
x: u32
fn f<const N: u32>() {
  local a: [Pair; N] {} delocal a
}
fn main() { burn x }
";
    const EDGE_IMP: &str = "\
edition \"2027\"
import \"lib.rc\" as L
x: u32
fn f<const N: u32>() {
  local a: [L::Pair; N] {} delocal a
}
fn main() { x += 5 }
";

    let tree = Tree::new(
        "layout-diag",
        &[
            ("edge.rc", EDGE),
            ("edge_burn.rc", EDGE_BURN),
            ("lib.rc", LIB),
            ("edge_imp.rc", EDGE_IMP),
        ],
    );

    for flags in [
        &["--commands", "status"][..],
        &["--commands", "status", "--json"][..],
    ] {
        let file_args = [&["edge.rc"][..], flags].concat();
        let stdin_args = [&["-", "--stdin-filepath", "edge.rc"][..], flags].concat();
        let from_file = debug_pipe(&tree, &file_args, "");
        let from_stdin = debug_pipe(&tree, &stdin_args, EDGE);
        from_file.ok();
        from_stdin.ok();
        assert_eq!(
            (from_stdin.code, &from_stdin.out, &from_stdin.err),
            (from_file.code, &from_file.out, &from_file.err),
            "plain layout-err parity flags={flags:?}"
        );
    }
    let bare_plain = debug_pipe(&tree, &["-", "--commands", "status", "--json"], EDGE);
    assert!(
        bare_plain.ok().contains("\"vars\":{\"x\":0}"),
        "{}",
        bare_plain.out
    );
    let bare_print_cmd = debug_pipe(&tree, &["-", "--commands", "print p.v"], EDGE);
    assert!(
        bare_print_cmd
            .ok()
            .contains("the host layout of this program could not be read"),
        "{}",
        bare_print_cmd.out
    );

    for (file, src, flags) in [
        ("edge.rc", EDGE, &["--named", "--commands", "status"][..]),
        (
            "edge.rc",
            EDGE,
            &["--named", "--json", "--commands", "status"][..],
        ),
        (
            "edge.rc",
            EDGE,
            &["--set", "x=2", "--commands", "status"][..],
        ),
        (
            "edge_imp.rc",
            EDGE_IMP,
            &["--named", "--json", "--commands", "status"][..],
        ),
        (
            "edge_imp.rc",
            EDGE_IMP,
            &["--set", "x=2", "--commands", "status"][..],
        ),
    ] {
        let file_args = [&[file][..], flags].concat();
        let stdin_args = [&["-", "--stdin-filepath", file][..], flags].concat();
        let from_file = debug_pipe(&tree, &file_args, "");
        let from_stdin = debug_pipe(&tree, &stdin_args, src);
        from_file.says(Exit::Diagnostics, &format!("{file}:"));
        from_stdin.says(Exit::Diagnostics, &format!("{file}:"));
        assert!(from_file.err.contains("R-WF-017"), "{}", from_file.show());
        assert!(!from_file.err.contains("$0::"), "{}", from_file.show());
        assert_eq!(
            (from_stdin.code, &from_stdin.out, &from_stdin.err),
            (from_file.code, &from_file.out, &from_file.err),
            "diag parity file={file} flags={flags:?}"
        );
    }

    for flags in [
        &["-", "--named", "--json", "--commands", "status"][..],
        &["-", "--set", "x=2", "--commands", "status"][..],
    ] {
        let bare = debug_pipe(&tree, flags, EDGE);
        bare.says(Exit::Diagnostics, "-:");
        assert!(bare.err.contains("R-WF-017"), "{}", bare.show());
    }

    for flags in [
        &["--zero-burn", "--named", "--commands", "status"][..],
        &["--zero-burn", "--set", "x=2", "--commands", "status"][..],
    ] {
        let file_args = [&["edge_burn.rc"][..], flags].concat();
        let stdin_args = [&["-", "--stdin-filepath", "edge_burn.rc"][..], flags].concat();
        let from_file = debug_pipe(&tree, &file_args, "");
        let from_stdin = debug_pipe(&tree, &stdin_args, EDGE_BURN);
        from_file.says(
            Exit::Diagnostics,
            "recant: error: --zero-burn failed: edge_burn.rc contains 1 burn/unburn instruction(s)",
        );
        assert_eq!(
            (from_stdin.code, &from_stdin.out, &from_stdin.err),
            (from_file.code, &from_file.out, &from_file.err),
            "zero-burn precedence flags={flags:?}"
        );
    }
}
