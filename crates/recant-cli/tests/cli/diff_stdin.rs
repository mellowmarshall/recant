#![doc = "`recant diff` stdin (`-`) and `--stdin-filepath PATH` (#1863):"]
#![doc = "accepts `-` for at most one of BASE or TARGET (with `-- -` kept literal),"]
#![doc = "resolves imports and projects from PATH, and compiles each side once."]

use crate::support::{examples_dir, no_tools, recant_in};
use recant_cli::exit::Exit;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const CLEAN_BASE: &str = "\
edition \"2027\"
x: u32
fn main() {
  x += 1
}
";

const TWO_VAR_BASE: &str = "\
edition \"2027\"
x: u32
y: u32
fn main() {
  x += 1
}
";

const CLEAN_TARGET: &str = "\
edition \"2027\"
x: u32
fn main() {
  x += 1
  x += 2
}
";

const FLAT_RUNS_BASE: &str = "\
// run: [1] -> [2]
// run: [5] -> [6]
edition \"2027\"
x: u32
fn main() {
  x += 1
}
";

const FLAT_RUNS_TARGET: &str = "\
// run: [1] -> [4]
// run: [5] -> [8]
edition \"2027\"
x: u32
fn main() {
  x += 1
  x += 2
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

const IMPORTER_BASE: &str = "\
// run: { p.a = 1, p.b = 2 } -> { p.a = 3, p.b = 4 }
edition \"2027\"
import \"lib.rc\" as L
import \"lib.rc\" as M
p: L::Pair
fn main() {
  p.a += L::K
  p.b += M::K
}
";

const IMPORTER_TARGET: &str = "\
// run: { p.a = 1, p.b = 2 } -> { p.a = 5, p.b = 4 }
edition \"2027\"
import \"lib.rc\" as L
import \"lib.rc\" as M
p: L::Pair
fn main() {
  p.a += L::K
  p.a += L::K
  p.b += M::K
}
";

const ARRAY_BASE: &str = "\
edition \"2027\"
a: [u32; 4]
fn main() {
  a[2] += 1
}
";

const ARRAY_TARGET: &str = "\
edition \"2027\"
a: [u32; 4]
fn main() {
  a[2] += 1
  a[2] += 2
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

const CONTRACT_2027: &str = "\
edition \"2027\"
x: u32
fn main()
  ensures x == old(x) + 1
{
  x += 1
}
";

const CONTRACT_BURN_2027: &str = "\
edition \"2027\"
x: u32
fn main()
  ensures x == 0
{
  burn x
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
            let candidate = base.join(format!("recant-cli-diff-stdin-{pid}-{tag}-{attempt}"));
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

fn diff_bytes_env(dir: &Path, args: &[&str], stdin: &[u8], env: &[(&str, &Path)]) -> Res {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_recant"));
    cmd.current_dir(dir)
        .arg("diff")
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (k, v) in env {
        cmd.env(k, v);
    }
    let mut child = cmd.spawn().expect("run recant diff");
    let mut pipe = child.stdin.take().expect("piped stdin");
    let _ = pipe.write_all(stdin);
    drop(pipe);
    let out = child.wait_with_output().expect("wait for recant diff");
    Res {
        code: out.status.code(),
        out: String::from_utf8(out.stdout).expect("utf-8 stdout"),
        err: String::from_utf8(out.stderr).expect("utf-8 stderr"),
    }
}

fn diff_pipe(dir: &Path, args: &[&str], stdin: &str) -> Res {
    diff_bytes_env(dir, args, stdin.as_bytes(), &[])
}

struct Reap(Option<std::process::Child>);

impl Drop for Reap {
    fn drop(&mut self) {
        if let Some(mut child) = self.0.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

fn wait_bounded(mut child: Reap, deadline: Instant, context: &str) -> Res {
    loop {
        if child
            .0
            .as_mut()
            .expect("live child")
            .try_wait()
            .expect("poll recant diff")
            .is_some()
        {
            let out = child
                .0
                .take()
                .expect("finished child")
                .wait_with_output()
                .expect("collect output");
            return Res {
                code: out.status.code(),
                out: String::from_utf8(out.stdout).expect("utf-8 stdout"),
                err: String::from_utf8(out.stderr).expect("utf-8 stderr"),
            };
        }
        assert!(
            Instant::now() < deadline,
            "recant diff timed out: {context}"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn diff_bounded(dir: &Path, args: &[&str]) -> Res {
    let child = Reap(Some(
        Command::new(env!("CARGO_BIN_EXE_recant"))
            .current_dir(dir)
            .arg("diff")
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("run bounded recant diff"),
    ));
    wait_bounded(
        child,
        Instant::now() + Duration::from_secs(5),
        &format!("args={args:?}"),
    )
}

fn diff_unread_stdin(tree: &Tree, args: &[&str]) -> Res {
    let mut child = Reap(Some(
        Command::new(env!("CARGO_BIN_EXE_recant"))
            .current_dir(tree.path())
            .arg("diff")
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("run recant diff with open stdin"),
    ));
    let held_stdin = child
        .0
        .as_mut()
        .expect("live child")
        .stdin
        .take()
        .expect("piped stdin");
    let res = wait_bounded(
        child,
        Instant::now() + Duration::from_secs(5),
        &format!("unread stdin args={args:?}"),
    );
    drop(held_stdin);
    res
}

#[cfg(target_os = "linux")]
fn run_manifest_overwrite_case(
    dir: &Path,
    fifo_name: &str,
    stdin_filepath: &str,
    manifest_rel: &str,
    stdin_src: &str,
) -> Res {
    use std::os::unix::fs::OpenOptionsExt;

    let base_fifo = dir.join(fifo_name);
    let status = Command::new("mkfifo")
        .arg(&base_fifo)
        .status()
        .expect("create base fifo");
    assert!(status.success(), "mkfifo failed");
    let mut child = Reap(Some(
        Command::new(env!("CARGO_BIN_EXE_recant"))
            .current_dir(dir)
            .args([
                "diff",
                fifo_name,
                "-",
                "--stdin-filepath",
                stdin_filepath,
                "--json",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("run recant diff for manifest reuse"),
    ));
    let mut stdin_pipe = child
        .0
        .as_mut()
        .expect("live child")
        .stdin
        .take()
        .expect("piped stdin");
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut fifo_writer = loop {
        if child
            .0
            .as_mut()
            .expect("live child")
            .try_wait()
            .expect("poll child before fifo open")
            .is_some()
        {
            drop(stdin_pipe);
            let out = child
                .0
                .take()
                .expect("finished child")
                .wait_with_output()
                .expect("collect early exit");
            panic!(
                "child exited before opening {fifo_name}: {:?}\n{}\n{}",
                out.status.code(),
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            );
        }
        match fs::OpenOptions::new()
            .write(true)
            .custom_flags(0o4000)
            .open(&base_fifo)
        {
            Ok(writer) => break writer,
            Err(_) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(err) => panic!("timed out opening {fifo_name}: {err}"),
        }
    };
    fs::write(dir.join(manifest_rel), "[package\n")
        .expect("corrupt manifest after pre-stdin validation");
    fifo_writer
        .write_all(CLEAN_BASE.as_bytes())
        .expect("write base fifo");
    drop(fifo_writer);
    stdin_pipe
        .write_all(stdin_src.as_bytes())
        .expect("write stdin");
    drop(stdin_pipe);
    wait_bounded(child, deadline, stdin_filepath)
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
fn diff_stdin_matches_file_on_base_and_target_across_formats_sets_runs_opt_and_gates() {
    let tree = Tree::new(
        "parity",
        &[
            ("base.rc", CLEAN_BASE),
            ("two_var.rc", TWO_VAR_BASE),
            ("target.rc", CLEAN_TARGET),
            ("runs_base.rc", FLAT_RUNS_BASE),
            ("runs_target.rc", FLAT_RUNS_TARGET),
            ("lib.rc", LIB),
            ("imp_base.rc", IMPORTER_BASE),
            ("imp_target.rc", IMPORTER_TARGET),
            ("arr_base.rc", ARRAY_BASE),
            ("arr_target.rc", ARRAY_TARGET),
            ("burn.rc", BURN_2027),
            ("broken.rc", BROKEN_2027),
        ],
    );

    type ParityCase = (
        &'static str,
        &'static str,
        &'static str,
        &'static str,
        &'static [&'static str],
        Exit,
    );
    let cases: &[ParityCase] = &[
        (
            "base.rc",
            CLEAN_BASE,
            "target.rc",
            CLEAN_TARGET,
            &[],
            Exit::Ok,
        ),
        (
            "base.rc",
            CLEAN_BASE,
            "target.rc",
            CLEAN_TARGET,
            &["--markdown"],
            Exit::Ok,
        ),
        (
            "base.rc",
            CLEAN_BASE,
            "target.rc",
            CLEAN_TARGET,
            &["--json"],
            Exit::Ok,
        ),
        (
            "base.rc",
            CLEAN_BASE,
            "target.rc",
            CLEAN_TARGET,
            &["--opt", "--json"],
            Exit::Ok,
        ),
        (
            "runs_base.rc",
            FLAT_RUNS_BASE,
            "runs_target.rc",
            FLAT_RUNS_TARGET,
            &["--json"],
            Exit::Ok,
        ),
        (
            "imp_base.rc",
            IMPORTER_BASE,
            "imp_target.rc",
            IMPORTER_TARGET,
            &["--json"],
            Exit::Ok,
        ),
        (
            "imp_base.rc",
            IMPORTER_BASE,
            "imp_target.rc",
            IMPORTER_TARGET,
            &["--set", "p.a=4", "--json"],
            Exit::Ok,
        ),
        (
            "imp_base.rc",
            IMPORTER_BASE,
            "imp_target.rc",
            IMPORTER_TARGET,
            &["--set", "p.a=4", "--markdown"],
            Exit::Ok,
        ),
        (
            "arr_base.rc",
            ARRAY_BASE,
            "arr_target.rc",
            ARRAY_TARGET,
            &["--set", "a[2]=7", "--json"],
            Exit::Ok,
        ),
        (
            "base.rc",
            CLEAN_BASE,
            "target.rc",
            CLEAN_TARGET,
            &["--store", "5", "--json"],
            Exit::Ok,
        ),
        (
            "base.rc",
            CLEAN_BASE,
            "target.rc",
            CLEAN_TARGET,
            &["--fail-on-regression", "--json"],
            Exit::Diagnostics,
        ),
        (
            "burn.rc",
            BURN_2027,
            "base.rc",
            CLEAN_BASE,
            &["--zero-burn", "--json"],
            Exit::Ok,
        ),
        (
            "base.rc",
            CLEAN_BASE,
            "burn.rc",
            BURN_2027,
            &["--zero-burn", "--json"],
            Exit::Diagnostics,
        ),
        (
            "base.rc",
            CLEAN_BASE,
            "broken.rc",
            BROKEN_2027,
            &[],
            Exit::Diagnostics,
        ),
        (
            "broken.rc",
            BROKEN_2027,
            "base.rc",
            CLEAN_BASE,
            &[],
            Exit::Diagnostics,
        ),
    ];

    for (base_file, base_src, target_file, target_src, flags, exit) in cases {
        let file_args = [&[*base_file, *target_file][..], flags].concat();
        let base_stdin_args = [
            &["-", *target_file, "--stdin-filepath", *base_file][..],
            flags,
        ]
        .concat();
        let target_stdin_args = [
            &[*base_file, "-", "--stdin-filepath", *target_file][..],
            flags,
        ]
        .concat();

        let from_files = diff_pipe(tree.path(), &file_args, "");
        let from_base = diff_pipe(tree.path(), &base_stdin_args, base_src);
        let from_target = diff_pipe(tree.path(), &target_stdin_args, target_src);

        assert_eq!(from_files.code, Some(*exit as i32), "{file_args:?}");
        assert_eq!(
            (from_base.code, &from_base.out, &from_base.err),
            (from_files.code, &from_files.out, &from_files.err),
            "base stdin parity args={base_stdin_args:?}"
        );
        assert_eq!(
            (from_target.code, &from_target.out, &from_target.err),
            (from_files.code, &from_files.out, &from_files.err),
            "target stdin parity args={target_stdin_args:?}"
        );
    }

    let bare_base = diff_pipe(tree.path(), &["-", "target.rc", "--json"], CLEAN_BASE);
    assert!(
        bare_base
            .ok()
            .contains("\"base\":\"-\",\"target\":\"target.rc\""),
        "{}",
        bare_base.out
    );

    let bare_target = diff_pipe(tree.path(), &["base.rc", "-", "--json"], CLEAN_TARGET);
    assert!(
        bare_target
            .ok()
            .contains("\"base\":\"base.rc\",\"target\":\"-\""),
        "{}",
        bare_target.out
    );

    diff_pipe(tree.path(), &["base.rc", "-"], BROKEN_2027).says(Exit::Diagnostics, "-:4:8: ");
    diff_pipe(tree.path(), &["base.rc", "-", "--zero-burn"], BURN_2027).says(
        Exit::Diagnostics,
        "recant: error: --zero-burn failed: - contains 1 burn/unburn instruction(s)",
    );
    diff_pipe(
        tree.path(),
        &["two_var.rc", "-", "--store", "1,2"],
        CLEAN_TARGET,
    )
    .says(Exit::Usage, "recant: --store on TARGET - has 2 words");
    diff_pipe(
        tree.path(),
        &["-", "target.rc", "--set", "nope=1"],
        CLEAN_BASE,
    )
    .says(Exit::Usage, "recant: --set on BASE -: ");

    let dotted = diff_pipe(
        tree.path(),
        &["base.rc", "-", "--stdin-filepath", "./--json", "--json"],
        CLEAN_TARGET,
    );
    assert!(
        dotted.ok().contains("\"target\":\"./--json\""),
        "{}",
        dotted.out
    );

    let colon_name = diff_pipe(
        tree.path(),
        &[
            "base.rc",
            "-",
            "--stdin-filepath",
            "HEAD:virtual.rc",
            "--json",
        ],
        CLEAN_TARGET,
    );
    assert!(
        colon_name.ok().contains("\"target\":\"HEAD:virtual.rc\""),
        "{}",
        colon_name.out
    );

    let md_special = diff_pipe(
        tree.path(),
        &[
            "base.rc",
            "-",
            "--stdin-filepath",
            "dir/a|b<c>\nd.rc",
            "--markdown",
        ],
        CLEAN_TARGET,
    );
    assert!(
        md_special.ok().contains("Target: `dir/a|b<c>\\nd.rc`\n"),
        "{}",
        md_special.out
    );

    let md_link = diff_pipe(
        tree.path(),
        &[
            "base.rc",
            "-",
            "--stdin-filepath",
            "[draft](other.rc)",
            "--markdown",
        ],
        CLEAN_TARGET,
    );
    assert!(
        md_link.ok().contains("Target: `[draft](other.rc)`\n"),
        "{}",
        md_link.out
    );

    let md_tick = diff_pipe(
        tree.path(),
        &["base.rc", "-", "--stdin-filepath", "a`b.rc", "--markdown"],
        CLEAN_TARGET,
    );
    assert!(
        md_tick.ok().contains("Target: ``a`b.rc``\n"),
        "{}",
        md_tick.out
    );

    let dotted_typo = diff_pipe(
        tree.path(),
        &["base.rc", "-", "--stdin-filepath", "./--typo", "--json"],
        CLEAN_TARGET,
    );
    assert!(
        dotted_typo.ok().contains("\"target\":\"./--typo\""),
        "{}",
        dotted_typo.out
    );

    let root = examples_dir().join("../../..");
    let feistel = examples_dir().join("scoped/with_feistel.rc");
    let feistel_src = fs::read_to_string(&feistel).expect("read with_feistel.rc");
    let rev = "HEAD:spec/lang/examples/scoped/with_feistel.rc";
    let rev_vs_stdin = diff_pipe(
        &root,
        &[
            rev,
            "-",
            "--stdin-filepath",
            "spec/lang/examples/scoped/with_feistel.rc",
            "--json",
        ],
        &feistel_src,
    );
    let rev_vs_file = diff_pipe(
        &root,
        &[rev, "spec/lang/examples/scoped/with_feistel.rc", "--json"],
        "",
    );
    assert_eq!(
        rev_vs_stdin.code,
        Some(Exit::Ok as i32),
        "{}",
        rev_vs_stdin.show()
    );
    assert_eq!(
        (rev_vs_stdin.code, &rev_vs_stdin.out, &rev_vs_stdin.err),
        (rev_vs_file.code, &rev_vs_file.out, &rev_vs_file.err)
    );

    let stdin_vs_rev = diff_pipe(
        &root,
        &[
            "-",
            rev,
            "--stdin-filepath",
            "spec/lang/examples/scoped/with_feistel.rc",
            "--json",
        ],
        &feistel_src,
    );
    let file_vs_rev = diff_pipe(
        &root,
        &["spec/lang/examples/scoped/with_feistel.rc", rev, "--json"],
        "",
    );
    assert_eq!(
        stdin_vs_rev.code,
        Some(Exit::Ok as i32),
        "{}",
        stdin_vs_rev.show()
    );
    assert_eq!(
        (stdin_vs_rev.code, &stdin_vs_rev.out, &stdin_vs_rev.err),
        (file_vs_rev.code, &file_vs_rev.out, &file_vs_rev.err)
    );
}

#[test]
fn diff_stdin_filepath_resolves_virtual_imports_packages_fifos_and_symlinks() {
    let tree = Tree::new(
        "virtual",
        &[
            ("dir/lib.rc", LIB),
            ("dir/base.rc", IMPORTER_BASE),
            (
                "proj/recant.toml",
                "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n[dependencies]\npkg = \"vendor\"\n",
            ),
            ("proj/vendor/helper.rc", PKG_HELPER),
            ("proj/src/base.rc", PKG_IMPORTER),
            ("base.rc", CLEAN_BASE),
            ("contract_base.rc", CONTRACT_2027),
        ],
    );

    let virtual_target = diff_pipe(
        tree.path(),
        &[
            "dir/base.rc",
            "-",
            "--stdin-filepath",
            "dir/virtual.rc",
            "--set",
            "p.a=4",
            "--json",
        ],
        IMPORTER_TARGET,
    );
    assert!(
        virtual_target
            .ok()
            .contains("\"base\":\"dir/base.rc\",\"target\":\"dir/virtual.rc\""),
        "{}",
        virtual_target.out
    );
    assert!(!tree.path().join("dir/virtual.rc").exists());

    let virtual_base = diff_pipe(
        tree.path(),
        &[
            "-",
            "dir/base.rc",
            "--stdin-filepath",
            "dir/virtual.rc",
            "--json",
        ],
        IMPORTER_TARGET,
    );
    assert!(
        virtual_base
            .ok()
            .contains("\"base\":\"dir/virtual.rc\",\"target\":\"dir/base.rc\""),
        "{}",
        virtual_base.out
    );

    let pkg_res = diff_pipe(
        tree.path(),
        &[
            "proj/src/base.rc",
            "-",
            "--stdin-filepath",
            "proj/src/virtual.rc",
            "--json",
        ],
        PKG_IMPORTER,
    );
    assert!(
        pkg_res.ok().contains("\"target\":\"proj/src/virtual.rc\""),
        "{}",
        pkg_res.out
    );
    assert!(!tree.path().join("proj/src/virtual.rc").exists());

    let empty_tools = no_tools();
    let prove_no_z3 = diff_bytes_env(
        tree.path(),
        &[
            "contract_base.rc",
            "-",
            "--stdin-filepath",
            "virtual_contract.rc",
            "--prove",
        ],
        CONTRACT_2027.as_bytes(),
        &[("RECANT_TOOLS", empty_tools.as_path())],
    );
    prove_no_z3.says(Exit::Diagnostics, "recant: --prove: no Z3");

    let zero_burn_before_prove = diff_bytes_env(
        tree.path(),
        &[
            "contract_base.rc",
            "-",
            "--stdin-filepath",
            "virtual_burn.rc",
            "--zero-burn",
            "--prove",
        ],
        CONTRACT_BURN_2027.as_bytes(),
        &[("RECANT_TOOLS", empty_tools.as_path())],
    );
    zero_burn_before_prove.says(
        Exit::Diagnostics,
        "recant: error: --zero-burn failed: virtual_burn.rc contains 1 burn/unburn instruction(s)",
    );

    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;

        let fifo_path = tree.path().join("dir/unopened_fifo.rc");
        let status = Command::new("mkfifo")
            .arg(&fifo_path)
            .status()
            .expect("create fifo");
        assert!(status.success(), "mkfifo failed");
        let fifo_res = diff_pipe(
            tree.path(),
            &[
                "dir/base.rc",
                "-",
                "--stdin-filepath",
                "dir/unopened_fifo.rc",
                "--json",
            ],
            IMPORTER_TARGET,
        );
        assert!(
            fifo_res
                .ok()
                .contains("\"target\":\"dir/unopened_fifo.rc\""),
            "{}",
            fifo_res.out
        );

        let sym_tree = Tree::new(
            "symlink",
            &[
                ("base.rc", IMPORTER_BASE),
                ("lib.rc", LIB),
                (
                    "sub/lib.rc",
                    "edition \"2027\"\nconst K: u32 = 99\nstruct Pair { a: u32, b: u32 }\n",
                ),
                ("sub/shadow.rc", BROKEN_2027),
            ],
        );
        symlink("sub/shadow.rc", sym_tree.path().join("-")).expect("create - symlink");
        let bare = diff_pipe(
            sym_tree.path(),
            &["base.rc", "-", "--json"],
            IMPORTER_TARGET,
        );
        assert!(bare.ok().contains("\"target\":\"-\""), "{}", bare.out);

        fs::remove_file(sym_tree.path().join("-")).expect("remove - symlink");
        symlink("lib.rc", sym_tree.path().join("-")).expect("create - -> lib.rc symlink");
        let no_cycle = diff_pipe(
            sym_tree.path(),
            &["base.rc", "-", "--json"],
            IMPORTER_TARGET,
        );
        assert!(
            no_cycle.ok().contains("\"target\":\"-\""),
            "{}",
            no_cycle.out
        );

        #[cfg(target_os = "linux")]
        {
            let race_tree = Tree::new(
                "manifest-reuse",
                &[
                    (
                        "proj/recant.toml",
                        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2027\"\n[dependencies]\npkg = \"vendor\"\n",
                    ),
                    ("proj/vendor/helper.rc", PKG_HELPER),
                ],
            );
            let res = run_manifest_overwrite_case(
                race_tree.path(),
                "outside_base.fifo",
                "proj/src/virtual.rc",
                "proj/recant.toml",
                PKG_IMPORTER,
            );
            assert!(
                res.ok().contains("\"target\":\"proj/src/virtual.rc\""),
                "{}",
                res.show()
            );

            let nested_tree = Tree::new(
                "manifest-nested",
                &[
                    (
                        "proj/recant.toml",
                        "[package]\nname = \"outer\"\nversion = \"0.1.0\"\nedition = \"2027\"\n[dependencies]\nsub = \"nested\"\n",
                    ),
                    ("proj/outer.rc", PKG_HELPER),
                    (
                        "proj/nested/recant.toml",
                        "[package]\nname = \"inner\"\nversion = \"0.1.0\"\nedition = \"2027\"\n",
                    ),
                    (
                        "proj/nested/entry.rc",
                        "edition \"2027\"\nimport \"../outer.rc\" as O\nconst INNER_STEP: u32 = O::STEP\n",
                    ),
                ],
            );
            let nested_src = "\
edition \"2027\"
import \"sub/entry.rc\" as S
x: u32
fn main() {
  x += S::INNER_STEP
}
";
            let nested_res = run_manifest_overwrite_case(
                nested_tree.path(),
                "nested_base.fifo",
                "proj/src/virtual.rc",
                "proj/recant.toml",
                nested_src,
            );
            assert!(
                nested_res
                    .ok()
                    .contains("\"target\":\"proj/src/virtual.rc\""),
                "{}",
                nested_res.show()
            );

            let alias_tree = Tree::new(
                "manifest-alias",
                &[
                    (
                        "proj/recant.toml",
                        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2027\"\n[dependencies]\npkg = \"vendor\"\n",
                    ),
                    ("proj/vendor/helper.rc", PKG_HELPER),
                ],
            );
            symlink("proj", alias_tree.path().join("alias")).expect("create alias symlink");
            let alias_res = run_manifest_overwrite_case(
                alias_tree.path(),
                "alias_base.fifo",
                "alias/new/virtual.rc",
                "proj/recant.toml",
                PKG_IMPORTER,
            );
            assert!(
                alias_res
                    .ok()
                    .contains("\"target\":\"alias/new/virtual.rc\""),
                "{}",
                alias_res.show()
            );
        }
    }
}

#[test]
fn diff_literal_dash_reads_file_and_errors_precede_stdin() {
    let tree = Tree::new(
        "errors",
        &[
            ("-", CLEAN_BASE),
            ("base.rc", CLEAN_BASE),
            ("two_var.rc", TWO_VAR_BASE),
            ("target.rc", CLEAN_TARGET),
            ("broken_proj/recant.toml", "[package\n"),
        ],
    );

    let lit_both = diff_pipe(tree.path(), &["--json", "--", "-", "-"], BROKEN_2027);
    assert!(
        lit_both.ok().contains("\"base\":\"-\",\"target\":\"-\""),
        "{}",
        lit_both.out
    );

    let lit_base = diff_pipe(
        tree.path(),
        &["--json", "--", "-", "target.rc"],
        BROKEN_2027,
    );
    assert!(
        lit_base
            .ok()
            .contains("\"base\":\"-\",\"target\":\"target.rc\""),
        "{}",
        lit_base.out
    );

    let stdin_vs_lit = diff_pipe(tree.path(), &["--json", "-", "--", "-"], CLEAN_TARGET);
    let expected = diff_pipe(tree.path(), &["--json", "target.rc", "base.rc"], "");
    assert_eq!(
        stdin_vs_lit
            .ok()
            .replace("\"base\":\"-\",\"target\":\"-\"", ""),
        expected
            .ok()
            .replace("\"base\":\"target.rc\",\"target\":\"base.rc\"", "")
    );

    let cases: &[(&[&str], Exit, &str)] = &[
        (
            &["-", "-"],
            Exit::Usage,
            "recant: stdin `-` cannot be given for both BASE and TARGET",
        ),
        (
            &["base.rc", "target.rc", "--stdin-filepath", "v.rc"],
            Exit::Usage,
            "recant: --stdin-filepath requires stdin `-`",
        ),
        (
            &["--stdin-filepath", "v.rc", "--", "-", "target.rc"],
            Exit::Usage,
            "recant: --stdin-filepath requires stdin `-`",
        ),
        (
            &["base.rc", "-", "--stdin-filepath"],
            Exit::Usage,
            "recant: --stdin-filepath needs a non-empty PATH",
        ),
        (
            &["base.rc", "-", "--stdin-filepath", ""],
            Exit::Usage,
            "recant: --stdin-filepath needs a non-empty PATH",
        ),
        (
            &["base.rc", "-", "--stdin-filepath", "--json"],
            Exit::Usage,
            "recant: --stdin-filepath needs a non-empty PATH",
        ),
        (
            &["base.rc", "-", "--stdin-filepath", "--opt"],
            Exit::Usage,
            "recant: --stdin-filepath needs a non-empty PATH",
        ),
        (
            &["base.rc", "-", "--stdin-filepath", "--typo"],
            Exit::Usage,
            "recant: --stdin-filepath needs a non-empty PATH",
        ),
        (
            &["base.rc", "-", "--stdin-filepath", "-x"],
            Exit::Usage,
            "recant: --stdin-filepath needs a non-empty PATH",
        ),
        (
            &["base.rc", "-", "--stdin-filepath", "-"],
            Exit::Usage,
            "recant: --stdin-filepath needs a non-empty PATH",
        ),
        (
            &["base.rc", "-", "--stdin-filepath", "--"],
            Exit::Usage,
            "recant: --stdin-filepath needs a non-empty PATH",
        ),
        (
            &[
                "base.rc",
                "-",
                "--stdin-filepath",
                "a.rc",
                "--stdin-filepath",
                "b.rc",
            ],
            Exit::Usage,
            "recant: `--stdin-filepath` is given twice",
        ),
        (
            &["base.rc", "-", "--set", "x[=1"],
            Exit::Usage,
            "recant: --set `x[`: malformed index in `x[`",
        ),
        (
            &["base.rc", "-", "--set", "a[x]=1"],
            Exit::Usage,
            "recant: --set `a[x]`: index `x` is not a non-negative integer",
        ),
        (
            &["base.rc", "-", "--set", "p..x=1"],
            Exit::Usage,
            "recant: --set `p..x`: malformed path segment ``",
        ),
        (
            &["base.rc", "-", "--set", "x=1", "--store", "0"],
            Exit::Usage,
            "recant: --set cannot be combined with --store",
        ),
        (
            &["base.rc", "-", "--json", "--markdown"],
            Exit::Usage,
            "recant: choose --json or --markdown",
        ),
        (
            &["base.rc", "-", "--max-regression-pct", "5"],
            Exit::Usage,
            "recant: --max-regression-pct requires --fail-on-regression",
        ),
        (
            &["base.rc", "-", "--params", "missing.params"],
            Exit::Io,
            "recant: missing.params: ",
        ),
        (&["missing.rc", "-"], Exit::Io, "recant: missing.rc: "),
        (&["-", "missing.rc"], Exit::Io, "recant: missing.rc: "),
        (
            &["0000000000000000000000000000000000000000:a.rc", "-"],
            Exit::Io,
            "recant: ",
        ),
        (
            &["-", "0000000000000000000000000000000000000000:a.rc"],
            Exit::Io,
            "recant: ",
        ),
    ];

    for (args, exit, want) in cases {
        diff_unread_stdin(&tree, args).says(*exit, want);
        let bin = diff_bytes_env(tree.path(), args, INVALID_UTF8, &[]);
        bin.says(*exit, want);
        assert!(!bin.err.starts_with("recant: stdin:"), "{}", bin.show());
    }

    let manifest_args = ["base.rc", "-", "--stdin-filepath", "broken_proj/src/a.rc"];
    let open_m = diff_unread_stdin(&tree, &manifest_args);
    open_m.says(Exit::Diagnostics, "recant: ");
    assert!(open_m.err.contains("recant.toml"), "{}", open_m.show());
    let bin_m = diff_bytes_env(tree.path(), &manifest_args, INVALID_UTF8, &[]);
    bin_m.says(Exit::Diagnostics, "recant: ");
    assert!(bin_m.err.contains("recant.toml"), "{}", bin_m.show());

    diff_bytes_env(tree.path(), &["base.rc", "-"], INVALID_UTF8, &[])
        .says(Exit::Io, "recant: stdin:");
    diff_bytes_env(
        tree.path(),
        &["base.rc", "-", "--stdin-filepath", "buffer.rc"],
        INVALID_UTF8,
        &[],
    )
    .says(Exit::Io, "recant: buffer.rc (stdin):");
    diff_bytes_env(
        tree.path(),
        &["-", "target.rc", "--stdin-filepath", "left.rc"],
        INVALID_UTF8,
        &[],
    )
    .says(Exit::Io, "recant: left.rc (stdin):");

    let file_tree = Tree::new(
        "file-zero-burn-params",
        &[
            ("clean.rc", CLEAN_BASE),
            ("burn.rc", BURN_2027),
            ("malformed.params", "not a valid params file\n"),
        ],
    );
    for params_arg in ["missing.params", "malformed.params"] {
        diff_pipe(
            file_tree.path(),
            &["clean.rc", "burn.rc", "--zero-burn", "--params", params_arg],
            "",
        )
        .says(
            Exit::Diagnostics,
            "recant: error: --zero-burn failed: burn.rc contains 1 burn/unburn instruction(s)",
        );
    }
    #[cfg(unix)]
    {
        let fifo_params = file_tree.path().join("unopened.params");
        let status = Command::new("mkfifo")
            .arg(&fifo_params)
            .status()
            .expect("create params fifo");
        assert!(status.success(), "mkfifo failed");
        diff_bounded(
            file_tree.path(),
            &[
                "clean.rc",
                "burn.rc",
                "--zero-burn",
                "--params",
                "unopened.params",
            ],
        )
        .says(
            Exit::Diagnostics,
            "recant: error: --zero-burn failed: burn.rc contains 1 burn/unburn instruction(s)",
        );
    }
}

#[test]
fn diff_reports_single_pass_host_layout_diagnostics_without_reparse() {
    const EDGE: &str = "\
edition \"2027\"
struct Pair { v: u32 }
x: u32
fn f<const N: u32>() {
  local a: [Pair; N] {} delocal a
}
fn main() { x += 5 }
";
    const EDGE_NAMED_RUN: &str = "\
// run: { x = 1 } -> { x = 6 }
edition \"2027\"
struct Pair { v: u32 }
x: u32
fn f<const N: u32>() {
  local a: [Pair; N] {} delocal a
}
fn main() { x += 5 }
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
            ("edge_named.rc", EDGE_NAMED_RUN),
            ("lib.rc", LIB),
            ("edge_imp.rc", EDGE_IMP),
        ],
    );

    let plain_file = diff_pipe(tree.path(), &["edge.rc", "edge.rc", "--json"], "");
    let plain_stdin = diff_pipe(
        tree.path(),
        &["edge.rc", "-", "--stdin-filepath", "edge.rc", "--json"],
        EDGE,
    );
    assert_eq!(plain_stdin.ok(), plain_file.ok());

    for (file, src, flags, prefix) in [
        ("edge.rc", EDGE, &["--set", "x=2"][..], "edge.rc:"),
        (
            "edge_named.rc",
            EDGE_NAMED_RUN,
            &[][..],
            "recant: edge_named.rc: ",
        ),
        (
            "edge_imp.rc",
            EDGE_IMP,
            &["--set", "x=2"][..],
            "edge_imp.rc:",
        ),
    ] {
        let file_args = [&[file, file][..], flags].concat();
        let stdin_args = [&[file, "-", "--stdin-filepath", file][..], flags].concat();
        let from_file = diff_pipe(tree.path(), &file_args, "");
        let from_stdin = diff_pipe(tree.path(), &stdin_args, src);
        from_file.says(Exit::Diagnostics, prefix);
        from_stdin.says(Exit::Diagnostics, prefix);
        assert!(from_file.err.contains("R-WF-017"), "{}", from_file.show());
        assert!(!from_file.err.contains("$0::"), "{}", from_file.show());
        assert_eq!(
            (from_stdin.code, &from_stdin.out, &from_stdin.err),
            (from_file.code, &from_file.out, &from_file.err),
            "layout diag parity file={file} flags={flags:?}"
        );
    }
}

#[test]
fn diff_help_man_and_completions_list_stdin() {
    let tree = Tree::new("help", &[]);
    let help = recant_in(tree.path(), &["--help"]);
    assert_eq!(help.code, Exit::Ok, "{help:?}");
    for want in [
        "                          [--fail-on-regression [--max-regression-pct PCT]] [--zero-burn]\n                          [--stdin-filepath PATH] (BASE or TARGET may be -)\n",
        "- reads BASE or TARGET (at most one) from stdin, after -- it is a file named -;\n             --stdin-filepath PATH names stdin in diagnostics, refusals, reports and JSON\n             and resolves its imports and project from PATH's directory",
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
        "Passing - for BASE or TARGET (at most one) compares one source from\nstandard input; after -- it is a file named -.\n.BI --stdin-filepath \" PATH\"\nnames that side in diagnostics, refusals, reports and JSON and resolves\nits imports and its project from the directory of PATH.\n",
        "or in diff, where it names the stdin side and resolves its imports and project",
    ] {
        assert!(text.contains(want), "missing `{want}` in man page");
    }

    let bash = recant_in(tree.path(), &["completions", "bash"]);
    assert_eq!(bash.code, Exit::Ok, "{bash:?}");
    let bash_part = section(&bash.out, "\n    diff)\n", "\n    cost)\n");
    assert!(
        bash_part.contains("--params --stdin-filepath --prove --opt --zero-burn --set"),
        "{bash_part}"
    );
    assert!(
        bash_part.contains("--steps --fail-on-regression --max-regression-pct\""),
        "{bash_part}"
    );

    let zsh = recant_in(tree.path(), &["completions", "zsh"]);
    assert_eq!(zsh.code, Exit::Ok, "{zsh:?}");
    let zsh_part = section(&zsh.out, "\n        diff)\n", "\n        cost)\n");
    assert!(zsh_part.contains("'--stdin-filepath["), "{zsh_part}");
    assert!(
        zsh_part.contains(
            "or in diff, where it names the stdin side and resolves its imports and project"
        ),
        "{zsh_part}"
    );

    let fish = recant_in(tree.path(), &["completions", "fish"]);
    assert_eq!(fish.code, Exit::Ok, "{fish:?}");
    assert!(
        fish.out
            .contains("-n '__fish_seen_subcommand_from diff' -l stdin-filepath -r -d "),
        "{}",
        fish.out
    );
}

#[test]
fn diff_stdin_same_path_keeps_stdin_and_on_disk_sources_distinct() {
    let tree = Tree::new(
        "diff-stdin-same-path",
        &[
            ("a.rc", CLEAN_BASE),
            ("b.rc", CLEAN_TARGET),
            ("helper.rc", LIB),
            (
                "base_good.rc",
                "edition \"2027\"\nimport \"helper.rc\" as L\nx: u32\nfn main() {\n  x += L::K\n}\n",
            ),
            (
                "target_missing_dir.rc",
                "edition \"2027\"\nimport \"./missing/../helper.rc\" as L\nx: u32\nfn main() {\n  x += L::K\n}\n",
            ),
            (
                "target_trailing_dot.rc",
                "edition \"2027\"\nimport \"helper.rc/.\" as L\nx: u32\nfn main() {\n  x += L::K\n}\n",
            ),
        ],
    );
    let expected_fwd = diff_pipe(tree.path(), &["--json", "a.rc", "b.rc"], "");
    assert_eq!(expected_fwd.code, Some(Exit::Ok as i32));
    let expected_rev = diff_pipe(tree.path(), &["--json", "b.rc", "a.rc"], "");
    assert_eq!(expected_rev.code, Some(Exit::Ok as i32));
    let same_file = diff_pipe(tree.path(), &["--json", "a.rc", "a.rc"], "");
    assert_eq!(
        same_file.code,
        Some(Exit::Ok as i32),
        "{}",
        same_file.show()
    );

    let stdin_as_target = diff_pipe(
        tree.path(),
        &["--json", "a.rc", "-", "--stdin-filepath", "a.rc"],
        CLEAN_TARGET,
    );
    assert_eq!(
        stdin_as_target.code,
        Some(Exit::Ok as i32),
        "{}",
        stdin_as_target.show()
    );
    assert_eq!(
        stdin_as_target.out,
        expected_fwd.out.replace(
            "\"base\":\"a.rc\",\"target\":\"b.rc\"",
            "\"base\":\"a.rc\",\"target\":\"a.rc\""
        ),
        "stdin as target must match a.rc vs b.rc"
    );
    assert_ne!(stdin_as_target.out, same_file.out);

    let stdin_as_base = diff_pipe(
        tree.path(),
        &["--json", "-", "a.rc", "--stdin-filepath", "a.rc"],
        CLEAN_TARGET,
    );
    assert_eq!(
        stdin_as_base.code,
        Some(Exit::Ok as i32),
        "{}",
        stdin_as_base.show()
    );
    assert_eq!(
        stdin_as_base.out,
        expected_rev.out.replace(
            "\"base\":\"b.rc\",\"target\":\"a.rc\"",
            "\"base\":\"a.rc\",\"target\":\"a.rc\""
        ),
        "stdin as base must match b.rc vs a.rc"
    );
    assert_ne!(stdin_as_base.out, same_file.out);

    diff_pipe(tree.path(), &["--json", "a.rc", "missing/../a.rc"], "")
        .says(Exit::Io, "recant: missing/../a.rc:");
    diff_pipe(tree.path(), &["--json", "a.rc", "a.rc/"], "").says(Exit::Io, "recant: a.rc/:");
    let bad_dir = diff_pipe(
        tree.path(),
        &["--json", "base_good.rc", "target_missing_dir.rc"],
        "",
    );
    bad_dir.says(Exit::Diagnostics, "target_missing_dir.rc:");
    assert!(bad_dir.err.contains("R-WF-025"), "{}", bad_dir.show());
    let bad_dot = diff_pipe(
        tree.path(),
        &["--json", "base_good.rc", "target_trailing_dot.rc"],
        "",
    );
    bad_dot.says(Exit::Diagnostics, "target_trailing_dot.rc:");
    assert!(bad_dot.err.contains("R-WF-025"), "{}", bad_dot.show());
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
    use std::sync::mpsc;

    let path = fifo.to_path_buf();
    let payload = data.to_vec();
    let (tx, rx) = mpsc::channel();
    let handle = std::thread::spawn(recant_meter::carry(move || {
        let res = (|| -> io::Result<()> {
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
fn wait_output_bounded(mut child: std::process::Child) -> Result<std::process::Output, String> {
    use std::io::Read;

    let stdout_pipe = child.stdout.take().expect("piped stdout");
    let stderr_pipe = child.stderr.take().expect("piped stderr");
    let out_reader = std::thread::spawn(recant_meter::carry(move || {
        let mut buf = Vec::new();
        let mut pipe = stdout_pipe;
        let _ = pipe.read_to_end(&mut buf);
        buf
    }));
    let err_reader = std::thread::spawn(recant_meter::carry(move || {
        let mut buf = Vec::new();
        let mut pipe = stderr_pipe;
        let _ = pipe.read_to_end(&mut buf);
        buf
    }));
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let stdout = out_reader.join().unwrap_or_default();
                let stderr = err_reader.join().unwrap_or_default();
                return Ok(std::process::Output {
                    status,
                    stdout,
                    stderr,
                });
            }
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(10));
            }
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = out_reader.join();
                let _ = err_reader.join();
                return Err("timed out waiting for child process".into());
            }
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = out_reader.join();
                let _ = err_reader.join();
                return Err(format!("wait failed: {e}"));
            }
        }
    }
}

#[cfg(unix)]
#[test]
fn diff_fifo_probes_open_manifest_and_shared_imports_once() {
    let manifest = "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2027\"\n\n[dependencies]\npkg = { path = \"vendor\" }\n";
    let leaf = "edition \"2027\"\nconst fn step() -> u32 { 1 }\n";
    let lib = "edition \"2027\"\nimport \"leaf.rc\" as leaf\nstruct Boxed { v: u32 }\nconst STEP: u32 = leaf::step()\n";
    let base_src = "// run: { b.v = 4 } -> { b.v = 5 }\nedition \"2027\"\nimport \"pkg/lib.rc\" as pkg\nb: pkg::Boxed\nfn main() {\n  b.v += pkg::STEP\n}\n";
    let target_src = "// run: { b.v = 4 } -> { b.v = 6 }\nedition \"2027\"\nimport \"pkg/lib.rc\" as pkg\nb: pkg::Boxed\nfn main() {\n  b.v += pkg::STEP\n  b.v += pkg::STEP\n}\n";

    for (tag, args, stdin_payload) in [
        (
            "diff-fifo-files",
            vec!["diff", "--json", "a.rc", "b.rc"],
            None,
        ),
        (
            "diff-fifo-base-stdin",
            vec!["diff", "--json", "-", "b.rc", "--stdin-filepath", "a.rc"],
            Some(base_src),
        ),
        (
            "diff-fifo-target-stdin",
            vec!["diff", "--json", "a.rc", "-", "--stdin-filepath", "b.rc"],
            Some(target_src),
        ),
    ] {
        let tree = Tree::new(tag, &[("a.rc", base_src), ("b.rc", target_src)]);
        fs::create_dir_all(tree.path().join("vendor")).expect("vendor dir");
        let m_fifo = tree.path().join("recant.toml");
        mkfifo(&m_fifo);
        let lib_fifo = tree.path().join("vendor/lib.rc");
        mkfifo(&lib_fifo);
        let leaf_fifo = tree.path().join("vendor/leaf.rc");
        mkfifo(&leaf_fifo);

        let mut cmd = Command::new(env!("CARGO_BIN_EXE_recant"));
        cmd.args(&args)
            .current_dir(tree.path())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if stdin_payload.is_some() {
            cmd.stdin(Stdio::piped());
        } else {
            cmd.stdin(Stdio::null());
        }
        let mut child = cmd.spawn().expect("spawn recant diff");

        write_fifo_bounded(&m_fifo, manifest.as_bytes(), &mut child)
            .expect("feed manifest FIFO once");
        fs::remove_file(&m_fifo).expect("remove manifest FIFO");
        fs::write(&m_fifo, "[broken]\n").expect("replace manifest with malformed file");

        if let Some(payload) = stdin_payload {
            let mut stdin = child.stdin.take().expect("piped stdin");
            stdin
                .write_all(payload.as_bytes())
                .expect("write diff stdin");
        }

        write_fifo_bounded(&lib_fifo, lib.as_bytes(), &mut child).expect("feed lib FIFO once");
        fs::remove_file(&lib_fifo).expect("remove lib FIFO");
        fs::write(&lib_fifo, "broken syntax").expect("replace lib with invalid syntax");

        write_fifo_bounded(&leaf_fifo, leaf.as_bytes(), &mut child).expect("feed leaf FIFO once");

        let out = wait_output_bounded(child).expect("wait recant diff");
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(
            out.status.code(),
            Some(Exit::Ok as i32),
            "{tag}: stdout={stdout}\nstderr={stderr}"
        );
        assert_eq!(stderr, "", "{tag}: stderr={stderr}");
        assert!(stdout.contains("\"base\""), "{tag}: stdout={stdout}");
    }

    let alias_tree = Tree::new("diff-fifo-same-file-alias", &[]);
    let a_fifo = alias_tree.path().join("a.rc");
    mkfifo(&a_fifo);
    let mut alias_child = Command::new(env!("CARGO_BIN_EXE_recant"))
        .args(["diff", "--json", "a.rc", "./a.rc"])
        .current_dir(alias_tree.path())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn recant diff alias");
    write_fifo_bounded(&a_fifo, CLEAN_BASE.as_bytes(), &mut alias_child)
        .expect("feed same-file FIFO once");
    let alias_out = wait_output_bounded(alias_child).expect("wait recant diff alias");
    let alias_stdout = String::from_utf8_lossy(&alias_out.stdout);
    let alias_stderr = String::from_utf8_lossy(&alias_out.stderr);
    assert_eq!(
        alias_out.status.code(),
        Some(Exit::Ok as i32),
        "alias: stdout={alias_stdout}\nstderr={alias_stderr}"
    );
    assert_eq!(alias_stderr, "", "alias: stderr={alias_stderr}");
    assert!(
        alias_stdout.contains("\"base\":\"a.rc\",\"target\":\"./a.rc\""),
        "alias: stdout={alias_stdout}"
    );

    let retarget_tree = Tree::new(
        "diff-fifo-symlink-retarget",
        &[
            (
                "a.rc",
                "edition \"2027\"\nimport \"link.rc\" as lib\nx: u32\nfn main() {\n  x += lib::STEP\n}\n",
            ),
            (
                "b.rc",
                "edition \"2027\"\nimport \"vendor/other.rc\" as other\nx: u32\nfn main() {\n  x += other::OTHER\n}\n",
            ),
            (
                "vendor/other.rc",
                "edition \"2027\"\nconst OTHER: u32 = 2\n",
            ),
        ],
    );
    let r_lib_fifo = retarget_tree.path().join("vendor/lib.rc");
    mkfifo(&r_lib_fifo);
    let r_leaf_fifo = retarget_tree.path().join("vendor/leaf.rc");
    mkfifo(&r_leaf_fifo);
    let r_link = retarget_tree.path().join("link.rc");
    std::os::unix::fs::symlink("vendor/lib.rc", &r_link).expect("symlink link.rc -> vendor/lib.rc");
    let r_lib_src =
        "edition \"2027\"\nimport \"vendor/leaf.rc\" as leaf\nconst STEP: u32 = leaf::step()\n";
    let mut r_child = Command::new(env!("CARGO_BIN_EXE_recant"))
        .args(["diff", "--json", "a.rc", "b.rc"])
        .current_dir(retarget_tree.path())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn recant diff retarget");
    write_fifo_bounded(&r_lib_fifo, r_lib_src.as_bytes(), &mut r_child)
        .expect("feed retarget lib FIFO once");
    fs::remove_file(&r_link).expect("remove link.rc");
    std::os::unix::fs::symlink("vendor/other.rc", &r_link)
        .expect("retarget link.rc -> vendor/other.rc");
    write_fifo_bounded(&r_leaf_fifo, leaf.as_bytes(), &mut r_child)
        .expect("feed retarget leaf FIFO once");
    let r_out = wait_output_bounded(r_child).expect("wait recant diff retarget");
    let r_stdout = String::from_utf8_lossy(&r_out.stdout);
    let r_stderr = String::from_utf8_lossy(&r_out.stderr);
    assert_eq!(
        r_out.status.code(),
        Some(Exit::Ok as i32),
        "retarget: stdout={r_stdout}\nstderr={r_stderr}"
    );
    assert_eq!(r_stderr, "", "retarget: stderr={r_stderr}");
    assert!(
        r_stdout.contains("\"base\":\"a.rc\",\"target\":\"b.rc\""),
        "retarget: stdout={r_stdout}"
    );

    let abs_swap_tree = Tree::new(
        "diff-fifo-abs-symlink-swap",
        &[
            (
                "a.rc",
                "edition \"2027\"\nimport \"shared.rc\" as shared\nx: u32\nfn main() {\n  x += shared::OLD\n}\n",
            ),
            (
                "b.rc",
                "edition \"2027\"\nimport \"shared.rc\" as shared\nx: u32\nfn main() {\n  x += shared::NEW\n}\n",
            ),
            (
                "shared.rc",
                "edition \"2027\"\nimport \"gate1.rc\" as g1\nimport \"gate2.rc\" as g2\nconst OLD: u32 = g1::A + g2::B\n",
            ),
            ("new.rc", "edition \"2027\"\nconst NEW: u32 = 7\n"),
        ],
    );
    let gate1_fifo = abs_swap_tree.path().join("gate1.rc");
    mkfifo(&gate1_fifo);
    let gate2_fifo = abs_swap_tree.path().join("gate2.rc");
    mkfifo(&gate2_fifo);
    let abs_a = abs_swap_tree.path().join("a.rc");
    let abs_b = abs_swap_tree.path().join("b.rc");
    let abs_shared = abs_swap_tree.path().join("shared.rc");
    let abs_new = abs_swap_tree.path().join("new.rc");
    let mut abs_child = Command::new(env!("CARGO_BIN_EXE_recant"))
        .args([
            "diff",
            "--json",
            abs_a.to_str().expect("utf8 a"),
            abs_b.to_str().expect("utf8 b"),
        ])
        .current_dir(abs_swap_tree.path())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn recant diff abs swap");
    write_fifo_bounded(
        &gate1_fifo,
        b"edition \"2027\"\nconst A: u32 = 1\n",
        &mut abs_child,
    )
    .expect("feed gate1 FIFO");
    fs::remove_file(&abs_shared).expect("remove shared.rc");
    std::os::unix::fs::symlink(&abs_new, &abs_shared).expect("replace shared.rc with symlink");
    write_fifo_bounded(
        &gate2_fifo,
        b"edition \"2027\"\nconst B: u32 = 2\n",
        &mut abs_child,
    )
    .expect("feed gate2 FIFO");
    let abs_out = wait_output_bounded(abs_child).expect("wait recant diff abs swap");
    let abs_stdout = String::from_utf8_lossy(&abs_out.stdout);
    let abs_stderr = String::from_utf8_lossy(&abs_out.stderr);
    assert_eq!(
        abs_out.status.code(),
        Some(Exit::Ok as i32),
        "abs swap: stdout={abs_stdout}\nstderr={abs_stderr}"
    );
    assert_eq!(abs_stderr, "", "abs swap: stderr={abs_stderr}");
    assert!(
        abs_stdout.contains("\"base\""),
        "abs swap: stdout={abs_stdout}"
    );

    use std::os::unix::fs::PermissionsExt;

    struct RestoreMode(PathBuf);
    impl Drop for RestoreMode {
        fn drop(&mut self) {
            let _ = fs::set_permissions(&self.0, fs::Permissions::from_mode(0o755));
        }
    }

    let perm_tree = Tree::new(
        "diff-perm-guard",
        &[
            (
                "vendor/helper.rc",
                "edition \"2027\"\nconst STEP: u32 = 2\n",
            ),
            (
                "a.rc",
                "edition \"2027\"\nimport \"vendor/helper.rc\" as H\nx: u32\nfn main() { x += H::STEP }\n",
            ),
            (
                "b_locked.rc",
                "edition \"2027\"\nimport \"./locked/../vendor/helper.rc\" as H\nx: u32\nfn main() { x += H::STEP }\n",
            ),
        ],
    );
    let locked = perm_tree.path().join("locked");
    fs::create_dir_all(&locked).expect("locked dir");
    let _restore = RestoreMode(locked.clone());
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).expect("chmod 000");

    if fs::read_to_string(perm_tree.path().join("locked/../vendor/helper.rc"))
        .is_err_and(|e| e.kind() == io::ErrorKind::PermissionDenied)
    {
        let cached_import = diff_pipe(perm_tree.path(), &["--json", "a.rc", "b_locked.rc"], "");
        assert_eq!(
            cached_import.code,
            Some(Exit::Diagnostics as i32),
            "diff cached import bypassed mode 000: {}",
            cached_import.show()
        );
        assert!(
            cached_import.err.contains("R-WF-025"),
            "diff cached import: {}",
            cached_import.show()
        );

        let direct_target = diff_pipe(
            perm_tree.path(),
            &["--json", "a.rc", "./locked/../a.rc"],
            "",
        );
        assert_eq!(
            direct_target.code,
            Some(Exit::Io as i32),
            "diff direct target bypassed mode 000: {}",
            direct_target.show()
        );
    }

    for alias_name in ["alias\\", "alias\\."] {
        let bs_tree = Tree::new("diff-unix-backslash-alias", &[]);
        let src_fifo = bs_tree.path().join("a.rc");
        let replacement = bs_tree.path().join("replacement.rc");
        fs::write(&replacement, "broken syntax").expect("write broken replacement");
        mkfifo(&src_fifo);
        std::os::unix::fs::symlink("a.rc", bs_tree.path().join(alias_name))
            .expect("create backslash symlink");
        let mut bs_child = Command::new(env!("CARGO_BIN_EXE_recant"))
            .args(["diff", "--json", "a.rc", alias_name])
            .current_dir(bs_tree.path())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn recant diff backslash alias");
        {
            use std::sync::mpsc;

            let fifo_path = src_fifo.clone();
            let repl_path = replacement.clone();
            let (tx, rx) = mpsc::channel();
            let handle = std::thread::spawn(recant_meter::carry(move || {
                let res = (|| -> io::Result<()> {
                    let mut file = fs::OpenOptions::new().write(true).open(&fifo_path)?;
                    file.write_all(b"edition \"2027\"\nx: u32\nfn main() { x += 1 }\n")?;
                    file.flush()?;
                    fs::rename(&repl_path, &fifo_path)?;
                    drop(file);
                    Ok(())
                })();
                let _ = tx.send(res.map_err(|e| e.to_string()));
            }));
            match rx.recv_timeout(Duration::from_secs(5)) {
                Ok(res) => {
                    let _ = handle.join();
                    res.expect("feed and atomically replace a.rc FIFO");
                }
                Err(_) => {
                    let _ = bs_child.kill();
                    let _ = bs_child.wait();
                    let _drain = fs::OpenOptions::new()
                        .read(true)
                        .write(true)
                        .open(&src_fifo);
                    let _ = handle.join();
                    panic!("timed out feeding a.rc FIFO for {alias_name:?}");
                }
            }
        }
        let bs_out = wait_output_bounded(bs_child).expect("wait recant diff backslash alias");
        let bs_stdout = String::from_utf8_lossy(&bs_out.stdout);
        let bs_stderr = String::from_utf8_lossy(&bs_out.stderr);
        assert_eq!(
            bs_out.status.code(),
            Some(Exit::Ok as i32),
            "backslash alias {alias_name:?} reopened source: stdout={bs_stdout}\nstderr={bs_stderr}"
        );
        assert_eq!(
            bs_stderr, "",
            "backslash alias {alias_name:?}: stderr={bs_stderr}"
        );
    }
}
