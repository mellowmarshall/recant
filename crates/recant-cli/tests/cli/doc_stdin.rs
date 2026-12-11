#![doc = "`recant doc` stdin (`-`) and `--stdin-filepath PATH` (#1865):"]
#![doc = "documents, checks, and doc-tests one module from standard input (alone or with files),"]
#![doc = "resolves imports, links, and project defaults from PATH, and keeps `-- -` literal."]

use crate::support::{examples_dir, recant_in};
use recant_cli::exit::Exit;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const DOC_MOD: &str = "\
//! Sample documented module with [`bump`].
edition \"2027\"
/// Counter state.
x: u32
/// Increment the counter.
///
/// ```recant
/// // run: [1] -> [2]
/// edition \"2027\"
/// x: u32
/// fn main() { x += 1 }
/// ```
fn bump() {
  x += 1
}
/// Entry point calling [`bump`].
fn main() {
  call bump()
}
";

const UNDOCUMENTED_MOD: &str = "\
edition \"2027\"
x: u32
fn main() {
  x += 1
}
";

const BROKEN_LINK_MOD: &str = "\
//! Refers to [`MissingItem`].
edition \"2027\"
/// State.
x: u32
/// Entry.
fn main() {
  x += 1
}
";

const LIB_MOD: &str = "\
//! Shared library definitions.
edition \"2027\"
/// Step increment.
const K: u32 = 2
/// Two-field pair.
struct Pair {
  a: u32,
  b: u32,
}
/// Mode enum.
enum Mode {
  Off,
  On,
}
";

const IMPORTER_MOD: &str = "\
//! Uses [`L::Pair`] and [`L::K`].
edition \"2027\"
import \"lib.rc\" as L
/// Active pair.
p: L::Pair
/// Active mode.
mode: L::Mode
/// Advance the pair using [`L::K`].
///
/// ```recant
/// // run: { p.a = 1, p.b = 2 } -> { p.a = 3, p.b = 2 }
/// edition \"2027\"
/// import \"lib.rc\" as L
/// p: L::Pair
/// fn main() { p.a += L::K }
/// ```
fn main() {
  p.a += L::K
}
";

const LIB_ONLY_MOD: &str = "\
//! Library with no main entry point.
edition \"2027\"
/// Constant offset.
const OFFSET: u32 = 7
/// Add offset to `v`.
fn add_offset(v: u32) {
  v += OFFSET
}
";

const BURN_DOCTEST_MOD: &str = "\
//! Module whose doc-test burns.
edition \"2027\"
/// State.
x: u32
/// Entry.
///
/// ```recant
/// // run: [1] -> [0]
/// edition \"2027\"
/// x: u32
/// fn main() { burn x }
/// ```
fn main() {
  x += 1
}
";

const FAIL_DOCTEST_MOD: &str = "\
//! Module with a failing doc-test.
edition \"2027\"
/// State.
x: u32
/// Entry.
///
/// ```recant
/// // run: [1] -> [99]
/// edition \"2027\"
/// x: u32
/// fn main() { x += 1 }
/// ```
fn main() {
  x += 1
}
";

const BROKEN_MOD: &str = "\
edition \"2027\"
x: u32
fn main() {
  x += y
}
";

const PKG_HELPER: &str = "\
//! Package helper.
edition \"2027\"
/// Package step.
const STEP: u32 = 3
";

const PKG_IMPORTER: &str = "\
//! Uses package dependency.
edition \"2027\"
import \"pkg/helper.rc\" as H
/// State.
x: u32
/// Add [`H::STEP`].
///
/// ```recant
/// // run: [1] -> [4]
/// edition \"2027\"
/// import \"pkg/helper.rc\" as H
/// x: u32
/// fn main() { x += H::STEP }
/// ```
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
            let candidate = base.join(format!("recant-cli-doc-stdin-{pid}-{tag}-{attempt}"));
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
            .expect("poll recant doc")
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
        assert!(Instant::now() < deadline, "recant doc timed out: {context}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn doc_bytes(dir: &Path, args: &[&str], stdin: &[u8]) -> Res {
    let mut child = Command::new(env!("CARGO_BIN_EXE_recant"))
        .current_dir(dir)
        .arg("doc")
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("run recant doc");
    let mut pipe = child.stdin.take().expect("piped stdin");
    let _ = pipe.write_all(stdin);
    drop(pipe);
    let out = child.wait_with_output().expect("wait for recant doc");
    Res {
        code: out.status.code(),
        out: String::from_utf8(out.stdout).expect("utf-8 stdout"),
        err: String::from_utf8(out.stderr).expect("utf-8 stderr"),
    }
}

fn doc_pipe(dir: &Path, args: &[&str], stdin: &str) -> Res {
    doc_bytes(dir, args, stdin.as_bytes())
}

fn doc_unread_stdin(tree: &Tree, args: &[&str]) -> Res {
    let mut child = Reap(Some(
        Command::new(env!("CARGO_BIN_EXE_recant"))
            .current_dir(tree.path())
            .arg("doc")
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("run recant doc with open stdin"),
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

fn collect_tree(root: &Path) -> Vec<(String, String)> {
    fn walk(base: &Path, cur: &Path, out: &mut Vec<(String, String)>) {
        let mut entries: Vec<_> = fs::read_dir(cur)
            .expect("read out dir")
            .map(|e| e.expect("dir entry").path())
            .collect();
        entries.sort();
        for path in entries {
            if path.is_dir() {
                walk(base, &path, out);
            } else {
                let rel = path
                    .strip_prefix(base)
                    .expect("strip prefix")
                    .to_string_lossy()
                    .replace('\\', "/");
                let body = fs::read_to_string(&path).expect("read rendered file");
                out.push((rel, body));
            }
        }
    }
    let mut out = Vec::new();
    walk(root, root, &mut out);
    out
}

#[cfg(target_os = "linux")]
fn run_manifest_overwrite_case(
    dir: &Path,
    fifo_name: &str,
    params_text: &str,
    stdin_filepath: &str,
    manifest_rel: &str,
    extra_flags: &[&str],
    stdin_src: &str,
) -> Res {
    use std::os::unix::fs::OpenOptionsExt;

    let params_fifo = dir.join(fifo_name);
    let status = Command::new("mkfifo")
        .arg(&params_fifo)
        .status()
        .expect("create params fifo");
    assert!(status.success(), "mkfifo failed");
    let mut args = vec![
        "doc",
        "-",
        "--stdin-filepath",
        stdin_filepath,
        "--params",
        fifo_name,
    ];
    args.extend_from_slice(extra_flags);
    let mut child = Reap(Some(
        Command::new(env!("CARGO_BIN_EXE_recant"))
            .current_dir(dir)
            .args(&args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("run recant doc for manifest reuse"),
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
            .open(&params_fifo)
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
        .write_all(params_text.as_bytes())
        .expect("write params fifo");
    drop(fifo_writer);
    stdin_pipe
        .write_all(stdin_src.as_bytes())
        .expect("write stdin");
    drop(stdin_pipe);
    wait_bounded(child, deadline, stdin_filepath)
}

#[test]
fn doc_stdin_matches_file_across_md_html_json_out_check_and_test() {
    let tree = Tree::new(
        "parity",
        &[
            ("sample.rc", DOC_MOD),
            ("undoc.rc", UNDOCUMENTED_MOD),
            ("broken_link.rc", BROKEN_LINK_MOD),
            ("lib.rc", LIB_MOD),
            ("imp.rc", IMPORTER_MOD),
            ("lib_only.rc", LIB_ONLY_MOD),
            ("burn_doc.rc", BURN_DOCTEST_MOD),
            ("fail_doc.rc", FAIL_DOCTEST_MOD),
            ("broken.rc", BROKEN_MOD),
        ],
    );

    type ParityCase = (&'static str, &'static str, &'static [&'static str], Exit);
    let cases: &[ParityCase] = &[
        ("sample.rc", DOC_MOD, &[], Exit::Ok),
        ("sample.rc", DOC_MOD, &["--format", "html"], Exit::Ok),
        ("sample.rc", DOC_MOD, &["--json"], Exit::Ok),
        ("sample.rc", DOC_MOD, &["--check"], Exit::Ok),
        (
            "sample.rc",
            DOC_MOD,
            &["--deny-missing-docs", "--json"],
            Exit::Ok,
        ),
        ("sample.rc", DOC_MOD, &["--test", "--json"], Exit::Ok),
        (
            "sample.rc",
            DOC_MOD,
            &["--test", "--opt", "--zero-burn", "--json"],
            Exit::Ok,
        ),
        (
            "undoc.rc",
            UNDOCUMENTED_MOD,
            &["--deny-missing-docs", "--json"],
            Exit::Diagnostics,
        ),
        (
            "broken_link.rc",
            BROKEN_LINK_MOD,
            &["--check", "--json"],
            Exit::Diagnostics,
        ),
        ("imp.rc", IMPORTER_MOD, &["--json"], Exit::Ok),
        ("imp.rc", IMPORTER_MOD, &["--test", "--json"], Exit::Ok),
        ("lib_only.rc", LIB_ONLY_MOD, &["--json"], Exit::Ok),
        (
            "burn_doc.rc",
            BURN_DOCTEST_MOD,
            &["--test", "--zero-burn", "--json"],
            Exit::Diagnostics,
        ),
        (
            "fail_doc.rc",
            FAIL_DOCTEST_MOD,
            &["--test", "--json"],
            Exit::Diagnostics,
        ),
        ("broken.rc", BROKEN_MOD, &[], Exit::Diagnostics),
    ];

    for (file, src, flags, exit) in cases {
        let file_args = [&[*file][..], flags].concat();
        let stdin_args = [&["-", "--stdin-filepath", *file][..], flags].concat();
        let from_file = doc_pipe(tree.path(), &file_args, "");
        let from_stdin = doc_pipe(tree.path(), &stdin_args, src);
        assert_eq!(from_file.code, Some(*exit as i32), "{file_args:?}");
        assert_eq!(
            (from_stdin.code, &from_stdin.out, &from_stdin.err),
            (from_file.code, &from_file.out, &from_file.err),
            "parity file={file} flags={flags:?}"
        );
    }

    doc_pipe(
        tree.path(),
        &["sample.rc", "--out", "out_file", "--json"],
        "",
    )
    .ok();
    doc_pipe(
        tree.path(),
        &[
            "-",
            "--stdin-filepath",
            "sample.rc",
            "--out",
            "out_stdin",
            "--json",
        ],
        DOC_MOD,
    )
    .ok();
    assert_eq!(
        collect_tree(&tree.path().join("out_stdin")),
        collect_tree(&tree.path().join("out_file"))
    );

    let bare_md = doc_pipe(tree.path(), &["-"], DOC_MOD);
    assert!(bare_md.ok().contains("- Source: `-`"), "{}", bare_md.out);
    let bare_json = doc_pipe(tree.path(), &["-", "--json"], DOC_MOD);
    assert!(
        bare_json.ok().contains("\"path\":\"-\""),
        "{}",
        bare_json.out
    );
    let bare_test = doc_pipe(tree.path(), &["-", "--test", "--json"], FAIL_DOCTEST_MOD);
    assert_eq!(bare_test.code, Some(Exit::Diagnostics as i32));
    assert!(
        bare_test.out.contains("\"file\":\"-\""),
        "{}",
        bare_test.out
    );
    doc_pipe(tree.path(), &["-"], BROKEN_MOD).says(Exit::Diagnostics, "-:4:8: ");

    doc_pipe(tree.path(), &["-", "--out", "out_bare"], DOC_MOD).ok();
    assert!(tree.path().join("out_bare/modules/-.md").exists());
    assert!(tree.path().join("out_bare/modules/-.html").exists());

    let dotted = doc_pipe(
        tree.path(),
        &["-", "--stdin-filepath", "./--json", "--json"],
        DOC_MOD,
    );
    assert!(
        dotted.ok().contains("\"path\":\"--json\""),
        "{}",
        dotted.out
    );

    let sub = tree.path().join("nested_cwd");
    fs::create_dir_all(&sub).expect("create nested_cwd");
    doc_pipe(
        &sub,
        &[
            "-",
            "--stdin-filepath",
            "../escape.rc",
            "--out",
            "out_rel",
            "--format",
            "md",
        ],
        DOC_MOD,
    )
    .ok();
    assert!(sub.join("out_rel/modules/escape.md").exists());
    assert!(!tree.path().join("escape.md").exists());

    let abs_virtual = tree.path().join("abs_dir/abs_mod.rc");
    doc_pipe(
        &sub,
        &[
            "-",
            "--stdin-filepath",
            abs_virtual.to_str().expect("utf-8 abs path"),
            "--out",
            "out_abs",
            "--format",
            "md",
        ],
        DOC_MOD,
    )
    .ok();
    assert!(sub.join("out_abs/modules/abs_mod.md").exists());
}

#[test]
fn doc_stdin_filepath_resolves_virtual_imports_packages_energy_links_fifos_and_symlinks() {
    let params_src = examples_dir().join("../../../crates/recant-energy/params/stage2_1mhz.params");
    let params_text = fs::read_to_string(&params_src).expect("read stage2_1mhz.params");
    let tree = Tree::new(
        "virtual",
        &[
            ("dir/lib.rc", LIB_MOD),
            ("dir/existing.rc", UNDOCUMENTED_MOD),
            (
                "proj/recant.toml",
                "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2027\"\n[dependencies]\npkg = \"vendor\"\n[energy]\nparams = \"custom.params\"\n",
            ),
            ("proj/custom.params", &params_text),
            ("proj/vendor/helper.rc", PKG_HELPER),
            ("proj/src/disk.rc", PKG_IMPORTER),
        ],
    );

    let virtual_imp = doc_pipe(
        tree.path(),
        &["-", "--stdin-filepath", "dir/virtual.rc", "--json"],
        IMPORTER_MOD,
    );
    assert!(
        virtual_imp.ok().contains("\"path\":\"virtual.rc\""),
        "{}",
        virtual_imp.out
    );
    assert!(!tree.path().join("dir/virtual.rc").exists());

    let mixed = doc_pipe(
        tree.path(),
        &[
            "dir/lib.rc",
            "-",
            "--stdin-filepath",
            "dir/virtual.rc",
            "--check",
            "--json",
        ],
        IMPORTER_MOD,
    );
    assert!(mixed.ok().contains("\"passed\":true"), "{}", mixed.out);

    let mixed_doc = doc_pipe(
        tree.path(),
        &[
            "dir/lib.rc",
            "-",
            "--stdin-filepath",
            "dir/virtual.rc",
            "--json",
        ],
        IMPORTER_MOD,
    );
    assert!(
        mixed_doc.ok().contains("\"target\":\"lib.rc\""),
        "{}",
        mixed_doc.out
    );

    let substituted = doc_pipe(
        tree.path(),
        &[
            "dir",
            "-",
            "--stdin-filepath",
            "dir/existing.rc",
            "--deny-missing-docs",
            "--json",
        ],
        IMPORTER_MOD,
    );
    assert!(
        substituted.ok().contains("\"passed\":true"),
        "{}",
        substituted.out
    );

    let pkg_stdin = doc_pipe(
        tree.path(),
        &["-", "--stdin-filepath", "proj/src/virtual.rc", "--json"],
        PKG_IMPORTER,
    );
    let pkg_disk = doc_pipe(tree.path(), &["proj/src/disk.rc", "--json"], "");
    assert_eq!(pkg_stdin.ok().replace("virtual", "disk"), pkg_disk.ok());
    assert!(
        pkg_stdin.out.contains("UNCALIBRATED"),
        "expected manifest [energy].params to apply: {}",
        pkg_stdin.out
    );

    let pkg_test = doc_pipe(
        tree.path(),
        &[
            "-",
            "--stdin-filepath",
            "proj/src/virtual.rc",
            "--test",
            "--json",
        ],
        PKG_IMPORTER,
    );
    assert!(
        pkg_test.ok().contains("\"passed\":true") && pkg_test.out.contains("\"passed\":1"),
        "{}",
        pkg_test.out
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
        let fifo_res = doc_pipe(
            tree.path(),
            &["-", "--stdin-filepath", "dir/unopened_fifo.rc", "--json"],
            IMPORTER_MOD,
        );
        assert!(
            fifo_res.ok().contains("\"path\":\"unopened_fifo.rc\""),
            "{}",
            fifo_res.out
        );

        let sym_tree = Tree::new(
            "symlink",
            &[
                ("lib.rc", LIB_MOD),
                ("sub/shadow.rc", BROKEN_MOD),
                ("sub/lib.rc", BROKEN_MOD),
            ],
        );
        symlink("sub/shadow.rc", sym_tree.path().join("-")).expect("create - symlink");
        let bare_imp = doc_pipe(sym_tree.path(), &["-", "--test", "--json"], IMPORTER_MOD);
        assert!(
            bare_imp.ok().contains("\"passed\":true"),
            "{}",
            bare_imp.out
        );

        fs::remove_file(sym_tree.path().join("-")).expect("remove - symlink");
        symlink("lib.rc", sym_tree.path().join("-")).expect("create - -> lib.rc symlink");
        let bare_cycle = doc_pipe(sym_tree.path(), &["-", "--test", "--json"], IMPORTER_MOD);
        assert!(
            bare_cycle.ok().contains("\"passed\":true"),
            "{}",
            bare_cycle.out
        );

        let link_tree = Tree::new(
            "symlink-sub",
            &[
                (
                    "real/target.rc",
                    "//! Original on-disk target.\nedition \"2027\"\n/// State.\nx: u32\n/// Entry.\nfn main() { x += 1 }\n",
                ),
                ("dir/lib.rc", LIB_MOD),
            ],
        );
        symlink("../real/target.rc", link_tree.path().join("dir/link.rc"))
            .expect("create link.rc symlink");
        let sub_src = "//! Updated symlink buffer.\nedition \"2027\"\nimport \"lib.rc\" as L\n/// Constant.\nconst V: u32 = L::K\n/// Add.\nfn add(v: u32) { v += V }\n";
        let sub_json = doc_pipe(
            link_tree.path(),
            &["dir", "-", "--stdin-filepath", "dir/link.rc", "--json"],
            sub_src,
        );
        let sub_out = sub_json.ok();
        assert!(sub_out.contains("Updated symlink buffer."), "{sub_out}");
        assert!(!sub_out.contains("Original on-disk target."), "{sub_out}");
        assert_eq!(sub_out.matches("\"source\":").count(), 0);
        assert_eq!(sub_out.matches("\"title\":").count(), 2, "{sub_out}");

        symlink(
            "../nowhere/ghost.rc",
            link_tree.path().join("dir/dangling.rc"),
        )
        .expect("create dangling symlink");
        let dang_json = doc_pipe(
            link_tree.path(),
            &["-", "--stdin-filepath", "dir/dangling.rc", "--json"],
            DOC_MOD,
        );
        let dang_out = dang_json.ok();
        assert!(dang_out.contains("\"path\":\"dangling.rc\""), "{dang_out}");
        assert!(!dang_out.contains("ghost.rc"), "{dang_out}");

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
            let res_doc = run_manifest_overwrite_case(
                race_tree.path(),
                "params_doc.fifo",
                &params_text,
                "proj/src/virtual.rc",
                "proj/recant.toml",
                &["--json"],
                PKG_IMPORTER,
            );
            assert!(
                res_doc.ok().contains("\"path\":\"virtual.rc\""),
                "{}",
                res_doc.show()
            );

            let test_race_tree = Tree::new(
                "manifest-reuse-test",
                &[
                    (
                        "proj/recant.toml",
                        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2027\"\n[dependencies]\npkg = \"vendor\"\n",
                    ),
                    ("proj/vendor/helper.rc", PKG_HELPER),
                ],
            );
            let res_test = run_manifest_overwrite_case(
                test_race_tree.path(),
                "params_test.fifo",
                &params_text,
                "proj/src/virtual.rc",
                "proj/recant.toml",
                &["--test", "--json"],
                PKG_IMPORTER,
            );
            assert!(
                res_test.ok().contains("\"passed\":true"),
                "{}",
                res_test.show()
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
                "params_alias.fifo",
                &params_text,
                "alias/new/virtual.rc",
                "proj/recant.toml",
                &["--test", "--json"],
                PKG_IMPORTER,
            );
            assert!(
                alias_res.ok().contains("\"passed\":true"),
                "{}",
                alias_res.show()
            );
        }
    }
}

#[test]
fn doc_literal_dash_and_errors_precede_stdin() {
    let tree = Tree::new(
        "errors",
        &[
            ("-", DOC_MOD),
            ("sample.rc", DOC_MOD),
            ("notes.txt", "not recant\n"),
            ("broken_proj/recant.toml", "[package\n"),
        ],
    );

    let cases: &[(&[&str], Exit, &str)] = &[
        (
            &["--", "-"],
            Exit::Usage,
            "recant: -: expected a .rc file or directory",
        ),
        (
            &["-", "-"],
            Exit::Usage,
            "recant: stdin `-` cannot be given twice",
        ),
        (
            &["sample.rc", "--stdin-filepath", "v.rc"],
            Exit::Usage,
            "recant: --stdin-filepath requires stdin `-`",
        ),
        (
            &["--stdin-filepath", "v.rc", "--", "-"],
            Exit::Usage,
            "recant: --stdin-filepath requires stdin `-`",
        ),
        (
            &["-", "--stdin-filepath"],
            Exit::Usage,
            "recant: `--stdin-filepath` needs a value",
        ),
        (
            &["-", "--stdin-filepath", ""],
            Exit::Usage,
            "recant: --stdin-filepath needs a non-empty file path",
        ),
        (
            &["-", "--stdin-filepath", "--json"],
            Exit::Usage,
            "recant: `--stdin-filepath` needs a value",
        ),
        (
            &["-", "--stdin-filepath", "--typo"],
            Exit::Usage,
            "recant: `--stdin-filepath` needs a value",
        ),
        (
            &["-", "--stdin-filepath", "-x"],
            Exit::Usage,
            "recant: `--stdin-filepath` needs a value",
        ),
        (
            &["-", "--stdin-filepath", "-"],
            Exit::Usage,
            "recant: `--stdin-filepath` needs a value",
        ),
        (
            &["-", "--stdin-filepath", "--"],
            Exit::Usage,
            "recant: `--stdin-filepath` needs a value",
        ),
        (
            &["-", "--stdin-filepath", "."],
            Exit::Usage,
            "recant: --stdin-filepath needs a non-empty file path",
        ),
        (
            &["-", "--stdin-filepath", ".."],
            Exit::Usage,
            "recant: --stdin-filepath needs a non-empty file path",
        ),
        (
            &["-", "--stdin-filepath", "dir/"],
            Exit::Usage,
            "recant: --stdin-filepath needs a non-empty file path",
        ),
        (
            &["-", "--stdin-filepath", "dir/."],
            Exit::Usage,
            "recant: --stdin-filepath needs a non-empty file path",
        ),
        (
            &["-", "--stdin-filepath", "dir/.."],
            Exit::Usage,
            "recant: --stdin-filepath needs a non-empty file path",
        ),
        (
            &["-", "--stdin-filepath", "/"],
            Exit::Usage,
            "recant: --stdin-filepath needs a non-empty file path",
        ),
        (
            &["-", "--stdin-filepath", "a.rc", "--stdin-filepath", "b.rc"],
            Exit::Usage,
            "recant: `--stdin-filepath` is given twice",
        ),
        (
            &["-", "--out", "o", "--check"],
            Exit::Usage,
            "recant: `--out` cannot be combined with --check",
        ),
        (
            &["-", "--zero-burn"],
            Exit::Usage,
            "recant: `--zero-burn` requires --test",
        ),
        (
            &["-", "--format", "both"],
            Exit::Usage,
            "recant: `--format both` requires `--out DIR`",
        ),
        (&["missing.rc", "-"], Exit::Io, "recant: missing.rc: "),
        (
            &["notes.txt", "-"],
            Exit::Usage,
            "recant: notes.txt: expected a .rc file or directory",
        ),
        (
            &["-", "--params", "missing.params"],
            Exit::Io,
            "recant: missing.params: ",
        ),
    ];

    for (args, exit, want) in cases {
        doc_unread_stdin(&tree, args).says(*exit, want);
        let bin = doc_bytes(tree.path(), args, INVALID_UTF8);
        bin.says(*exit, want);
        assert!(!bin.err.starts_with("recant: stdin:"), "{}", bin.show());
    }

    let manifest_args = ["-", "--stdin-filepath", "broken_proj/src/a.rc"];
    let open_m = doc_unread_stdin(&tree, &manifest_args);
    open_m.says(Exit::Diagnostics, "recant: ");
    assert!(open_m.err.contains("recant.toml"), "{}", open_m.show());
    let bin_m = doc_bytes(tree.path(), &manifest_args, INVALID_UTF8);
    bin_m.says(Exit::Diagnostics, "recant: ");
    assert!(bin_m.err.contains("recant.toml"), "{}", bin_m.show());

    doc_bytes(tree.path(), &["-"], INVALID_UTF8).says(Exit::Io, "recant: stdin:");
    doc_bytes(
        tree.path(),
        &["-", "--stdin-filepath", "buffer.rc"],
        INVALID_UTF8,
    )
    .says(Exit::Io, "recant: buffer.rc (stdin):");
}

#[test]
fn doc_help_man_and_completions_list_stdin() {
    let tree = Tree::new("help", &[]);
    let help = recant_in(tree.path(), &["--help"]);
    assert_eq!(help.code, Exit::Ok, "{help:?}");
    for want in [
        "  recant doc [PATH...] [--out DIR] [--format md|html|both] [--params PARAMS] [--json]\n             [--stdin-filepath PATH] (inputs: PATH|-...)\n",
        "- reads one source from stdin (once, after files); after -- it is a file named -.\n             --stdin-filepath PATH names stdin and resolves its imports, links and project.\n",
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
        "Passing - instead of a path documents, checks or doc-tests one source\nfrom standard input (once, after files); after -- it is a file named -.\n.BI --stdin-filepath \" PATH\"\nnames that module in output, diagnostics and doc-tests and resolves\nits imports, intra-doc links and project from the directory of PATH.\n",
        "or in doc, where it names the module and resolves its imports, links and project",
    ] {
        assert!(text.contains(want), "missing `{want}` in man page");
    }

    let bash = recant_in(tree.path(), &["completions", "bash"]);
    assert_eq!(bash.code, Exit::Ok, "{bash:?}");
    let bash_part = section(&bash.out, "\n    doc)\n", "\n    harness)\n");
    assert!(bash_part.contains("--stdin-filepath"), "{bash_part}");

    let zsh = recant_in(tree.path(), &["completions", "zsh"]);
    assert_eq!(zsh.code, Exit::Ok, "{zsh:?}");
    let zsh_part = section(&zsh.out, "\n        doc)\n", "\n        harness)\n");
    assert!(zsh_part.contains("'--stdin-filepath["), "{zsh_part}");
    assert!(
        zsh_part.contains(
            "or in doc, where it names the module and resolves its imports, links and project"
        ),
        "{zsh_part}"
    );

    let fish = recant_in(tree.path(), &["completions", "fish"]);
    assert_eq!(fish.code, Exit::Ok, "{fish:?}");
    assert!(
        fish.out
            .contains("-n '__fish_seen_subcommand_from doc' -l stdin-filepath -r -d "),
        "{}",
        fish.out
    );
}
