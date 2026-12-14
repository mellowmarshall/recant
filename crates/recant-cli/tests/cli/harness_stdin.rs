#![doc = "`recant harness -` (#1859) gates one candidate from standard input,"]
#![doc = "`--stdin-filepath PATH` names it and resolves imports and projects,"]
#![doc = "and `-- -` is a file named `-` that never reads standard input."]

use crate::support::{Temp, no_tools, recant_in};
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

const BURN_2027: &str = "\
edition \"2027\"
x: u32
fn main() {
  burn x
}
";

const UNLOWERED_BURN: &str = "\
edition \"2027\"
x: u32
fn helper(y: u32) {
  burn y
}
fn main() {
  x += 1
}
";

const IN_SOURCE_BUDGET: &str = "\
edition \"2027\"
x: u32
#[budget(data <= 0)]
fn main() {
  x += 1
}
";

const CONTRACTED: &str = "\
edition \"2027\"
x: u32
fn main()
  ensures x == old(x) + 1
{
  x += 1
}
";

const BROKEN_2027: &str = "\
edition \"2027\"
x: u32
fn main() {
  x += y
}
";

const FLAT_VEC: &str = "// run: [0] -> [1]\n// run: [4] -> [5]\n";
const NAMED_VEC: &str = "// run: { p.a = 1, p.b = 2 } -> { p.a = 3, p.b = 4 }\n";
const PKG_VEC: &str = "// run: [2] -> [5]\n";
const BURN_VEC: &str = "// run: [0] -> [0] with horizon\n";
const PARAMS_1MHZ: &str = include_str!("../../../recant-energy/params/stage2_1mhz.params");
const INVALID_UTF8: &[u8] = &[0xff, 0xfe, b'\n'];

struct Tree(PathBuf);

impl Tree {
    fn new(tag: &str, files: &[(&str, &str)]) -> Self {
        let base = std::env::temp_dir();
        let pid = std::process::id();
        let mut dir = None;
        for attempt in 0..1024u32 {
            let candidate = base.join(format!("recant-cli-harness-stdin-{pid}-{tag}-{attempt}"));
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

    fn expect_code(&self, exit: Exit) -> &str {
        assert_eq!(self.code, Some(exit as i32), "{}", self.show());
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

fn harness_bytes(dir: &Path, args: &[&str], stdin: &[u8]) -> Res {
    harness_bytes_env(dir, args, stdin, &[])
}

fn harness_bytes_env(dir: &Path, args: &[&str], stdin: &[u8], envs: &[(&str, &str)]) -> Res {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_recant"));
    cmd.current_dir(dir)
        .arg("harness")
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (k, v) in envs {
        cmd.env(k, v);
    }
    let mut child = cmd.spawn().expect("run recant harness");
    let mut pipe = child.stdin.take().expect("piped stdin");
    let _ = pipe.write_all(stdin);
    drop(pipe);
    let out = child.wait_with_output().expect("wait for recant harness");
    Res {
        code: out.status.code(),
        out: String::from_utf8(out.stdout).expect("utf-8 stdout"),
        err: String::from_utf8(out.stderr).expect("utf-8 stderr"),
    }
}

fn harness_pipe(tree: &Tree, args: &[&str], stdin: &str) -> Res {
    harness_bytes(tree.path(), args, stdin.as_bytes())
}

fn harness_unread_stdin(tree: &Tree, args: &[&str]) -> Res {
    let mut child = Command::new(env!("CARGO_BIN_EXE_recant"))
        .current_dir(tree.path())
        .arg("harness")
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("run recant harness with open stdin");
    let held_stdin = child.stdin.take().expect("piped stdin");
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if child.try_wait().expect("poll recant harness").is_some() {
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
            panic!("recant harness blocked on stdin for args={args:?}");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn canon(path: &Path) -> String {
    fs::canonicalize(path)
        .unwrap_or_else(|_| path.to_path_buf())
        .to_string_lossy()
        .into_owned()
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
fn harness_stdin_matches_file_across_flat_named_params_in_source_and_zero_burn() {
    let tree = Tree::new(
        "parity",
        &[
            ("clean.rc", CLEAN_2027),
            ("lib.rc", LIB),
            ("imp.rc", IMPORTER),
            ("burn.rc", BURN_2027),
            ("unlowered.rc", UNLOWERED_BURN),
            ("in_source.rc", IN_SOURCE_BUDGET),
            ("broken.rc", BROKEN_2027),
            ("flat.vec", FLAT_VEC),
            ("named.vec", NAMED_VEC),
            ("burn.vec", BURN_VEC),
            ("bad_val.vec", "// run: [0] -> [99]\n"),
            ("custom.params", PARAMS_1MHZ),
        ],
    );
    let budgets = format!(
        "{clean} main data<=100\n{imp} main data<=100\n{burn} main data<=100\n{unlow} main data<=100\n{insrc} main data<=100\n- main data<=100\n./--json main data<=100\n",
        clean = canon(&tree.path().join("clean.rc")),
        imp = canon(&tree.path().join("imp.rc")),
        burn = canon(&tree.path().join("burn.rc")),
        unlow = canon(&tree.path().join("unlowered.rc")),
        insrc = canon(&tree.path().join("in_source.rc")),
    );
    fs::write(tree.path().join("task.budgets"), budgets).expect("write budgets");

    for (file, src, vec, extra, exit) in [
        ("clean.rc", CLEAN_2027, "flat.vec", &[][..], Exit::Ok),
        ("clean.rc", CLEAN_2027, "flat.vec", &["--json"], Exit::Ok),
        (
            "clean.rc",
            CLEAN_2027,
            "flat.vec",
            &["--params", "custom.params", "--json"],
            Exit::Ok,
        ),
        (
            "clean.rc",
            CLEAN_2027,
            "flat.vec",
            &["--zero-burn", "--json"],
            Exit::Ok,
        ),
        ("imp.rc", IMPORTER, "named.vec", &[], Exit::Ok),
        ("imp.rc", IMPORTER, "named.vec", &["--json"], Exit::Ok),
        (
            "imp.rc",
            IMPORTER,
            "named.vec",
            &["--zero-burn", "--json"],
            Exit::Ok,
        ),
        (
            "burn.rc",
            BURN_2027,
            "burn.vec",
            &["--zero-burn", "--json"],
            Exit::Diagnostics,
        ),
        (
            "unlowered.rc",
            UNLOWERED_BURN,
            "flat.vec",
            &["--zero-burn", "--json"],
            Exit::Diagnostics,
        ),
        (
            "in_source.rc",
            IN_SOURCE_BUDGET,
            "flat.vec",
            &["--json"],
            Exit::Diagnostics,
        ),
        (
            "clean.rc",
            CLEAN_2027,
            "bad_val.vec",
            &["--json"],
            Exit::Diagnostics,
        ),
        ("broken.rc", BROKEN_2027, "flat.vec", &[], Exit::Diagnostics),
        (
            "broken.rc",
            BROKEN_2027,
            "flat.vec",
            &["--json"],
            Exit::Diagnostics,
        ),
    ] {
        let base = ["--vectors", vec, "--budgets", "task.budgets"];
        let file_args = [&[file][..], &base, extra].concat();
        let stdin_args = [&["-", "--stdin-filepath", file][..], &base, extra].concat();
        let from_file = harness_pipe(&tree, &file_args, "");
        let from_stdin = harness_pipe(&tree, &stdin_args, src);
        assert_eq!(from_stdin.code, Some(exit as i32), "{stdin_args:?}");
        assert_eq!(
            (from_stdin.code, &from_stdin.out, &from_stdin.err),
            (from_file.code, &from_file.out, &from_file.err),
            "parity file={file} extra={extra:?}"
        );
    }

    let bare = harness_pipe(
        &tree,
        &[
            "-",
            "--vectors",
            "flat.vec",
            "--budgets",
            "task.budgets",
            "--json",
        ],
        CLEAN_2027,
    );
    let bare_out = bare.expect_code(Exit::Ok);
    assert!(bare_out.contains("\"ok\":true"), "{bare_out}");
    assert!(bare_out.contains("\"candidate\":\"-\""), "{bare_out}");
    assert!(bare.err.is_empty(), "bare stderr: {}", bare.err);

    fs::write(tree.path().join("-"), BROKEN_2027).expect("write unrelated dash file");
    let bare_with_dash = harness_pipe(
        &tree,
        &[
            "-",
            "--vectors",
            "flat.vec",
            "--budgets",
            "task.budgets",
            "--json",
        ],
        CLEAN_2027,
    );
    assert_eq!(
        (
            bare_with_dash.code,
            &bare_with_dash.out,
            &bare_with_dash.err
        ),
        (bare.code, &bare.out, &bare.err),
        "unrelated on-disk `-` must not alter bare stdin id or output"
    );

    let dotted = harness_pipe(
        &tree,
        &[
            "-",
            "--stdin-filepath",
            "./--json",
            "--vectors",
            "flat.vec",
            "--budgets",
            "task.budgets",
            "--json",
        ],
        CLEAN_2027,
    );
    let dotted_out = dotted.expect_code(Exit::Ok);
    assert!(dotted_out.contains("\"ok\":true"), "{dotted_out}");
    assert!(
        dotted_out.contains("\"candidate\":\"./--json\""),
        "{dotted_out}"
    );
}

#[test]
fn harness_stdin_filepath_resolves_virtual_imports_packages_budgets_and_prove() {
    let tree = Tree::new(
        "virtual",
        &[
            ("dir/lib.rc", LIB),
            ("named.vec", NAMED_VEC),
            ("dir.budgets", "dir/virtual.rc main data<=100\n"),
            (
                "proj/recant.toml",
                "[package]\nname = 'app'\nversion = '1'\n[dependencies]\npkg = { path = '../pkg' }\n",
            ),
            ("pkg/helper.rc", PKG_HELPER),
            ("pkg.vec", PKG_VEC),
            ("proj.budgets", "src/sub/virtual.rc main data<=100\n"),
            ("flat.vec", FLAT_VEC),
            ("contract.budgets", "dir/contract.rc main data<=100\n"),
        ],
    );

    let rel = harness_pipe(
        &tree,
        &[
            "-",
            "--stdin-filepath",
            "dir/virtual.rc",
            "--vectors",
            "named.vec",
            "--budgets",
            "dir.budgets",
            "--zero-burn",
            "--json",
        ],
        IMPORTER,
    );
    let rel_out = rel.expect_code(Exit::Ok);
    assert!(rel_out.contains("\"ok\":true"), "{rel_out}");
    assert!(
        rel_out.contains("\"candidate\":\"dir/virtual.rc\""),
        "{rel_out}"
    );
    assert!(rel.err.is_empty(), "rel stderr: {}", rel.err);
    assert!(!tree.path().join("dir/virtual.rc").exists());

    let pkg = harness_pipe(
        &tree,
        &[
            "-",
            "--stdin-filepath",
            "proj/src/sub/virtual.rc",
            "--vectors",
            "pkg.vec",
            "--budgets",
            "proj.budgets",
            "--json",
        ],
        PKG_IMPORTER,
    );
    let pkg_out = pkg.expect_code(Exit::Ok);
    assert!(pkg_out.contains("\"ok\":true"), "{pkg_out}");
    assert!(
        pkg_out.contains("\"candidate\":\"proj/src/sub/virtual.rc\""),
        "{pkg_out}"
    );
    assert!(
        pkg.err.is_empty(),
        "virtual project candidate must not emit unmatched budget warning: {}",
        pkg.err
    );
    assert!(!tree.path().join("proj/src").exists());

    let empty_tools = no_tools();
    let prove_no_z3 = harness_bytes_env(
        tree.path(),
        &[
            "-",
            "--stdin-filepath",
            "dir/contract.rc",
            "--vectors",
            "flat.vec",
            "--budgets",
            "contract.budgets",
            "--prove",
            "--json",
        ],
        CONTRACTED.as_bytes(),
        &[("RECANT_TOOLS", empty_tools.to_str().unwrap())],
    );
    let prove_out = prove_no_z3.expect_code(Exit::Diagnostics);
    assert!(prove_out.contains("\"contract_count\":1"), "{prove_out}");
    assert!(prove_out.contains("no Z3"), "{prove_out}");
    assert!(prove_out.contains("\"gate\":\"contracts\""), "{prove_out}");

    #[cfg(unix)]
    {
        let fifo = tree.path().join("dir/unopened_virtual.rc");
        let status = Command::new("mkfifo")
            .arg(&fifo)
            .status()
            .expect("run mkfifo");
        assert!(status.success());
        let fifo_budgets = format!("{} main data<=100\n", canon(&fifo));
        fs::write(tree.path().join("fifo.budgets"), fifo_budgets).expect("write fifo budgets");

        let mut child = Command::new(env!("CARGO_BIN_EXE_recant"))
            .current_dir(tree.path())
            .args([
                "harness",
                "-",
                "--stdin-filepath",
                "dir/unopened_virtual.rc",
                "--vectors",
                "named.vec",
                "--budgets",
                "fifo.budgets",
                "--zero-burn",
                "--json",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("run harness on unopened virtual fifo");
        let mut pipe = child.stdin.take().expect("piped stdin");
        let _ = pipe.write_all(IMPORTER.as_bytes());
        drop(pipe);
        let deadline = Instant::now() + Duration::from_secs(5);
        let out = loop {
            if child.try_wait().expect("poll harness").is_some() {
                break child.wait_with_output().expect("collect output");
            }
            if Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                panic!("harness attempted to open the virtual --stdin-filepath fifo");
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        assert_eq!(
            out.status.code(),
            Some(Exit::Ok as i32),
            "stdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );

        let sym_proj = Tree::new(
            "dash-symlink-budget",
            &[
                ("recant.toml", "[package]\nname = 'p'\nversion = '1'\n"),
                ("target.rc", CLEAN_2027),
                ("flat.vec", FLAT_VEC),
                ("proj.budgets", "- main data<=0\ntarget.rc main data<=100\n"),
            ],
        );
        std::os::unix::fs::symlink("target.rc", sym_proj.path().join("-"))
            .expect("dash symlink to target.rc");
        let sym_res = harness_pipe(
            &sym_proj,
            &[
                "-",
                "--vectors",
                "flat.vec",
                "--budgets",
                "proj.budgets",
                "--json",
            ],
            CLEAN_2027,
        );
        let sym_out = sym_res.expect_code(Exit::Diagnostics);
        assert!(sym_out.contains("\"ok\":false"), "{sym_out}");
        assert!(sym_out.contains("\"candidate\":\"-\""), "{sym_out}");
        assert!(sym_out.contains("\"program\":\"-\""), "{sym_out}");
        assert!(!sym_out.contains("\"program\":\"target.rc\""), "{sym_out}");
        assert!(sym_out.contains("\"gate\":\"budgets\""), "{sym_out}");

        let sym_imp = Tree::new(
            "dash-symlink-import",
            &[
                ("lib.rc", LIB),
                ("named.vec", NAMED_VEC),
                ("dash.budgets", "- main data<=100\n"),
            ],
        );
        std::os::unix::fs::symlink("lib.rc", sym_imp.path().join("-"))
            .expect("dash symlink to lib.rc");
        let imp_res = harness_pipe(
            &sym_imp,
            &[
                "-",
                "--vectors",
                "named.vec",
                "--budgets",
                "dash.budgets",
                "--json",
            ],
            IMPORTER,
        );
        let imp_out = imp_res.expect_code(Exit::Ok);
        assert!(imp_out.contains("\"ok\":true"), "{imp_out}");
        assert!(imp_out.contains("\"candidate\":\"-\""), "{imp_out}");
        assert!(imp_res.err.is_empty(), "imp stderr: {}", imp_res.err);
    }
}

#[test]
fn harness_literal_dash_reads_file_and_errors_precede_stdin() {
    let tree = Tree::new(
        "usage",
        &[
            ("-", CLEAN_2027),
            ("a.rc", CLEAN_2027),
            ("flat.vec", FLAT_VEC),
            ("empty.vec", ""),
            ("stop.vec", "// run: [0] -> stop SFuel with fuel 2\n"),
            ("bad_flat.vec", "// run: [0] => [1]\n"),
            ("bad_named_path.vec", "// run: { x[ = 1 } -> { x = 2 }\n"),
            ("bad_named_brace.vec", "// run: { x = 1 -> { x = 2 }\n"),
            (
                "bad_named_stop.vec",
                "// run: { x = 1 } -> stop SFuel with fuel 2\n",
            ),
            (
                "bad_named_mem.vec",
                "// run: { x = 1 } m [0] -> { x = 2 }\n",
            ),
            (
                "bad_named_io.vec",
                "// run: { x = 1 } in [1] -> { x = 2 }\n",
            ),
            ("bad_named_val.vec", "// run: { x = 1 + 2 } -> { x = 1 }\n"),
            (
                "bad_named_end_val.vec",
                "// run: { x = 0 } -> { x = 1 + 2 }\n",
            ),
            (
                "bad_named_dup.vec",
                "// run: { x = 0, x = 1 } -> { x = 1 }\n",
            ),
            (
                "bad_named_dup_idx.vec",
                "// run: { a[0] = 0, a[00] = 1 } -> { a[0] = 1 }\n",
            ),
            (
                "bad_named_end_dup.vec",
                "// run: { x = 0 } -> { x = 1, x = 2 }\n",
            ),
            (
                "bad_named_huge.vec",
                "// run: { x = 99999999999999999999999 } -> { x = 0 }\n",
            ),
            (
                "bad_named_kw_start.vec",
                "// run: { mode = if::fi } -> { mode = Mode::A }\n",
            ),
            (
                "bad_named_kw_end.vec",
                "// run: { mode = Mode::A } -> { mode = if::fi }\n",
            ),
            ("bad.budgets", "a.rc main\n"),
            ("bad.params", "not_a_param_line\n"),
            ("broken_proj/recant.toml", "[package\n"),
        ],
    );
    let dash_budget = format!("{} main data<=100\n", canon(&tree.path().join("-")));
    fs::write(tree.path().join("ok.budgets"), dash_budget).expect("write ok.budgets");

    let literal = harness_unread_stdin(
        &tree,
        &[
            "--vectors",
            "flat.vec",
            "--budgets",
            "ok.budgets",
            "--json",
            "--",
            "-",
        ],
    );
    let lit_out = literal.expect_code(Exit::Ok);
    assert!(lit_out.contains("\"ok\":true"), "{lit_out}");
    assert!(lit_out.contains("\"candidate\":\"-\""), "{lit_out}");

    let cases: &[(&[&str], Exit, &str)] = &[
        (
            &["-", "-", "--vectors", "flat.vec", "--budgets", "ok.budgets"],
            Exit::Usage,
            "recant: stdin `-` cannot be given twice",
        ),
        (
            &[
                "-",
                "a.rc",
                "--vectors",
                "flat.vec",
                "--budgets",
                "ok.budgets",
            ],
            Exit::Usage,
            "recant: stdin `-` and the file `a.rc` together: `harness` takes one candidate",
        ),
        (
            &[
                "a.rc",
                "-",
                "--vectors",
                "flat.vec",
                "--budgets",
                "ok.budgets",
            ],
            Exit::Usage,
            "recant: stdin `-` and the file `a.rc` together: `harness` takes one candidate",
        ),
        (
            &[
                "-",
                "--vectors",
                "flat.vec",
                "--budgets",
                "ok.budgets",
                "--",
                "-",
            ],
            Exit::Usage,
            "recant: stdin `-` and the file `-` together: `harness` takes one candidate",
        ),
        (
            &[
                "a.rc",
                "--stdin-filepath",
                "v.rc",
                "--vectors",
                "flat.vec",
                "--budgets",
                "ok.budgets",
            ],
            Exit::Usage,
            "recant: --stdin-filepath requires stdin `-`",
        ),
        (
            &[
                "--stdin-filepath",
                "v.rc",
                "--vectors",
                "flat.vec",
                "--budgets",
                "ok.budgets",
                "--",
                "-",
            ],
            Exit::Usage,
            "recant: --stdin-filepath requires stdin `-`",
        ),
        (
            &[
                "-",
                "--stdin-filepath",
                "",
                "--vectors",
                "flat.vec",
                "--budgets",
                "ok.budgets",
            ],
            Exit::Usage,
            "recant: --stdin-filepath needs a non-empty PATH",
        ),
        (
            &[
                "-",
                "--vectors",
                "flat.vec",
                "--budgets",
                "ok.budgets",
                "--stdin-filepath",
            ],
            Exit::Usage,
            "recant: `--stdin-filepath` needs a value",
        ),
        (
            &[
                "-",
                "--stdin-filepath",
                "--json",
                "--vectors",
                "flat.vec",
                "--budgets",
                "ok.budgets",
            ],
            Exit::Usage,
            "recant: `--stdin-filepath` needs a value",
        ),
        (
            &[
                "-",
                "--stdin-filepath",
                "--stdin-filepath",
                "--vectors",
                "flat.vec",
                "--budgets",
                "ok.budgets",
            ],
            Exit::Usage,
            "recant: `--stdin-filepath` needs a value",
        ),
        (
            &[
                "-",
                "--stdin-filepath",
                "--vectors",
                "flat.vec",
                "--budgets",
                "ok.budgets",
            ],
            Exit::Usage,
            "recant: `--stdin-filepath` needs a value",
        ),
        (
            &["-", "--stdin-filepath", "--", "-"],
            Exit::Usage,
            "recant: `--stdin-filepath` needs a value",
        ),
        (
            &[
                "-",
                "--stdin-filepath",
                "a.rc",
                "--stdin-filepath",
                "b.rc",
                "--vectors",
                "flat.vec",
                "--budgets",
                "ok.budgets",
            ],
            Exit::Usage,
            "recant: `--stdin-filepath` is given twice",
        ),
        (
            &["-", "--budgets", "ok.budgets"],
            Exit::Usage,
            "recant: `harness` needs `--vectors VECTORS.txt`: the task owns it",
        ),
        (
            &["-", "--vectors", "flat.vec"],
            Exit::Usage,
            "recant: `harness` needs `--budgets BUDGETS.txt`: the task owns it",
        ),
        (
            &["-", "--vectors", "missing.vec", "--budgets", "ok.budgets"],
            Exit::Io,
            "recant: missing.vec: ",
        ),
        (
            &["-", "--vectors", "flat.vec", "--budgets", "missing.budgets"],
            Exit::Io,
            "recant: missing.budgets: ",
        ),
        (
            &[
                "-",
                "--vectors",
                "flat.vec",
                "--budgets",
                "ok.budgets",
                "--params",
                "missing.params",
            ],
            Exit::Io,
            "recant: missing.params: ",
        ),
        (
            &["-", "--vectors", "empty.vec", "--budgets", "ok.budgets"],
            Exit::Usage,
            "recant: empty.vec: no vector",
        ),
        (
            &["-", "--vectors", "stop.vec", "--budgets", "ok.budgets"],
            Exit::Usage,
            "recant: stop.vec: vector 1 states a stop",
        ),
        (
            &["-", "--vectors", "bad_flat.vec", "--budgets", "ok.budgets"],
            Exit::Usage,
            "recant: bad_flat.vec:",
        ),
        (
            &[
                "-",
                "--vectors",
                "bad_named_path.vec",
                "--budgets",
                "ok.budgets",
            ],
            Exit::Usage,
            "recant: bad_named_path.vec:",
        ),
        (
            &[
                "-",
                "--vectors",
                "bad_named_brace.vec",
                "--budgets",
                "ok.budgets",
            ],
            Exit::Usage,
            "recant: bad_named_brace.vec:",
        ),
        (
            &[
                "-",
                "--vectors",
                "bad_named_val.vec",
                "--budgets",
                "ok.budgets",
            ],
            Exit::Usage,
            "recant: bad_named_val.vec:",
        ),
        (
            &[
                "-",
                "--vectors",
                "bad_named_end_val.vec",
                "--budgets",
                "ok.budgets",
            ],
            Exit::Usage,
            "recant: bad_named_end_val.vec:",
        ),
        (
            &[
                "-",
                "--vectors",
                "bad_named_dup.vec",
                "--budgets",
                "ok.budgets",
            ],
            Exit::Usage,
            "recant: bad_named_dup.vec:",
        ),
        (
            &[
                "-",
                "--vectors",
                "bad_named_dup_idx.vec",
                "--budgets",
                "ok.budgets",
            ],
            Exit::Usage,
            "recant: bad_named_dup_idx.vec:",
        ),
        (
            &[
                "-",
                "--vectors",
                "bad_named_end_dup.vec",
                "--budgets",
                "ok.budgets",
            ],
            Exit::Usage,
            "recant: bad_named_end_dup.vec:",
        ),
        (
            &[
                "-",
                "--vectors",
                "bad_named_huge.vec",
                "--budgets",
                "ok.budgets",
            ],
            Exit::Usage,
            "recant: bad_named_huge.vec:",
        ),
        (
            &[
                "-",
                "--vectors",
                "bad_named_kw_start.vec",
                "--budgets",
                "ok.budgets",
            ],
            Exit::Usage,
            "recant: bad_named_kw_start.vec:",
        ),
        (
            &[
                "-",
                "--vectors",
                "bad_named_kw_end.vec",
                "--budgets",
                "ok.budgets",
            ],
            Exit::Usage,
            "recant: bad_named_kw_end.vec:",
        ),
        (
            &[
                "-",
                "--vectors",
                "bad_named_stop.vec",
                "--budgets",
                "ok.budgets",
            ],
            Exit::Usage,
            "recant: bad_named_stop.vec: vector 1 states a stop",
        ),
        (
            &[
                "-",
                "--vectors",
                "bad_named_mem.vec",
                "--budgets",
                "ok.budgets",
            ],
            Exit::Usage,
            "recant: bad_named_mem.vec:",
        ),
        (
            &[
                "-",
                "--vectors",
                "bad_named_io.vec",
                "--budgets",
                "ok.budgets",
            ],
            Exit::Usage,
            "recant: bad_named_io.vec:",
        ),
        (
            &["-", "--vectors", "flat.vec", "--budgets", "bad.budgets"],
            Exit::Usage,
            "recant: bad.budgets:",
        ),
        (
            &[
                "-",
                "--vectors",
                "flat.vec",
                "--budgets",
                "ok.budgets",
                "--params",
                "bad.params",
            ],
            Exit::Usage,
            "recant: bad.params:",
        ),
    ];

    for (args, exit, want) in cases {
        harness_unread_stdin(&tree, args).says(*exit, want);
        let bin = harness_bytes(tree.path(), args, INVALID_UTF8);
        bin.says(*exit, want);
        assert!(!bin.err.starts_with("recant: stdin:"), "{}", bin.show());
    }

    let manifest_args = [
        "-",
        "--stdin-filepath",
        "broken_proj/src/a.rc",
        "--vectors",
        "flat.vec",
        "--budgets",
        "ok.budgets",
    ];
    let manifest_open = harness_unread_stdin(&tree, &manifest_args);
    manifest_open.says(Exit::Diagnostics, "recant: ");
    assert!(
        manifest_open.err.contains("recant.toml"),
        "{}",
        manifest_open.show()
    );
    let manifest_bin = harness_bytes(tree.path(), &manifest_args, INVALID_UTF8);
    manifest_bin.says(Exit::Diagnostics, "recant: ");
    assert!(
        manifest_bin.err.contains("recant.toml"),
        "{}",
        manifest_bin.show()
    );

    harness_bytes(
        tree.path(),
        &["-", "--vectors", "flat.vec", "--budgets", "ok.budgets"],
        INVALID_UTF8,
    )
    .says(Exit::Io, "recant: stdin:");
}

#[test]
fn harness_help_man_and_completions_list_stdin() {
    let tree = Tree::new("help", &[]);
    let help = recant_in(tree.path(), &["--help"]);
    assert_eq!(help.code, Exit::Ok, "{help:?}");
    for want in [
        "  recant harness CANDIDATE.rc --vectors VECTORS.txt --budgets BUDGETS.txt [--params PARAMS]\n                 [--prove] [--json] [--zero-burn] [--stdin-filepath PATH] (input: CANDIDATE.rc|-)\n",
        "- reads the candidate\n             from stdin, after -- it is a file named -; --stdin-filepath PATH names stdin in diagnostics,\n             verdicts, budgets and JSON and resolves its imports and project from PATH's directory",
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
        "Passing - instead of a file gates one candidate from standard input;\nafter -- it is a file named -.\n.BI --stdin-filepath \" PATH\"\nnames that candidate in diagnostics, verdicts, budgets and JSON and\nresolves its imports and its project from the directory of PATH.\n",
        "or in harness, where it resolves imports and the project",
    ] {
        assert!(text.contains(want), "missing `{want}` in man page");
    }

    let bash = recant_in(tree.path(), &["completions", "bash"]);
    assert_eq!(bash.code, Exit::Ok, "{bash:?}");
    let bash_part = section(&bash.out, "\n    harness)\n", "\n      ;;\n");
    assert!(
        bash_part.contains("--prove --json --zero-burn --stdin-filepath"),
        "{bash_part}"
    );

    let zsh = recant_in(tree.path(), &["completions", "zsh"]);
    assert_eq!(zsh.code, Exit::Ok, "{zsh:?}");
    let zsh_part = section(&zsh.out, "\n        harness)\n", "\n          ;;\n");
    assert!(zsh_part.contains("'--stdin-filepath["), "{zsh_part}");
    assert!(
        zsh_part.contains("or in harness, where it resolves imports and the project"),
        "{zsh_part}"
    );

    let fish = recant_in(tree.path(), &["completions", "fish"]);
    assert_eq!(fish.code, Exit::Ok, "{fish:?}");
    assert!(
        fish.out
            .contains("-n '__fish_seen_subcommand_from harness' -l stdin-filepath -r -d "),
        "{}",
        fish.out
    );
}

#[test]
fn harness_bench_debug_and_fuzz_reuse_manifest_and_stay_single_pass() {
    let manifest = "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2027\"\n\n[dependencies]\npkg = { path = \"vendor/pkg\" }\n";
    let helper = "edition \"2027\"\nconst STEP: u32 = 3\nstruct Boxed { v: u32 }\n";
    let main_src = "edition \"2027\"\nimport \"pkg/helper.rc\" as pkg\nb: pkg::Boxed\nfn main() {\n  b.v += pkg::STEP\n}\n";
    let tree = Tree::new(
        "manifest-reuse-four",
        &[
            ("recant.toml", manifest),
            ("vendor/pkg/src/helper.rc", helper),
            ("main.rc", main_src),
            ("named.vec", "// run: { b.v = 4 } -> { b.v = 7 }\n"),
            ("task.budgets", "main.rc main data<=20\n"),
            ("virtual.budgets", "virtual.rc main data<=20\n"),
            ("dbg.script", "continue\nprint b.v\nquit\n"),
        ],
    );
    let expected_parse = (main_src.len() + helper.len()) as u64;
    let run_metered =
        |args: &[&str], stdin_src: Option<&str>| -> (Option<i32>, String, String, u64) {
            let meter = Temp::new("manifest-reuse-meter");
            let mut cmd = Command::new(env!("CARGO_BIN_EXE_recant"));
            cmd.args(args)
                .current_dir(tree.path())
                .env("RECANT_METER_OUT", meter.path());
            let stdin_file = stdin_src.map(|s| {
                let f = Temp::new("manifest-reuse-stdin");
                fs::write(f.path(), s).expect("stdin file");
                cmd.stdin(fs::File::open(f.path()).expect("open stdin"));
                f
            });
            let out = cmd.output().expect("run recant");
            drop(stdin_file);
            let raw = fs::read_to_string(meter.path()).expect("read meter");
            let work = recant_meter::read_work(&raw).expect("parse meter");
            (
                out.status.code(),
                String::from_utf8(out.stdout).expect("utf8 stdout"),
                String::from_utf8(out.stderr).expect("utf8 stderr"),
                work.get(recant_meter::Unit::Parse),
            )
        };

    for (args, stdin_src) in [
        (
            vec![
                "bench",
                "main.rc",
                "--iterations",
                "1",
                "--warmup",
                "0",
                "--set",
                "b.v=4",
                "--json",
            ],
            None,
        ),
        (
            vec![
                "bench",
                "-",
                "--stdin-filepath",
                "virtual.rc",
                "--iterations",
                "1",
                "--warmup",
                "0",
                "--set",
                "b.v=4",
                "--json",
            ],
            Some(main_src),
        ),
        (
            vec![
                "debug",
                "main.rc",
                "--set",
                "b.v=4",
                "--script",
                "dbg.script",
            ],
            None,
        ),
        (
            vec![
                "debug",
                "-",
                "--stdin-filepath",
                "virtual.rc",
                "--set",
                "b.v=4",
                "--script",
                "dbg.script",
            ],
            Some(main_src),
        ),
        (
            vec!["fuzz", "main.rc", "--iterations", "2", "--set", "b.v=4"],
            None,
        ),
        (
            vec![
                "fuzz",
                "-",
                "--stdin-filepath",
                "virtual.rc",
                "--iterations",
                "2",
                "--set",
                "b.v=4",
            ],
            Some(main_src),
        ),
        (
            vec![
                "harness",
                "main.rc",
                "--vectors",
                "named.vec",
                "--budgets",
                "task.budgets",
                "--json",
            ],
            None,
        ),
        (
            vec![
                "harness",
                "-",
                "--stdin-filepath",
                "virtual.rc",
                "--vectors",
                "named.vec",
                "--budgets",
                "virtual.budgets",
                "--json",
            ],
            Some(main_src),
        ),
    ] {
        let (code, out, err, parse_bytes) = run_metered(&args, stdin_src);
        assert_eq!(
            code,
            Some(Exit::Ok as i32),
            "{args:?}\nstdout={out}\nstderr={err}"
        );
        assert_eq!(
            parse_bytes, expected_parse,
            "single-pass parse bytes for {args:?}"
        );
    }

    let bad = Tree::new(
        "harness-bad-manifest-file",
        &[
            ("recant.toml", "[unknown]\n"),
            ("main.rc", CLEAN_2027),
            ("flat.vec", FLAT_VEC),
            ("task.budgets", "main.rc main data<=20\n"),
        ],
    );
    let bad_file = harness_pipe(
        &bad,
        &[
            "main.rc",
            "--vectors",
            "flat.vec",
            "--budgets",
            "task.budgets",
            "--json",
        ],
        "",
    );
    let bad_out = bad_file.expect_code(Exit::Diagnostics);
    assert!(bad_out.contains("\"ok\":false"), "{bad_out}");
    assert!(bad_out.contains("\"reason\":\"1 diagnostics:"), "{bad_out}");
    assert!(bad_out.contains("R-WF-025"), "{bad_out}");
    assert!(bad_out.contains("recant.toml"), "{bad_out}");
    assert_eq!(bad_file.err, "");

    let generic_local_src = "edition \"2027\"\nimport \"pkg/helper.rc\" as pkg\nb: pkg::Boxed\nfn work<const N: u32>(x: &mut u32) {\n  local scratch: [pkg::Boxed; N] {\n    x += pkg::STEP\n  } delocal scratch\n}\nfn main() {\n  b.v += pkg::STEP\n}\n";
    fs::write(tree.path().join("generic_local.rc"), generic_local_src)
        .expect("write generic_local.rc");
    fs::write(
        tree.path().join("generic_local.budgets"),
        "generic_local.rc main data<=20\n",
    )
    .expect("write generic_local.budgets");
    let expected_generic_local_parse = (generic_local_src.len() + helper.len()) as u64;
    for (args, stdin_src, want_code, want_err) in [
        (
            vec![
                "harness",
                "generic_local.rc",
                "--vectors",
                "named.vec",
                "--budgets",
                "generic_local.budgets",
                "--json",
            ],
            None,
            Exit::Ok,
            "",
        ),
        (
            vec![
                "harness",
                "-",
                "--stdin-filepath",
                "virtual.rc",
                "--vectors",
                "named.vec",
                "--budgets",
                "virtual.budgets",
                "--json",
            ],
            Some(generic_local_src),
            Exit::Ok,
            "",
        ),
        (
            vec!["fuzz", "generic_local.rc", "--iterations", "2"],
            None,
            Exit::Ok,
            "",
        ),
        (
            vec![
                "fuzz",
                "-",
                "--stdin-filepath",
                "virtual.rc",
                "--iterations",
                "2",
            ],
            Some(generic_local_src),
            Exit::Ok,
            "",
        ),
        (
            vec!["fuzz", "generic_local.rc", "--iterations", "2", "--named"],
            None,
            Exit::Ok,
            "",
        ),
        (
            vec![
                "fuzz",
                "-",
                "--stdin-filepath",
                "virtual.rc",
                "--iterations",
                "2",
                "--named",
            ],
            Some(generic_local_src),
            Exit::Ok,
            "",
        ),
    ] {
        let (code, out, err, parse_bytes) = run_metered(&args, stdin_src);
        assert_eq!(
            code,
            Some(want_code as i32),
            "{args:?}\nstdout={out}\nstderr={err}"
        );
        if !want_err.is_empty() {
            assert!(err.contains(want_err), "{args:?}: stderr={err}");
        }
        assert_eq!(
            parse_bytes, expected_generic_local_parse,
            "generic-local path must stay single-pass for {args:?}"
        );
    }

    #[cfg(unix)]
    {
        for (tag, args) in [
            (
                "bench",
                vec![
                    "bench",
                    "-",
                    "--stdin-filepath",
                    "virtual.rc",
                    "--iterations",
                    "1",
                    "--warmup",
                    "0",
                    "--set",
                    "b.v=4",
                    "--json",
                ],
            ),
            (
                "debug",
                vec![
                    "debug",
                    "-",
                    "--stdin-filepath",
                    "virtual.rc",
                    "--set",
                    "b.v=4",
                    "--script",
                    "dbg.script",
                ],
            ),
            (
                "fuzz",
                vec![
                    "fuzz",
                    "-",
                    "--stdin-filepath",
                    "virtual.rc",
                    "--iterations",
                    "2",
                    "--set",
                    "b.v=4",
                ],
            ),
            (
                "harness",
                vec![
                    "harness",
                    "-",
                    "--stdin-filepath",
                    "virtual.rc",
                    "--vectors",
                    "named.vec",
                    "--budgets",
                    "virtual.budgets",
                    "--json",
                ],
            ),
        ] {
            let fifo_tree = Tree::new(
                &format!("manifest-once-{tag}"),
                &[
                    ("vendor/pkg/src/helper.rc", helper),
                    ("named.vec", "// run: { b.v = 4 } -> { b.v = 7 }\n"),
                    ("virtual.budgets", "virtual.rc main data<=20\n"),
                    ("dbg.script", "continue\nprint b.v\nquit\n"),
                ],
            );
            let toml_fifo = fifo_tree.path().join("recant.toml");
            assert!(
                Command::new("mkfifo")
                    .arg(&toml_fifo)
                    .status()
                    .expect("mkfifo recant.toml")
                    .success()
            );
            let mut child = Command::new(env!("CARGO_BIN_EXE_recant"))
                .current_dir(fifo_tree.path())
                .args(&args)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .expect("start recant stdin manifest-once probe");
            fs::write(&toml_fifo, manifest).expect("feed first manifest open");
            fs::remove_file(&toml_fifo).expect("remove manifest fifo");
            fs::write(&toml_fifo, "[broken]\n").expect("poison manifest after first open");
            let mut pipe = child.stdin.take().expect("piped stdin");
            pipe.write_all(main_src.as_bytes()).expect("write stdin");
            drop(pipe);
            let out = child.wait_with_output().expect("collect output");
            assert_eq!(
                out.status.code(),
                Some(Exit::Ok as i32),
                "{tag} reopened recant.toml after pre-stdin discovery:\nstdout={}\nstderr={}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr),
            );
        }

        let file_tree = Tree::new(
            "manifest-once-harness-file",
            &[
                ("main.rc", main_src),
                ("named.vec", "// run: { b.v = 4 } -> { b.v = 7 }\n"),
                ("task.budgets", "main.rc main data<=20\n"),
            ],
        );
        let toml_fifo = file_tree.path().join("recant.toml");
        let helper_fifo = file_tree.path().join("vendor/pkg/src/helper.rc");
        fs::create_dir_all(helper_fifo.parent().unwrap()).expect("vendor dir");
        assert!(
            Command::new("mkfifo")
                .arg(&toml_fifo)
                .status()
                .expect("mkfifo recant.toml")
                .success()
        );
        assert!(
            Command::new("mkfifo")
                .arg(&helper_fifo)
                .status()
                .expect("mkfifo helper.rc")
                .success()
        );
        let child = Command::new(env!("CARGO_BIN_EXE_recant"))
            .current_dir(file_tree.path())
            .args([
                "harness",
                "main.rc",
                "--vectors",
                "named.vec",
                "--budgets",
                "task.budgets",
                "--json",
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("start recant harness file manifest-once probe");
        fs::write(&toml_fifo, manifest).expect("feed first manifest open");
        fs::remove_file(&toml_fifo).expect("remove manifest fifo");
        fs::write(&toml_fifo, "[broken]\n").expect("poison manifest after first open");
        fs::write(&helper_fifo, helper).expect("feed dependency open");
        let out = child
            .wait_with_output()
            .expect("collect harness file output");
        assert_eq!(
            out.status.code(),
            Some(Exit::Ok as i32),
            "harness file mode reopened recant.toml:\nstdout={}\nstderr={}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr),
        );

        let raw_mem_src = "edition \"2027\"\nimport \"pkg/helper.rc\" as pkg\nb: pkg::Boxed\nfn work<const N: u32>(x: &mut u32) {\n  local scratch: [pkg::Boxed; N] {\n    x += pkg::STEP\n  } delocal scratch\n}\nfn main()\n  ensures m[0] == m[0]\n{\n  b.v += pkg::STEP\n}\n// run: { b.v = 4 } -> { b.v = 7 }\n";
        let raw_mem_tree = Tree::new(
            "manifest-once-fuzz-raw-mem",
            &[("vendor/pkg/src/helper.rc", helper)],
        );
        let toml_fifo = raw_mem_tree.path().join("recant.toml");
        assert!(
            Command::new("mkfifo")
                .arg(&toml_fifo)
                .status()
                .expect("mkfifo recant.toml")
                .success()
        );
        let meter = Temp::new("fuzz-raw-mem-meter");
        let mut child = Command::new(env!("CARGO_BIN_EXE_recant"))
            .current_dir(raw_mem_tree.path())
            .env("RECANT_METER_OUT", meter.path())
            .args([
                "fuzz",
                "-",
                "--stdin-filepath",
                "virtual.rc",
                "--iterations",
                "2",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("start fuzz raw-memory probe");
        fs::write(&toml_fifo, manifest).expect("feed first manifest open");
        fs::remove_file(&toml_fifo).expect("remove manifest fifo");
        fs::write(&toml_fifo, "[broken]\n").expect("poison manifest after first open");
        let mut pipe = child.stdin.take().expect("piped stdin");
        pipe.write_all(raw_mem_src.as_bytes()).expect("write stdin");
        drop(pipe);
        let out = child
            .wait_with_output()
            .expect("collect fuzz raw-mem output");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(
            out.status.code(),
            Some(Exit::Usage as i32),
            "stdout={}\nstderr={stderr}",
            String::from_utf8_lossy(&out.stdout),
        );
        assert!(stderr.contains("uses raw memory"), "stderr={stderr}");
        assert!(
            !stderr.contains("R-WF-025"),
            "reopened poisoned manifest: {stderr}"
        );
        let raw = fs::read_to_string(meter.path()).expect("read meter");
        let work = recant_meter::read_work(&raw).expect("parse meter");
        assert_eq!(
            work.get(recant_meter::Unit::Parse),
            (raw_mem_src.len() + helper.len()) as u64
        );
    }
}
