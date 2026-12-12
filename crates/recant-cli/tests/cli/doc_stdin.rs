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
    for sub in [&["doc", "--help"][..], &["doc", "-h"][..]] {
        let doc_help = recant_in(tree.path(), sub);
        assert_eq!(doc_help.code, Exit::Ok, "{sub:?}: {doc_help:?}");
        assert!(
            doc_help.out.contains("--stdin-filepath PATH"),
            "{}",
            doc_help.out
        );
    }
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

#[test]
fn doc_stdin_overlay_cache_manifest_safety_and_flag_forms() {
    let overlay_tree = Tree::new(
        "overlay",
        &[
            (
                "library.rc",
                "//! Stale on-disk library.\nedition \"2027\"\n/// Stale step.\nconst STEP: u32 = 1\n",
            ),
            (
                "consumer.rc",
                "//! Consumer of [`L::STEP`].\nedition \"2027\"\nimport \"library.rc\" as L\n/// Derived step.\nconst RESULT: u32 = L::STEP\n/// State.\nx: u32\n/// Entry.\n///\n/// ```recant\n/// // run: [1] -> [4]\n/// edition \"2027\"\n/// import \"library.rc\" as L\n/// x: u32\n/// fn main() { x += L::STEP }\n/// ```\nfn main() { x += RESULT }\n",
            ),
            (
                "unsaved_consumer.rc",
                "//! Consumer of unsaved [`U::VAL`].\nedition \"2027\"\nimport \"unsaved_lib.rc\" as U\n/// Copied value.\nconst GOT: u32 = U::VAL\n/// State.\nx: u32\n/// Entry.\nfn main() { x += GOT }\n",
            ),
        ],
    );
    let fresh_lib =
        "//! Fresh stdin library.\nedition \"2027\"\n/// Updated step.\nconst STEP: u32 = 3\n";
    let both_json = doc_pipe(
        overlay_tree.path(),
        &[
            "consumer.rc",
            "-",
            "--stdin-filepath",
            "library.rc",
            "--json",
        ],
        fresh_lib,
    );
    let both_out = both_json.ok();
    assert!(both_out.contains("\"value\":\"3\""), "{both_out}");
    assert!(!both_out.contains("\"value\":\"1\""), "{both_out}");
    let both_test = doc_pipe(
        overlay_tree.path(),
        &[
            "consumer.rc",
            "-",
            "--stdin-filepath=library.rc",
            "--test",
            "--json",
        ],
        fresh_lib,
    );
    assert!(
        both_test.ok().contains("\"passed\":true"),
        "{}",
        both_test.out
    );

    let unsaved_lib = "//! Brand-new unsaved library.\nedition \"2027\"\n/// Unsaved constant.\nconst VAL: u32 = 9\n";
    let unsaved_json = doc_pipe(
        overlay_tree.path(),
        &[
            "unsaved_consumer.rc",
            "-",
            "--stdin-filepath=unsaved_lib.rc",
            "--json",
        ],
        unsaved_lib,
    );
    let unsaved_out = unsaved_json.ok();
    assert!(unsaved_out.contains("\"value\":\"9\""), "{unsaved_out}");
    assert!(
        unsaved_out.contains("\"target\":\"unsaved_lib.rc\""),
        "{unsaved_out}"
    );

    let eq_dot = doc_pipe(
        overlay_tree.path(),
        &["-", "--stdin-filepath=./--json", "--json"],
        DOC_MOD,
    );
    assert!(
        eq_dot.ok().contains("\"path\":\"--json\""),
        "{}",
        eq_dot.out
    );

    let guard_tree = Tree::new(
        "r1-guards",
        &[
            ("existing_dir/child.rc", DOC_MOD),
            ("-.rc", DOC_MOD),
            ("bad_proj/recant.toml", "[package\n"),
            ("bad_proj/a.rc", DOC_MOD),
            (
                "ok_proj/recant.toml",
                "[package]\nname = \"ok\"\nversion = \"0.1.0\"\nedition = \"2027\"\n[energy]\nparams = \"missing.params\"\n",
            ),
            ("outside/ext.rc", DOC_MOD),
        ],
    );
    for (args, exit, want) in [
        (
            &["-", "--stdin-filepath=--typo"][..],
            Exit::Usage,
            "recant: `--stdin-filepath` needs a value",
        ),
        (
            &["-", "--stdin-filepath=-"][..],
            Exit::Usage,
            "recant: `--stdin-filepath` needs a value",
        ),
        (
            &["-", "--stdin-filepath="][..],
            Exit::Usage,
            "recant: --stdin-filepath needs a non-empty file path",
        ),
        (
            &["-", "--stdin-filepath", "a.rc", "--stdin-filepath=b.rc"][..],
            Exit::Usage,
            "recant: `--stdin-filepath` is given twice",
        ),
        (
            &["-", "--stdin-filepath", "existing_dir"][..],
            Exit::Usage,
            "expected a file path, found a directory",
        ),
        (
            &["./-.rc", "-", "--out", "out_dup"][..],
            Exit::Usage,
            "duplicate documentation output `modules/-.md`",
        ),
        (
            &["./-.rc", "-", "--json"][..],
            Exit::Usage,
            "duplicate documentation output `modules/-.md`",
        ),
        (
            &[
                "bad_proj/a.rc",
                "-",
                "--stdin-filepath",
                "ok_proj/virtual.rc",
                "--check",
            ][..],
            Exit::Diagnostics,
            "recant.toml",
        ),
        (
            &[
                "outside/ext.rc",
                "-",
                "--stdin-filepath",
                "ok_proj/virtual.rc",
                "--json",
            ][..],
            Exit::Io,
            "missing.params",
        ),
    ] {
        let got = doc_unread_stdin(&guard_tree, args);
        got.says(exit, "recant: ");
        assert!(got.err.contains(want), "missing `{want}` in {}", got.show());
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;

        let bs_tree = Tree::new("backslash", &[]);
        let bs = doc_pipe(
            bs_tree.path(),
            &[
                "-",
                "--stdin-filepath",
                "a\\..\\..\\escape.rc",
                "--out",
                "out_bs",
            ],
            DOC_MOD,
        );
        bs.says(Exit::Usage, "recant: invalid documentation output path");
        assert!(!bs_tree.path().join("escape.md").exists());

        let sym_tree = Tree::new(
            "r1-symlinks",
            &[
                ("real/fresh.rc", DOC_MOD),
                ("dir/lib.rc", LIB_MOD),
                (
                    "proj/base.rc",
                    "//! Base.\nedition \"2027\"\n/// Step.\nconst B: u32 = 4\n",
                ),
            ],
        );
        symlink("../real/fresh.rc", sym_tree.path().join("dir/link.rc")).expect("create link.rc");
        let link_out = doc_pipe(
            sym_tree.path(),
            &[
                "-",
                "--stdin-filepath",
                "dir/link.rc",
                "--out",
                "out_link",
                "--json",
            ],
            DOC_MOD,
        );
        let link_json = link_out.ok();
        assert!(link_json.contains("\"path\":\"link.rc\""), "{link_json}");
        assert!(!link_json.contains("fresh.rc"), "{link_json}");
        assert!(sym_tree.path().join("out_link/modules/link.md").exists());
        assert!(sym_tree.path().join("out_link/modules/link.html").exists());
        assert!(!sym_tree.path().join("out_link/modules/fresh.md").exists());

        symlink(
            "../nowhere/ghost.rc",
            sym_tree.path().join("dir/dangling.rc"),
        )
        .expect("create dangling.rc");
        let dang_dir = doc_pipe(
            sym_tree.path(),
            &["dir", "-", "--stdin-filepath", "dir/dangling.rc", "--json"],
            DOC_MOD,
        );
        let dang_json = dang_dir.ok();
        assert!(
            dang_json.contains("\"path\":\"dir/dangling.rc\""),
            "{dang_json}"
        );
        assert!(!dang_json.contains("ghost.rc"), "{dang_json}");

        symlink("proj", sym_tree.path().join("alias")).expect("create alias symlink");
        let rel_src = "//! Relative below unsaved dir.\nedition \"2027\"\nimport \"../base.rc\" as B\n/// Derived.\nconst D: u32 = B::B\n/// State.\nx: u32\n/// Entry.\nfn main() { x += D }\n";
        let rel_res = doc_pipe(
            sym_tree.path(),
            &["-", "--stdin-filepath", "alias/new/virtual.rc", "--json"],
            rel_src,
        );
        let rel_json = rel_res.ok();
        assert!(rel_json.contains("\"value\":\"4\""), "{rel_json}");

        let out_sym = Tree::new("out-symlink", &[("outside/keep.txt", "keep\n")]);
        fs::create_dir_all(out_sym.path().join("out_dir_link")).expect("create out_dir_link");
        symlink(
            out_sym.path().join("outside"),
            out_sym.path().join("out_dir_link/modules"),
        )
        .expect("create modules symlink");
        let dir_sym_res = doc_pipe(
            out_sym.path(),
            &[
                "-",
                "--stdin-filepath",
                "sub/sample.rc",
                "--out",
                "out_dir_link",
            ],
            DOC_MOD,
        );
        dir_sym_res.says(Exit::Usage, "recant: documentation output path");
        assert!(dir_sym_res.err.contains("traverses a symlink"));
        assert!(!out_sym.path().join("outside/sub").exists());
        assert!(!out_sym.path().join("out_dir_link/index.md").exists());

        fs::create_dir_all(out_sym.path().join("out_file_link/modules"))
            .expect("create out_file_link/modules");
        symlink(
            out_sym.path().join("outside/pwn.md"),
            out_sym.path().join("out_file_link/modules/sample.md"),
        )
        .expect("create destination file symlink");
        let file_sym_res = doc_pipe(
            out_sym.path(),
            &[
                "-",
                "--stdin-filepath",
                "sample.rc",
                "--out",
                "out_file_link",
            ],
            DOC_MOD,
        );
        file_sym_res.says(Exit::Usage, "recant: documentation output path");
        assert!(
            file_sym_res
                .err
                .contains("refuses to write through a symlink")
        );
        assert!(!out_sym.path().join("outside/pwn.md").exists());
        assert!(!out_sym.path().join("out_file_link/index.md").exists());
    }

    let pkg_unsaved = Tree::new(
        "pkg-unsaved",
        &[
            (
                "proj/recant.toml",
                "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2027\"\n[dependencies]\npkg = \"vendor/pkg\"\n",
            ),
            (
                "proj/vendor/pkg/recant.toml",
                "[package]\nname = \"pkg\"\nversion = \"0.1.0\"\nedition = \"2027\"\n",
            ),
            (
                "proj/consumer.rc",
                "//! Uses unsaved package module [`P::STEP`].\nedition \"2027\"\nimport \"pkg/unsaved.rc\" as P\n/// Copied step.\nconst RESULT: u32 = P::STEP\n/// State.\nx: u32\n/// Entry.\nfn main() { x += RESULT }\n",
            ),
        ],
    );
    let pkg_direct = doc_pipe(
        pkg_unsaved.path(),
        &[
            "proj/consumer.rc",
            "-",
            "--stdin-filepath",
            "proj/vendor/pkg/unsaved.rc",
            "--json",
        ],
        "//! Unsaved package root module.\nedition \"2027\"\n/// Step.\nconst STEP: u32 = 3\n",
    );
    let pkg_direct_out = pkg_direct.ok();
    assert!(
        pkg_direct_out.contains("\"value\":\"3\""),
        "{pkg_direct_out}"
    );
    assert!(
        pkg_direct_out.contains("\"target\":\"vendor/pkg/unsaved.rc\""),
        "{pkg_direct_out}"
    );
    let pkg_src = doc_pipe(
        pkg_unsaved.path(),
        &[
            "proj/consumer.rc",
            "-",
            "--stdin-filepath",
            "proj/vendor/pkg/src/unsaved.rc",
            "--json",
        ],
        "//! Unsaved package src module.\nedition \"2027\"\n/// Step.\nconst STEP: u32 = 5\n",
    );
    let pkg_src_out = pkg_src.ok();
    assert!(pkg_src_out.contains("\"value\":\"5\""), "{pkg_src_out}");
    assert!(
        pkg_src_out.contains("\"target\":\"vendor/pkg/src/unsaved.rc\""),
        "{pkg_src_out}"
    );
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

#[test]
fn doc_cache_rejects_invalid_import_paths_and_reuses_manifests_and_imports() {
    let helper = "//! Helper.\nedition \"2027\"\n/// Step.\nconst STEP: u32 = 2\n";
    let tree = Tree::new(
        "doc-cache-paths",
        &[
            ("helper.rc", helper),
            (
                "a.rc",
                "//! Good.\nedition \"2027\"\nimport \"helper.rc\" as H\n/// State.\nx: u32\n/// Entry.\nfn main() { x += H::STEP }\n",
            ),
            (
                "b_missing.rc",
                "//! Missing dir.\nedition \"2027\"\nimport \"./missing/../helper.rc\" as H\n/// State.\nx: u32\n/// Entry.\nfn main() { x += H::STEP }\n",
            ),
            (
                "b_dot.rc",
                "//! Trailing dot.\nedition \"2027\"\nimport \"helper.rc/.\" as H\n/// State.\nx: u32\n/// Entry.\nfn main() { x += H::STEP }\n",
            ),
        ],
    );

    for bad in ["b_missing.rc", "b_dot.rc"] {
        let disk_res = doc_pipe(tree.path(), &["--json", "a.rc", bad], "");
        disk_res.says(Exit::Diagnostics, &format!("{bad}:"));
        assert!(
            disk_res.err.contains("R-WF-025"),
            "disk {bad}: {}",
            disk_res.show()
        );

        let virt_res = doc_pipe(
            tree.path(),
            &["--json", bad, "-", "--stdin-filepath", "helper.rc"],
            helper,
        );
        virt_res.says(Exit::Diagnostics, &format!("{bad}:"));
        assert!(
            virt_res.err.contains("R-WF-025"),
            "virtual {bad}: {}",
            virt_res.show()
        );
    }

    #[cfg(unix)]
    {
        let manifest = "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2027\"\n\n[dependencies]\npkg = { path = \"vendor\" }\n";
        let vendor_manifest =
            "[package]\nname = \"pkg\"\nversion = \"0.1.0\"\nedition = \"2027\"\n";
        let leaf = "//! Leaf.\nedition \"2027\"\n/// Step.\nconst fn step() -> u32 { 1 }\n";
        let lib = "//! Lib.\nedition \"2027\"\nimport \"leaf.rc\" as leaf\n/// Step.\nconst STEP: u32 = leaf::step()\n";
        let a_src = "//! A.\nedition \"2027\"\nimport \"pkg/lib.rc\" as pkg\n/// State.\nx: u32\n/// Entry.\nfn main() { x += pkg::STEP }\n";
        let b_src = "//! B.\nedition \"2027\"\nimport \"pkg/lib.rc\" as pkg\n/// State.\ny: u32\n/// Entry.\nfn main() { y += pkg::STEP }\n";

        let fifo_tree = Tree::new("doc-fifo-shared", &[("a.rc", a_src), ("b.rc", b_src)]);
        fs::create_dir_all(fifo_tree.path().join("vendor")).expect("vendor dir");
        let root_m = fifo_tree.path().join("recant.toml");
        let vendor_m = fifo_tree.path().join("vendor/recant.toml");
        let lib_fifo = fifo_tree.path().join("vendor/lib.rc");
        let leaf_fifo = fifo_tree.path().join("vendor/leaf.rc");
        mkfifo(&root_m);
        mkfifo(&vendor_m);
        mkfifo(&lib_fifo);
        mkfifo(&leaf_fifo);

        let mut child = Command::new(env!("CARGO_BIN_EXE_recant"))
            .args(["doc", "--json", "a.rc", "b.rc"])
            .current_dir(fifo_tree.path())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn recant doc");

        write_fifo_bounded(&root_m, manifest.as_bytes(), &mut child).expect("feed root manifest");
        fs::remove_file(&root_m).expect("remove root manifest fifo");
        fs::write(&root_m, "[broken\n").expect("replace root manifest with malformed file");

        write_fifo_bounded(&lib_fifo, lib.as_bytes(), &mut child).expect("feed lib fifo");
        fs::remove_file(&lib_fifo).expect("remove lib fifo");
        fs::write(&lib_fifo, "broken syntax").expect("replace lib with invalid syntax");

        write_fifo_bounded(&vendor_m, vendor_manifest.as_bytes(), &mut child)
            .expect("feed vendor manifest");
        fs::remove_file(&vendor_m).expect("remove vendor manifest fifo");
        fs::write(&vendor_m, "[broken\n").expect("replace vendor manifest with malformed file");

        write_fifo_bounded(&leaf_fifo, leaf.as_bytes(), &mut child).expect("feed leaf fifo");

        let out = wait_output_bounded(child).expect("wait recant doc");
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(
            out.status.code(),
            Some(Exit::Ok as i32),
            "fifo doc: stdout={stdout}\nstderr={stderr}"
        );
        assert_eq!(stderr, "", "fifo doc: stderr={stderr}");
        assert!(
            stdout.contains("\"path\":\"a.rc\"") && stdout.contains("\"path\":\"b.rc\""),
            "fifo doc: stdout={stdout}"
        );

        let swap_tree = Tree::new(
            "doc-fifo-abs-symlink-swap",
            &[
                (
                    "a.rc",
                    "//! A.\nedition \"2027\"\nimport \"shared.rc\" as shared\n/// State.\nx: u32\n/// Entry.\nfn main() { x += shared::OLD }\n",
                ),
                (
                    "b.rc",
                    "//! B.\nedition \"2027\"\nimport \"shared.rc\" as shared\n/// State.\nx: u32\n/// Entry.\nfn main() { x += shared::NEW }\n",
                ),
                (
                    "shared.rc",
                    "//! Shared.\nedition \"2027\"\nimport \"gate1.rc\" as g1\nimport \"gate2.rc\" as g2\n/// Old.\nconst OLD: u32 = g1::A + g2::B\n",
                ),
                (
                    "new.rc",
                    "//! New.\nedition \"2027\"\n/// New.\nconst NEW: u32 = 7\n",
                ),
            ],
        );
        let gate1 = swap_tree.path().join("gate1.rc");
        let gate2 = swap_tree.path().join("gate2.rc");
        mkfifo(&gate1);
        mkfifo(&gate2);
        let abs_a = swap_tree.path().join("a.rc");
        let abs_b = swap_tree.path().join("b.rc");
        let abs_shared = swap_tree.path().join("shared.rc");
        let abs_new = swap_tree.path().join("new.rc");
        let mut swap_child = Command::new(env!("CARGO_BIN_EXE_recant"))
            .args([
                "doc",
                "--json",
                abs_a.to_str().expect("utf8 a"),
                abs_b.to_str().expect("utf8 b"),
            ])
            .current_dir(swap_tree.path())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn recant doc swap");
        write_fifo_bounded(
            &gate1,
            b"//! G1.\nedition \"2027\"\n/// A.\nconst A: u32 = 1\n",
            &mut swap_child,
        )
        .expect("feed gate1");
        fs::remove_file(&abs_shared).expect("remove shared.rc");
        std::os::unix::fs::symlink(&abs_new, &abs_shared).expect("replace shared.rc with symlink");
        write_fifo_bounded(
            &gate2,
            b"//! G2.\nedition \"2027\"\n/// B.\nconst B: u32 = 2\n",
            &mut swap_child,
        )
        .expect("feed gate2");
        let swap_out = wait_output_bounded(swap_child).expect("wait recant doc swap");
        let swap_stdout = String::from_utf8_lossy(&swap_out.stdout);
        let swap_stderr = String::from_utf8_lossy(&swap_out.stderr);
        assert_eq!(
            swap_out.status.code(),
            Some(Exit::Ok as i32),
            "doc swap: stdout={swap_stdout}\nstderr={swap_stderr}"
        );
        assert_eq!(swap_stderr, "", "doc swap: stderr={swap_stderr}");
        assert!(
            swap_stdout.contains("\"path\":\"a.rc\"") && swap_stdout.contains("\"path\":\"b.rc\""),
            "doc swap: stdout={swap_stdout}"
        );
    }
}

#[test]
fn doc_cache_handles_virtual_absent_dirs_pkg_markers_and_dangling_symlinks() {
    let helper = "//! Helper.\nedition \"2027\"\n/// Step.\nconst STEP: u32 = 2\n";
    let tree = Tree::new(
        "doc-virtual-absent-dir",
        &[
            ("helper.rc", helper),
            ("regular.rc", helper),
            (
                "a.rc",
                "//! A.\nedition \"2027\"\nimport \"helper.rc\" as H\n/// State.\nx: u32\n/// Entry.\nfn main() { x += H::STEP }\n",
            ),
            (
                "single_missing.rc",
                "//! Single missing.\nedition \"2027\"\nimport \"helper.rc\" as A\nimport \"./missing/../helper.rc\" as B\n/// State.\nx: u32\n/// Entry.\nfn main() { x += A::STEP + B::STEP }\n",
            ),
            (
                "single_dot.rc",
                "//! Single dot.\nedition \"2027\"\nimport \"helper.rc\" as A\nimport \"helper.rc/.\" as B\n/// State.\nx: u32\n/// Entry.\nfn main() { x += A::STEP + B::STEP }\n",
            ),
        ],
    );

    let ok_virt = doc_pipe(
        tree.path(),
        &[
            "--json",
            "a.rc",
            "-",
            "--stdin-filepath",
            "dir/new/virtual.rc",
        ],
        "//! Virtual.\nedition \"2027\"\nimport \"../../helper.rc\" as H\n/// State.\nx: u32\n/// Entry.\nfn main() { x += H::STEP }\n",
    );
    ok_virt.ok();

    for bad_import in [
        "../../missing/../helper.rc",
        "../../regular.rc/../helper.rc",
        "../../helper.rc/.",
    ] {
        let src = format!(
            "//! Virtual.\nedition \"2027\"\nimport \"{bad_import}\" as H\n/// State.\nx: u32\n/// Entry.\nfn main() {{ x += H::STEP }}\n"
        );
        let res = doc_pipe(
            tree.path(),
            &[
                "--json",
                "a.rc",
                "-",
                "--stdin-filepath",
                "dir/new/virtual.rc",
            ],
            &src,
        );
        res.says(Exit::Diagnostics, "dir/new/virtual.rc:");
        assert!(res.err.contains("R-WF-025"), "{bad_import}: {}", res.show());
    }

    for single in ["single_missing.rc", "single_dot.rc"] {
        let res = doc_pipe(tree.path(), &["--json", single], "");
        res.says(Exit::Diagnostics, &format!("{single}:"));
        assert!(res.err.contains("R-WF-025"), "{single}: {}", res.show());
    }

    let pkg_manifest = "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2027\"\n\n[dependencies]\npkg = { path = \"vendor\" }\n";
    let pkg_tree = Tree::new(
        "doc-pkg-virtual-dir-marker",
        &[
            ("recant.toml", pkg_manifest),
            (
                "ok.rc",
                "//! Ok.\nedition \"2027\"\nimport \"pkg/lib.rc\" as L\n/// State.\nx: u32\n/// Entry.\nfn main() { x += L::STEP }\n",
            ),
            (
                "bad_dot.rc",
                "//! Bad dot.\nedition \"2027\"\nimport \"pkg/lib.rc/.\" as L\n/// State.\nx: u32\n/// Entry.\nfn main() { x += L::STEP }\n",
            ),
            (
                "bad_slash.rc",
                "//! Bad slash.\nedition \"2027\"\nimport \"pkg/lib.rc/\" as L\n/// State.\nx: u32\n/// Entry.\nfn main() { x += L::STEP }\n",
            ),
        ],
    );
    fs::create_dir_all(pkg_tree.path().join("vendor")).expect("vendor dir");
    let pkg_ok = doc_pipe(
        pkg_tree.path(),
        &["--json", "ok.rc", "-", "--stdin-filepath", "vendor/lib.rc"],
        helper,
    );
    pkg_ok.ok();
    for bad in ["bad_dot.rc", "bad_slash.rc"] {
        let res = doc_pipe(
            pkg_tree.path(),
            &["--json", bad, "-", "--stdin-filepath", "vendor/lib.rc"],
            helper,
        );
        res.says(Exit::Diagnostics, &format!("{bad}:"));
        assert!(res.err.contains("R-WF-025"), "{bad}: {}", res.show());
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;

        struct RestoreMode(PathBuf);
        impl Drop for RestoreMode {
            fn drop(&mut self) {
                let _ = fs::set_permissions(&self.0, fs::Permissions::from_mode(0o755));
            }
        }

        let sym_tree = Tree::new(
            "doc-dangling-dir-symlink",
            &[
                ("helper.rc", helper),
                (
                    "good.rc",
                    "//! Good.\nedition \"2027\"\nimport \"./alias/helper.rc\" as H\n/// State.\nx: u32\n/// Entry.\nfn main() { x += H::STEP }\n",
                ),
                (
                    "bad_parent.rc",
                    "//! Bad parent.\nedition \"2027\"\nimport \"./alias/../helper.rc\" as H\n/// State.\nx: u32\n/// Entry.\nfn main() { x += H::STEP }\n",
                ),
                (
                    "bad_perm.rc",
                    "//! Bad perm.\nedition \"2027\"\nimport \"./locked/../helper.rc\" as H\n/// State.\nx: u32\n/// Entry.\nfn main() { x += H::STEP }\n",
                ),
                (
                    "cache_seed.rc",
                    "//! Seed.\nedition \"2027\"\nimport \"helper.rc\" as H\n/// State.\nx: u32\n/// Entry.\nfn main() { x += H::STEP }\n",
                ),
                (
                    "marked_dot_imp.rc",
                    "//! Marked dot.\nedition \"2027\"\nimport \"./marked_dot.rc\" as H\n/// State.\nx: u32\n/// Entry.\nfn main() { x += H::STEP }\n",
                ),
                (
                    "marked_slash_imp.rc",
                    "//! Marked slash.\nedition \"2027\"\nimport \"./marked_slash.rc\" as H\n/// State.\nx: u32\n/// Entry.\nfn main() { x += H::STEP }\n",
                ),
            ],
        );
        std::os::unix::fs::symlink("missing-dir", sym_tree.path().join("alias"))
            .expect("dangling dir symlink");
        std::os::unix::fs::symlink("helper.rc/.", sym_tree.path().join("marked_dot.rc"))
            .expect("marked dot symlink");
        std::os::unix::fs::symlink("helper.rc/", sym_tree.path().join("marked_slash.rc"))
            .expect("marked slash symlink");
        let locked = sym_tree.path().join("locked");
        fs::create_dir_all(&locked).expect("locked dir");
        let _restore = RestoreMode(locked.clone());
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).expect("chmod 000");

        let ok_alias = doc_pipe(
            sym_tree.path(),
            &[
                "--json",
                "good.rc",
                "-",
                "--stdin-filepath",
                "alias/helper.rc",
            ],
            helper,
        );
        ok_alias.ok();

        for marked in ["marked_dot_imp.rc", "marked_slash_imp.rc"] {
            let res = doc_pipe(
                sym_tree.path(),
                &["--json", marked, "-", "--stdin-filepath", "helper.rc"],
                helper,
            );
            res.says(Exit::Diagnostics, &format!("{marked}:"));
            assert!(res.err.contains("R-WF-025"), "{marked}: {}", res.show());
        }

        let bad_parent = doc_pipe(
            sym_tree.path(),
            &[
                "--json",
                "bad_parent.rc",
                "-",
                "--stdin-filepath",
                "helper.rc",
            ],
            helper,
        );
        bad_parent.says(Exit::Diagnostics, "bad_parent.rc:");
        assert!(bad_parent.err.contains("R-WF-025"), "{}", bad_parent.show());

        if fs::read_to_string(sym_tree.path().join("locked/../helper.rc")).is_err() {
            let bad_perm_disk = doc_pipe(
                sym_tree.path(),
                &["--json", "cache_seed.rc", "bad_perm.rc"],
                "",
            );
            bad_perm_disk.says(Exit::Diagnostics, "bad_perm.rc:");
            assert!(
                bad_perm_disk.err.contains("R-WF-025"),
                "{}",
                bad_perm_disk.show()
            );

            let bad_perm_virt = doc_pipe(
                sym_tree.path(),
                &[
                    "--json",
                    "bad_perm.rc",
                    "-",
                    "--stdin-filepath",
                    "helper.rc",
                ],
                helper,
            );
            bad_perm_virt.says(Exit::Diagnostics, "bad_perm.rc:");
            assert!(
                bad_perm_virt.err.contains("R-WF-025"),
                "{}",
                bad_perm_virt.show()
            );
        }
    }
}
