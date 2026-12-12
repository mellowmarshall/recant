#![doc = "`recant test` stdin (`-`) and `--stdin-filepath PATH` (#1871):"]
#![doc = "tests, lists, proves, budgets, and doc-tests one module from standard input (alone or with files),"]
#![doc = "resolves imports, budgets, and project defaults from PATH, and keeps `-- -` literal."]

use crate::support::recant_in;
use recant_cli::exit::Exit;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const SIMPLE_PROG: &str = "\
// run: [1] -> [2]
// run: [10] -> [11]
edition \"2027\"
x: u32
fn main() {
  x += 1
}
";

const FAILING_PROG: &str = "\
// run: [1] -> [99]
edition \"2027\"
x: u32
fn main() {
  x += 1
}
";

const BURN_PROG: &str = "\
// run: [5] -> [0] with horizon
edition \"2027\"
x: u32
fn main() {
  burn x
}
";

const BROKEN_PROG: &str = "\
edition \"2027\"
x: u32
fn main() {
  x += missing
}
";

const LIB_ONLY: &str = "\
edition \"2027\"
const STEP: u32 = 3
struct Pair {
  a: u32,
  b: u32,
}
fn add_step(v: u32) {
  v += STEP
}
";

const NAMED_IMPORTER: &str = "\
// run: { p.a = 1, p.b = 2 } -> { p.a = 4, p.b = 2 }
edition \"2027\"
import \"lib.rc\" as L
p: L::Pair
fn main() {
  p.a += L::STEP
}
";

const DOC_PROG: &str = "\
//! Sample module with doc-tests.
edition \"2027\"
import \"lib.rc\" as L
/// State.
p: L::Pair
/// Advance `p.a`.
///
/// ```recant
/// // run: { p.a = 2, p.b = 5 } -> { p.a = 5, p.b = 5 }
/// edition \"2027\"
/// import \"lib.rc\" as L
/// p: L::Pair
/// fn main() { p.a += L::STEP }
/// ```
///
/// ```recant,compile_fail(R-WF-003)
/// edition \"2027\"
/// import \"lib.rc\" as L
/// x: u32
/// fn main() { x += nope }
/// ```
///
/// ```recant,compile_fail(R-WF-003)
/// edition \"2027\"
/// import \"lib.rc\" as L
/// x: u32
/// fn main() { x += still_nope }
/// ```
fn main() {
  p.a += L::STEP
}
";

const DOC_BURN_AND_FAIL: &str = "\
//! Doc-test burn and fail sample.
edition \"2027\"
/// State.
x: u32
/// Burns.
///
/// ```recant
/// // run: [1] -> [0] with horizon
/// edition \"2027\"
/// x: u32
/// fn main() { burn x }
/// ```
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

const PKG_HELPER: &str = "\
edition \"2027\"
const STEP: u32 = 4
";

const PKG_IMPORTER: &str = "\
// run: [1] -> [5]
edition \"2027\"
import \"pkg/helper.rc\" as H
/// State.
x: u32
/// Entry.
///
/// ```recant
/// // run: [2] -> [6]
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
            let candidate = base.join(format!("recant-cli-test-stdin-{pid}-{tag}-{attempt}"));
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
            .expect("poll recant test")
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
            "recant test timed out: {context}"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn test_bytes(dir: &Path, args: &[&str], stdin: &[u8]) -> Res {
    let mut child = Command::new(env!("CARGO_BIN_EXE_recant"))
        .current_dir(dir)
        .arg("test")
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("run recant test");
    let mut pipe = child.stdin.take().expect("piped stdin");
    let _ = pipe.write_all(stdin);
    drop(pipe);
    wait_bounded(
        Reap(Some(child)),
        Instant::now() + Duration::from_secs(30),
        &format!("test_bytes {args:?}"),
    )
}

fn test_in(dir: &Path, args: &[&str], stdin: &str) -> Res {
    test_bytes(dir, args, stdin.as_bytes())
}

fn test_open_pipe(dir: &Path, args: &[&str]) -> Res {
    let mut child = Command::new(env!("CARGO_BIN_EXE_recant"))
        .current_dir(dir)
        .arg("test")
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("run recant test with open pipe");
    let _hold_open = child.stdin.take().expect("piped stdin");
    wait_bounded(
        Reap(Some(child)),
        Instant::now() + Duration::from_secs(10),
        &format!("open pipe {args:?}"),
    )
}

#[test]
fn stdin_parity_across_formats_engines_opt_zero_burn_and_named_vectors() {
    let tree = Tree::new(
        "parity",
        &[
            ("lib.rc", LIB_ONLY),
            ("prog.rc", NAMED_IMPORTER),
            ("fail.rc", FAILING_PROG),
            ("burn.rc", BURN_PROG),
            ("broken.rc", BROKEN_PROG),
        ],
    );
    let d = tree.path();

    let cases: &[(&str, &str, &[&str], Exit)] = &[
        ("prog.rc", NAMED_IMPORTER, &[], Exit::Ok),
        ("prog.rc", NAMED_IMPORTER, &["--engine", "emu"], Exit::Ok),
        (
            "prog.rc",
            NAMED_IMPORTER,
            &["--engine", "both", "--opt"],
            Exit::Ok,
        ),
        ("prog.rc", NAMED_IMPORTER, &["--json"], Exit::Ok),
        ("prog.rc", NAMED_IMPORTER, &["--format", "sarif"], Exit::Ok),
        ("prog.rc", NAMED_IMPORTER, &["--format", "junit"], Exit::Ok),
        ("prog.rc", NAMED_IMPORTER, &["--list"], Exit::Ok),
        ("prog.rc", NAMED_IMPORTER, &["--list", "--json"], Exit::Ok),
        ("lib.rc", LIB_ONLY, &["--json"], Exit::Ok),
        ("lib.rc", LIB_ONLY, &["--format", "junit"], Exit::Ok),
        ("lib.rc", LIB_ONLY, &["--list", "--json"], Exit::Ok),
        ("fail.rc", FAILING_PROG, &["--json"], Exit::Diagnostics),
        (
            "fail.rc",
            FAILING_PROG,
            &["--format", "sarif"],
            Exit::Diagnostics,
        ),
        (
            "fail.rc",
            FAILING_PROG,
            &["--format", "junit"],
            Exit::Diagnostics,
        ),
        (
            "burn.rc",
            BURN_PROG,
            &["--zero-burn", "--json"],
            Exit::Diagnostics,
        ),
        (
            "burn.rc",
            BURN_PROG,
            &["--zero-burn", "--format", "sarif"],
            Exit::Diagnostics,
        ),
        ("broken.rc", BROKEN_PROG, &["--json"], Exit::Diagnostics),
        (
            "broken.rc",
            BROKEN_PROG,
            &["--format", "sarif"],
            Exit::Diagnostics,
        ),
    ];

    for &(file, body, flags, expected) in cases {
        let mut file_args = vec!["test", file];
        file_args.extend_from_slice(flags);
        let disk = recant_in(d, &file_args);
        assert_eq!(disk.code, expected, "disk {file_args:?}: {disk:?}");

        let mut stdin_args = vec!["-", "--stdin-filepath", file];
        stdin_args.extend_from_slice(flags);
        let piped = test_in(d, &stdin_args, body);
        assert_eq!(
            piped.code,
            Some(expected as i32),
            "stdin {stdin_args:?}: {}",
            piped.show()
        );
        assert_eq!(piped.out, disk.out, "stdout mismatch for {stdin_args:?}");
        assert_eq!(piped.err, disk.err, "stderr mismatch for {stdin_args:?}");
    }

    let eq = test_in(
        d,
        &["--stdin-filepath=prog.rc", "--engine=both", "--json", "-"],
        NAMED_IMPORTER,
    );
    let space = test_in(
        d,
        &[
            "--stdin-filepath",
            "prog.rc",
            "--engine",
            "both",
            "--json",
            "-",
        ],
        NAMED_IMPORTER,
    );
    assert_eq!(eq.ok(), space.ok());
}

#[test]
fn stdin_bare_dash_formats_lists_and_dash_symlink_isolation() {
    let tree = Tree::new("bare", &[("target.rc", BROKEN_PROG)]);
    let d = tree.path();

    #[cfg(unix)]
    std::os::unix::fs::symlink(d.join("target.rc"), d.join("-")).expect("symlink ./-");

    let human = test_in(d, &["-", "--engine", "both", "--opt"], SIMPLE_PROG);
    assert!(
        human.ok().contains("PASS -  2/2 vectors"),
        "{}",
        human.show()
    );

    let json = test_in(d, &["-", "--json"], SIMPLE_PROG);
    assert!(
        json.ok()
            .contains("\"path\":\"-\",\"kind\":\"program\",\"passed\":true"),
        "{}",
        json.show()
    );

    let sarif = test_in(d, &["-", "--format", "sarif"], FAILING_PROG);
    assert_eq!(
        sarif.code,
        Some(Exit::Diagnostics as i32),
        "{}",
        sarif.show()
    );
    assert!(sarif.out.contains("\"uri\":\"-\""), "{}", sarif.show());

    let junit = test_in(d, &["-", "--format", "junit"], SIMPLE_PROG);
    assert!(
        junit.ok().contains("name=\"-\"></testcase>"),
        "{}",
        junit.show()
    );

    let list = test_in(d, &["-", "--list", "--json"], SIMPLE_PROG);
    assert!(
        list.ok()
            .contains("\"path\":\"-\",\"kind\":\"program\",\"vectors\":2"),
        "{}",
        list.show()
    );

    let doc_src = "\
//! Bare stdin doc.
edition \"2027\"
/// State.
x: u32
/// Run.
///
/// ```recant
/// // run: [1] -> [2]
/// edition \"2027\"
/// x: u32
/// fn main() { x += 1 }
/// ```
fn main() { x += 1 }
";
    let doc_list = test_in(d, &["-", "--doc", "--list", "--json"], doc_src);
    assert!(
        doc_list.ok().contains("\"file\":\"-\""),
        "{}",
        doc_list.show()
    );
    let doc_run = test_in(d, &["-", "--doc", "--json"], doc_src);
    assert!(
        doc_run.ok().contains("\"doctests_passed\":1"),
        "{}",
        doc_run.show()
    );

    let dot_flag = test_in(
        d,
        &["-", "--stdin-filepath", "./--json", "--json"],
        SIMPLE_PROG,
    );
    assert!(
        dot_flag.ok().contains("\"path\":\"./--json\""),
        "{}",
        dot_flag.show()
    );
}

#[test]
fn stdin_doc_tests_parity_imports_and_compile_fail() {
    let tree = Tree::new(
        "doc",
        &[
            (
                "recant.toml",
                "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[dependencies]\npkg = { path = \"vendor/pkg\" }\n",
            ),
            (
                "vendor/pkg/recant.toml",
                "[package]\nname = \"pkg\"\nversion = \"0.1.0\"\n",
            ),
            ("vendor/pkg/helper.rc", PKG_HELPER),
            ("lib.rc", LIB_ONLY),
            ("doc_prog.rc", DOC_PROG),
            ("pkg_prog.rc", PKG_IMPORTER),
            ("burn_fail.rc", DOC_BURN_AND_FAIL),
        ],
    );
    let d = tree.path();

    let cases: &[(&str, &str, &[&str], Exit)] = &[
        ("doc_prog.rc", DOC_PROG, &["--doc"], Exit::Ok),
        ("doc_prog.rc", DOC_PROG, &["--doc", "--json"], Exit::Ok),
        (
            "doc_prog.rc",
            DOC_PROG,
            &["--doc", "--format", "sarif"],
            Exit::Ok,
        ),
        (
            "doc_prog.rc",
            DOC_PROG,
            &["--doc", "--format", "junit"],
            Exit::Ok,
        ),
        (
            "doc_prog.rc",
            DOC_PROG,
            &["--doc", "--list", "--json"],
            Exit::Ok,
        ),
        (
            "pkg_prog.rc",
            PKG_IMPORTER,
            &["--doc", "--opt", "--json"],
            Exit::Ok,
        ),
        (
            "burn_fail.rc",
            DOC_BURN_AND_FAIL,
            &["--doc", "--zero-burn", "--json"],
            Exit::Diagnostics,
        ),
        (
            "burn_fail.rc",
            DOC_BURN_AND_FAIL,
            &["--doc", "--zero-burn", "-x", "--json"],
            Exit::Diagnostics,
        ),
        (
            "burn_fail.rc",
            DOC_BURN_AND_FAIL,
            &["--doc", "--format", "sarif"],
            Exit::Diagnostics,
        ),
    ];

    for &(file, body, flags, expected) in cases {
        let mut file_args = vec!["test", file];
        file_args.extend_from_slice(flags);
        let disk = recant_in(d, &file_args);
        assert_eq!(disk.code, expected, "disk {file_args:?}: {disk:?}");

        let mut stdin_args = vec!["-", "--stdin-filepath", file];
        stdin_args.extend_from_slice(flags);
        let piped = test_in(d, &stdin_args, body);
        assert_eq!(
            piped.code,
            Some(expected as i32),
            "stdin {stdin_args:?}: {}",
            piped.show()
        );
        assert_eq!(piped.out, disk.out, "stdout mismatch for {stdin_args:?}");
        assert_eq!(piped.err, disk.err, "stderr mismatch for {stdin_args:?}");
    }

    let unsaved_pkg = test_in(
        d,
        &[
            "-",
            "--stdin-filepath",
            "src/unsaved_doc.rc",
            "--doc",
            "--json",
        ],
        PKG_IMPORTER,
    );
    assert!(
        unsaved_pkg.ok().contains("\"file\":\"src/unsaved_doc.rc\"")
            && unsaved_pkg.out.contains("\"doctests_passed\":1"),
        "{}",
        unsaved_pkg.show()
    );
}

#[test]
fn stdin_budgets_params_and_prove_parity() {
    let tree = Tree::new(
        "budgets",
        &[
            (
                "recant.toml",
                "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[energy]\nbudgets = \"energy.budgets\"\n",
            ),
            (
                "energy.budgets",
                "sub/prog.rc main data<=10\nsub/tight.rc main data<=0\nsub/virtual.rc main data<=0\n",
            ),
            ("sub/prog.rc", SIMPLE_PROG),
            ("sub/tight.rc", SIMPLE_PROG),
            ("sub/lib.rc", LIB_ONLY),
            ("lib.budgets", "sub/lib.rc add_step data<=10\n"),
            ("bare.budgets", "- main data<=0\n"),
        ],
    );
    let d = tree.path();

    for &(file, expected) in &[
        ("sub/prog.rc", Exit::Ok),
        ("sub/tight.rc", Exit::Diagnostics),
    ] {
        let disk = recant_in(d, &["test", file, "--json"]);
        let piped = test_in(d, &["-", "--stdin-filepath", file, "--json"], SIMPLE_PROG);
        assert_eq!(disk.code, expected, "{disk:?}");
        assert_eq!(piped.code, Some(expected as i32), "{}", piped.show());
        assert_eq!(piped.out, disk.out, "budget parity mismatch for {file}");
        assert_eq!(piped.err, disk.err, "budget stderr mismatch for {file}");
    }

    let dotdot_virtual = test_in(
        d,
        &[
            "-",
            "--stdin-filepath",
            "sub/nested/../virtual.rc",
            "--json",
        ],
        SIMPLE_PROG,
    );
    assert_eq!(
        dotdot_virtual.code,
        Some(Exit::Diagnostics as i32),
        "{}",
        dotdot_virtual.show()
    );
    assert!(
        dotdot_virtual.out.contains("R-NRG-003")
            && dotdot_virtual
                .out
                .contains("\"program\":\"sub/virtual.rc\""),
        "{}",
        dotdot_virtual.show()
    );
    assert!(
        !dotdot_virtual.err.contains("checks nothing"),
        "unsaved virtual target should not warn unmatched: {}",
        dotdot_virtual.show()
    );

    let bare_budget = test_in(
        d,
        &["-", "--budgets", "bare.budgets", "--json"],
        SIMPLE_PROG,
    );
    assert_eq!(
        bare_budget.code,
        Some(Exit::Diagnostics as i32),
        "{}",
        bare_budget.show()
    );
    assert!(
        bare_budget.out.contains("R-NRG-003") && bare_budget.out.contains("\"program\":\"-\""),
        "{}",
        bare_budget.show()
    );

    let lib_budget_disk = recant_in(
        d,
        &["test", "sub/lib.rc", "--budgets", "lib.budgets", "--json"],
    );
    let lib_budget_stdin = test_in(
        d,
        &[
            "-",
            "--stdin-filepath",
            "sub/lib.rc",
            "--budgets",
            "lib.budgets",
            "--json",
        ],
        LIB_ONLY,
    );
    assert_eq!(lib_budget_disk.code, Exit::Diagnostics);
    assert_eq!(lib_budget_stdin.code, Some(Exit::Diagnostics as i32));
    assert_eq!(lib_budget_stdin.out, lib_budget_disk.out);

    let prove_disk = recant_in(d, &["test", "sub/prog.rc", "--prove", "--json"]);
    let prove_stdin = test_in(
        d,
        &["-", "--stdin-filepath", "sub/prog.rc", "--prove", "--json"],
        SIMPLE_PROG,
    );
    assert_eq!(prove_disk.code, Exit::Ok, "{prove_disk:?}");
    assert_eq!(
        prove_stdin.code,
        Some(Exit::Ok as i32),
        "{}",
        prove_stdin.show()
    );
    assert_eq!(prove_stdin.out, prove_disk.out);
    assert_eq!(prove_stdin.err, prove_disk.err);

    let mixed_virtual = test_in(
        d,
        &[
            "sub/prog.rc",
            "-",
            "--stdin-filepath",
            "sub/virtual.rc",
            "--json",
        ],
        SIMPLE_PROG,
    );
    assert_eq!(
        mixed_virtual.code,
        Some(Exit::Diagnostics as i32),
        "{}",
        mixed_virtual.show()
    );
    assert!(
        mixed_virtual.err.is_empty(),
        "mixed disk + unsaved stdin suite should not emit false unmatched warning: {}",
        mixed_virtual.show()
    );
}

#[test]
fn stdin_mixed_disk_overlay_symlinks_packages_and_filter() {
    let tree = Tree::new(
        "mixed",
        &[
            (
                "recant.toml",
                "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[dependencies]\npkg = { path = \"vendor/pkg\" }\n",
            ),
            (
                "vendor/pkg/recant.toml",
                "[package]\nname = \"pkg\"\nversion = \"0.1.0\"\n",
            ),
            ("dir/a.rc", SIMPLE_PROG),
            (
                "dir/lib.rc",
                "edition \"2027\"\nconst STEP: u32 = 1\nstruct Pair { a: u32, b: u32 }\n",
            ),
            ("dir/main.rc", NAMED_IMPORTER),
            ("real/target.rc", FAILING_PROG),
            ("base.rc", "edition \"2027\"\nconst BASE: u32 = 9\n"),
            (
                "pkg_consumer_root.rc",
                "// run: [1] -> [8]\nedition \"2027\"\nimport \"pkg/unsaved_root.rc\" as U\nx: u32\nfn main() { x += U::K }\n",
            ),
            (
                "pkg_consumer_src.rc",
                "// run: [1] -> [10]\nedition \"2027\"\nimport \"pkg/unsaved_src.rc\" as U\nx: u32\nfn main() { x += U::K }\n",
            ),
        ],
    );
    let d = tree.path();

    let added = test_in(
        d,
        &["dir/a.rc", "-", "--stdin-filepath", "dir/new.rc", "--json"],
        SIMPLE_PROG,
    );
    assert!(
        added.ok().contains("\"files_total\":2")
            && added.out.contains("\"path\":\"dir/a.rc\"")
            && added.out.contains("\"path\":\"dir/new.rc\""),
        "{}",
        added.show()
    );

    let replaced_lib = test_in(
        d,
        &[
            "dir",
            "-",
            "--stdin-filepath",
            "dir/lib.rc",
            "--filter",
            "main.rc",
            "--json",
        ],
        LIB_ONLY,
    );
    assert!(
        replaced_lib.ok().contains("\"files_total\":1")
            && replaced_lib.out.contains("\"path\":\"dir/main.rc\"")
            && replaced_lib.out.contains("\"vectors_passed\":1"),
        "filtered-out stdin library should still overlay disk consumer: {}",
        replaced_lib.show()
    );

    let pkg_root = test_in(
        d,
        &[
            "pkg_consumer_root.rc",
            "-",
            "--stdin-filepath",
            "vendor/pkg/unsaved_root.rc",
            "--filter",
            "pkg_consumer_root.rc",
            "--json",
        ],
        "edition \"2027\"\nconst K: u32 = 7\n",
    );
    assert!(
        pkg_root.ok().contains("\"files_total\":1")
            && pkg_root.out.contains("\"vectors_passed\":1"),
        "{}",
        pkg_root.show()
    );

    let pkg_src = test_in(
        d,
        &[
            "pkg_consumer_src.rc",
            "-",
            "--stdin-filepath",
            "vendor/pkg/src/unsaved_src.rc",
            "--filter",
            "pkg_consumer_src.rc",
            "--json",
        ],
        "edition \"2027\"\nconst K: u32 = 9\n",
    );
    assert!(
        pkg_src.ok().contains("\"files_total\":1") && pkg_src.out.contains("\"vectors_passed\":1"),
        "{}",
        pkg_src.show()
    );

    let below_unsaved = test_in(
        d,
        &["-", "--stdin-filepath", "alias/new/virtual.rc", "--json"],
        "// run: [1] -> [10]\nedition \"2027\"\nimport \"../../base.rc\" as B\nx: u32\nfn main() { x += B::BASE }\n",
    );
    assert!(
        below_unsaved.ok().contains("\"vectors_passed\":1"),
        "{}",
        below_unsaved.show()
    );

    #[cfg(unix)]
    {
        fs::create_dir_all(d.join("sym")).expect("create sym dir");
        std::os::unix::fs::symlink(d.join("real/target.rc"), d.join("sym/link.rc"))
            .expect("create symlink");
        std::os::unix::fs::symlink(d.join("real/missing.rc"), d.join("sym/dangling.rc"))
            .expect("create dangling symlink");

        let sym_override = test_in(
            d,
            &[
                "real/target.rc",
                "sym/link.rc",
                "-",
                "--stdin-filepath",
                "sym/link.rc",
                "--json",
            ],
            SIMPLE_PROG,
        );
        assert!(
            sym_override.ok().contains("\"files_total\":1")
                && sym_override.out.contains("\"path\":\"sym/link.rc\""),
            "symlink override should deduplicate against real target and keep public label: {}",
            sym_override.show()
        );

        let dangling_override = test_in(
            d,
            &[
                "sym",
                "-",
                "--stdin-filepath",
                "sym/dangling.rc",
                "--filter",
                "dangling.rc",
                "--json",
            ],
            SIMPLE_PROG,
        );
        assert!(
            dangling_override.ok().contains("\"files_total\":1")
                && dangling_override
                    .out
                    .contains("\"path\":\"sym/dangling.rc\""),
            "dangling symlink inside walked dir should be cleanly replaced by stdin: {}",
            dangling_override.show()
        );
    }
}

#[test]
fn stdin_fail_fast_standard_and_doc_with_bad_manifest() {
    let tree = Tree::new(
        "failfast",
        &[
            ("bad/recant.toml", "[unknown]\n"),
            ("bad/a.rc", SIMPLE_PROG),
            (
                "ok/recant.toml",
                "[package]\nname = \"ok\"\nversion = \"0.1.0\"\n",
            ),
        ],
    );
    let d = tree.path();

    let blocked = test_open_pipe(
        d,
        &[
            "bad/a.rc",
            "-",
            "--stdin-filepath",
            "ok/b.rc",
            "-x",
            "--json",
        ],
    );
    assert_eq!(
        blocked.code,
        Some(Exit::Diagnostics as i32),
        "{}",
        blocked.show()
    );
    assert!(
        blocked.out.contains("\"files_total\":1")
            && blocked.out.contains("\"path\":\"bad/a.rc\"")
            && blocked.out.contains("unknown table"),
        "standard -x should stop at earlier manifest error without reading stdin: {}",
        blocked.show()
    );

    let doc_src = "\
//! Doc test.
edition \"2027\"
/// State.
x: u32
/// Run.
///
/// ```recant
/// // run: [1] -> [2]
/// edition \"2027\"
/// x: u32
/// fn main() { x += 1 }
/// ```
fn main() { x += 1 }
";
    let doc_ff = test_in(
        d,
        &[
            "bad/a.rc",
            "-",
            "--stdin-filepath",
            "ok/b.rc",
            "--doc",
            "-x",
            "--json",
        ],
        doc_src,
    );
    assert_eq!(
        doc_ff.code,
        Some(Exit::Diagnostics as i32),
        "{}",
        doc_ff.show()
    );
    assert!(
        doc_ff.out.contains("\"doctests_passed\":1") && doc_ff.out.contains("unknown table"),
        "--doc -x should still read stdin and run ok/b.rc doc-tests after bad/a.rc manifest error: {}",
        doc_ff.show()
    );
}

#[cfg(unix)]
#[test]
fn stdin_single_open_manifest_fifo_bounded() {
    let tree = Tree::new(
        "fifo",
        &[
            ("lib.rc", LIB_ONLY),
            ("a.rc", NAMED_IMPORTER),
            ("b.rc", DOC_PROG),
            ("energy.budgets", "a.rc main data<=100\n"),
        ],
    );
    let d = tree.path();
    let fifo = d.join("recant.toml");
    let mk = Command::new("mkfifo")
        .arg(&fifo)
        .status()
        .expect("run mkfifo");
    assert!(mk.success(), "mkfifo failed");

    let manifest_text = "[package]\nname = \"fifo\"\nversion = \"0.1.0\"\n\n[energy]\nbudgets = \"energy.budgets\"\n";

    let run_once = |args: &[&str], stdin: &str| {
        let fifo_writer = fifo.clone();
        let writer = std::thread::spawn(move || {
            let mut file = fs::OpenOptions::new()
                .write(true)
                .open(&fifo_writer)
                .expect("open fifo for write");
            file.write_all(manifest_text.as_bytes())
                .expect("write manifest once");
        });
        let res = test_in(d, args, stdin);
        writer.join().expect("fifo writer finished cleanly");
        res
    };

    let standard = run_once(
        &["a.rc", "-", "--stdin-filepath", "virtual.rc", "--json"],
        NAMED_IMPORTER,
    );
    assert!(
        standard.ok().contains("\"files_total\":2") && standard.out.contains("\"passed\":true"),
        "standard run must open recant.toml only once: {}",
        standard.show()
    );

    let doc_run = run_once(
        &[
            "b.rc",
            "-",
            "--stdin-filepath",
            "vdoc.rc",
            "--doc",
            "--json",
        ],
        DOC_PROG,
    );
    assert!(
        doc_run.ok().contains("\"doctests_passed\":6") && doc_run.out.contains("\"passed\":true"),
        "doc run with multiple compile_fail fences must open recant.toml only once: {}",
        doc_run.show()
    );
}

#[test]
fn stdin_open_pipe_errors_invalid_utf8_and_literal_dash() {
    let tree = Tree::new(
        "errors",
        &[
            ("dir/a.rc", SIMPLE_PROG),
            ("bad/recant.toml", "[unknown]\n"),
            ("one.params", "forward 1.0\n"),
        ],
    );
    let d = tree.path();

    let usage_cases: &[(&[&str], &str)] = &[
        (&["-", "-"], "recant: stdin `-` cannot be given twice"),
        (
            &["--stdin-filepath", "a.rc"],
            "recant: --stdin-filepath requires stdin `-`",
        ),
        (
            &["-", "--stdin-filepath"],
            "recant: `--stdin-filepath` needs a value",
        ),
        (
            &["-", "--stdin-filepath", ""],
            "recant: --stdin-filepath needs a non-empty file path",
        ),
        (
            &["-", "--stdin-filepath="],
            "recant: --stdin-filepath needs a non-empty file path",
        ),
        (
            &["-", "--stdin-filepath", "--json"],
            "recant: `--stdin-filepath` needs a value",
        ),
        (
            &["-", "--stdin-filepath=-x.rc"],
            "recant: `--stdin-filepath` needs a value",
        ),
        (
            &["--stdin-filepath", "-"],
            "recant: `--stdin-filepath` needs a value",
        ),
        (
            &["-", "--stdin-filepath", "."],
            "recant: --stdin-filepath needs a non-empty file path",
        ),
        (
            &["-", "--stdin-filepath", ".."],
            "recant: --stdin-filepath needs a non-empty file path",
        ),
        (
            &["-", "--stdin-filepath", "dir/"],
            "recant: --stdin-filepath needs a non-empty file path",
        ),
        (
            &["-", "--stdin-filepath", "dir/."],
            "recant: --stdin-filepath needs a non-empty file path",
        ),
        (
            &["-", "--stdin-filepath", "dir/.."],
            "recant: --stdin-filepath needs a non-empty file path",
        ),
        (
            &["-", "--stdin-filepath", "a.rc", "--stdin-filepath", "b.rc"],
            "recant: `--stdin-filepath` is given twice",
        ),
        (
            &["-", "--stdin-filepath", "dir"],
            "recant: dir: expected a file path, found a directory",
        ),
        (
            &["-", "--doc", "--prove"],
            "recant: `--doc` cannot be combined with `--prove`",
        ),
        (
            &["-", "--doc", "--budgets", "b.budgets"],
            "recant: `--doc` cannot be combined with `--budgets`",
        ),
        (
            &["-", "--doc", "--params", "one.params"],
            "recant: `--doc` cannot be combined with `--params`",
        ),
        (
            &["-", "--list", "--format", "sarif"],
            "recant: `--list` prints human or JSON output only",
        ),
        (
            &["-", "--list", "--format", "junit"],
            "recant: `--list` prints human or JSON output only",
        ),
        (
            &["-", "--params", "one.params"],
            "recant: `--params` needs --budgets",
        ),
        (
            &[
                "-",
                "--stdin-filepath",
                "bad/a.rc",
                "--params",
                "one.params",
            ],
            "recant: `--params` needs --budgets",
        ),
    ];

    for &(args, prefix) in usage_cases {
        test_open_pipe(d, args).says(Exit::Usage, prefix);
    }

    let bad_manifest = test_open_pipe(d, &["-", "--stdin-filepath", "bad/a.rc", "--json"]);
    assert_eq!(
        bad_manifest.code,
        Some(Exit::Diagnostics as i32),
        "{}",
        bad_manifest.show()
    );
    assert!(
        bad_manifest.out.contains("unknown table"),
        "{}",
        bad_manifest.show()
    );

    let bad_doc_manifest =
        test_open_pipe(d, &["-", "--stdin-filepath", "bad/a.rc", "--doc", "--json"]);
    assert_eq!(
        bad_doc_manifest.code,
        Some(Exit::Diagnostics as i32),
        "{}",
        bad_doc_manifest.show()
    );
    assert!(
        bad_doc_manifest.out.contains("unknown table"),
        "{}",
        bad_doc_manifest.show()
    );

    let nomatch = test_open_pipe(d, &["-", "--filter", "nomatch", "--json"]);
    assert_eq!(
        nomatch.code,
        Some(Exit::Diagnostics as i32),
        "{}",
        nomatch.show()
    );
    assert!(
        nomatch.out.contains("no .rc files matched"),
        "{}",
        nomatch.show()
    );

    let list_filtered = test_open_pipe(
        d,
        &[
            "dir/a.rc",
            "-",
            "--stdin-filepath",
            "dir/lib.rc",
            "--list",
            "--filter",
            "a.rc",
            "--json",
        ],
    );
    assert!(
        list_filtered.ok().contains("\"files_total\":1")
            && list_filtered.out.contains("\"path\":\"dir/a.rc\""),
        "--list should not block on filtered-out stdin: {}",
        list_filtered.show()
    );

    let literal_missing = test_open_pipe(d, &["--", "-", "--json"]);
    assert_eq!(
        literal_missing.code,
        Some(Exit::Diagnostics as i32),
        "{}",
        literal_missing.show()
    );

    fs::write(d.join("-"), SIMPLE_PROG).expect("write literal - file");
    let literal_present = test_open_pipe(d, &["--", "-", "--json"]);
    assert_eq!(
        literal_present.code,
        Some(Exit::Diagnostics as i32),
        "literal `-` has no .rc extension and is rejected by walk without reading stdin: {}",
        literal_present.show()
    );
    assert!(
        literal_present
            .out
            .contains("expected a .rc file or directory"),
        "{}",
        literal_present.show()
    );

    test_bytes(d, &["-"], INVALID_UTF8).says(Exit::Io, "recant: stdin:");
    test_bytes(d, &["-", "--stdin-filepath", "dir/v.rc"], INVALID_UTF8)
        .says(Exit::Io, "recant: dir/v.rc (stdin):");
}

#[test]
fn stdin_help_completions_and_man() {
    let tree = Tree::new("help", &[]);
    let d = tree.path();

    for args in [&["--help"][..], &["test", "--help"], &["test", "-h"]] {
        let r = recant_in(d, args);
        assert_eq!(r.code, Exit::Ok, "{args:?}: {r:?}");
        assert!(r.out.contains("--stdin-filepath PATH"), "{args:?}");
        assert!(
            r.out
                .contains("- reads one source from stdin (once, after files)"),
            "{args:?}"
        );
    }

    let bash = recant_in(d, &["completions", "bash"]);
    assert_eq!(bash.code, Exit::Ok);
    let bash_test = bash
        .out
        .split("    test)\n")
        .nth(1)
        .and_then(|s| s.split("\n      ;;\n").next())
        .expect("bash test branch");
    assert!(
        bash_test.contains("--stdin-filepath)")
            && bash_test.contains("compgen -W \"--stdin-filepath "),
        "{bash_test}"
    );

    let zsh = recant_in(d, &["completions", "zsh"]);
    assert_eq!(zsh.code, Exit::Ok);
    let zsh_test = zsh
        .out
        .split("  test)\n")
        .nth(1)
        .and_then(|s| s.split(";;").next())
        .expect("zsh test branch");
    assert!(zsh_test.contains("--stdin-filepath"), "{zsh_test}");

    let fish = recant_in(d, &["completions", "fish"]);
    assert_eq!(fish.code, Exit::Ok);
    assert!(
        fish.out
            .contains("__fish_seen_subcommand_from test' -l stdin-filepath"),
        "{}",
        fish.out
    );

    let man = recant_in(d, &["man", "recant"]);
    assert_eq!(man.code, Exit::Ok);
    assert!(
        man.out
            .contains("tests, lists or doc-tests one source\nfrom standard input"),
        "{}",
        man.out
    );
}
