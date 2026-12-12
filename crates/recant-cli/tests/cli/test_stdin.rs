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
    let doc_ff_open = test_open_pipe(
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
    );
    assert_eq!(
        doc_ff_open.code,
        Some(Exit::Diagnostics as i32),
        "{}",
        doc_ff_open.show()
    );
    assert!(
        doc_ff_open.out.contains("\"doctests_total\":0")
            && doc_ff_open.out.contains("unknown table"),
        "--doc -x should stop at earlier manifest error without reading stdin: {}",
        doc_ff_open.show()
    );

    let doc_no_ff = test_in(
        d,
        &[
            "bad/a.rc",
            "-",
            "--stdin-filepath",
            "ok/b.rc",
            "--doc",
            "--json",
        ],
        doc_src,
    );
    assert_eq!(
        doc_no_ff.code,
        Some(Exit::Diagnostics as i32),
        "{}",
        doc_no_ff.show()
    );
    assert!(
        doc_no_ff.out.contains("\"doctests_passed\":1") && doc_no_ff.out.contains("unknown table"),
        "without -x, --doc should still run ok/b.rc after bad/a.rc manifest error: {}",
        doc_no_ff.show()
    );
}

#[test]
fn stdin_r1_regressions_overlay_lazy_dash_order_params_and_single_parse() {
    let tree = Tree::new(
        "r1",
        &[
            ("lib.rc", "edition \"2027\"\nconst STEP: u32 = 1\n"),
            (
                "a.rc",
                "// run: [1] -> [3]\nedition \"2027\"\nimport \"lib.rc\" as L\nx: u32\nfn main() { x += L::STEP }\n",
            ),
            ("00.rc", "edition \"2027\"\nfn main() {}\n"),
            ("fail.rc", FAILING_PROG),
            ("doc_fail.rc", DOC_BURN_AND_FAIL),
            ("bad/recant.toml", "[unknown]\n"),
            ("bad/a.rc", SIMPLE_PROG),
            ("bad/b.rc", SIMPLE_PROG),
            ("bad/sub/d.rc", SIMPLE_PROG),
            (
                "later/recant.toml",
                "[package]\nname = \"later\"\nversion = \"0.1.0\"\n\n[energy]\nbudgets = \"b.budgets\"\n",
            ),
            ("later/b.budgets", ""),
        ],
    );
    let d = tree.path();
    let overlay = "edition \"2027\"\nconst STEP: u32 = 2\n";

    let keep_overlay = test_in(
        d,
        &[
            "-x",
            "--json",
            "a.rc",
            "bad/a.rc",
            "-",
            "--stdin-filepath",
            "lib.rc",
        ],
        overlay,
    );
    assert_eq!(
        keep_overlay.code,
        Some(Exit::Diagnostics as i32),
        "{}",
        keep_overlay.show()
    );
    assert!(
        keep_overlay
            .out
            .contains("\"path\":\"a.rc\",\"kind\":\"program\",\"passed\":true")
            && keep_overlay
                .out
                .contains("\"path\":\"bad/a.rc\",\"kind\":\"program\",\"passed\":false")
            && keep_overlay.out.contains("unknown table"),
        "-x with a later malformed manifest must still apply the stdin overlay for earlier a.rc: {}",
        keep_overlay.show()
    );

    let lazy_std_open = test_open_pipe(d, &["-x", "--json", "fail.rc", "-"]);
    assert_eq!(
        lazy_std_open.code,
        Some(Exit::Diagnostics as i32),
        "{}",
        lazy_std_open.show()
    );
    assert!(
        lazy_std_open.out.contains("\"files_total\":1")
            && lazy_std_open.out.contains("\"path\":\"fail.rc\""),
        "-x must stop on failing disk file without reading bare stdin: {}",
        lazy_std_open.show()
    );

    let lazy_std_utf8 = test_bytes(d, &["-x", "--json", "fail.rc", "-"], INVALID_UTF8);
    assert_eq!(
        lazy_std_utf8.code,
        Some(Exit::Diagnostics as i32),
        "invalid UTF-8 on unreached bare stdin must not mask disk failure: {}",
        lazy_std_utf8.show()
    );
    assert!(lazy_std_utf8.out.contains("\"path\":\"fail.rc\""));

    let lazy_doc_bad = test_open_pipe(d, &["--doc", "-x", "--json", "bad/a.rc", "-"]);
    assert_eq!(
        lazy_doc_bad.code,
        Some(Exit::Diagnostics as i32),
        "{}",
        lazy_doc_bad.show()
    );
    assert!(lazy_doc_bad.out.contains("unknown table"));

    let lazy_doc_fail = test_open_pipe(d, &["--doc", "-x", "--json", "doc_fail.rc", "-"]);
    assert_eq!(
        lazy_doc_fail.code,
        Some(Exit::Diagnostics as i32),
        "{}",
        lazy_doc_fail.show()
    );
    assert!(
        lazy_doc_fail.out.contains("\"doctests_failed\":1"),
        "--doc -x must stop on failing disk doc-test without reading bare stdin: {}",
        lazy_doc_fail.show()
    );

    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(d.join("00.rc"), d.join("link.rc")).expect("symlink link.rc");
        let sym_order = test_in(
            d,
            &[
                "-x",
                "--json",
                "00.rc",
                "fail.rc",
                "-",
                "--stdin-filepath",
                "link.rc",
            ],
            FAILING_PROG,
        );
        assert_eq!(
            sym_order.code,
            Some(Exit::Diagnostics as i32),
            "{}",
            sym_order.show()
        );
        assert!(
            sym_order.out.contains("\"files_total\":1")
                && sym_order.out.contains("\"path\":\"fail.rc\""),
            "symlink override must stay after disk files rather than taking target slot: {}",
            sym_order.show()
        );
    }

    let params_path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../recant-energy/params/stage2_1mhz.params");
    let params_arg = params_path.to_str().expect("utf-8 params path");
    let valid_params_ff = test_in(
        d,
        &[
            "-x",
            "--json",
            "fail.rc",
            "-",
            "--stdin-filepath",
            "later/c.rc",
            "--params",
            params_arg,
        ],
        SIMPLE_PROG,
    );
    assert_eq!(
        valid_params_ff.code,
        Some(Exit::Diagnostics as i32),
        "{}",
        valid_params_ff.show()
    );
    assert!(
        valid_params_ff
            .out
            .contains("\"schema\":\"recant.test.v1\"")
            && valid_params_ff.out.contains("\"path\":\"fail.rc\""),
        "-x stopping before manifest-budgeted source must preserve JSON failure report: {}",
        valid_params_ff.show()
    );

    let meter_path = d.join("meter.json");
    let mut child = Command::new(env!("CARGO_BIN_EXE_recant"))
        .current_dir(d)
        .env("RECANT_METER_OUT", &meter_path)
        .args(["test", "-", "--json"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("run recant test with meter");
    let mut pipe = child.stdin.take().expect("piped stdin");
    pipe.write_all(LIB_ONLY.as_bytes()).expect("write library");
    drop(pipe);
    let meter_res = wait_bounded(
        Reap(Some(child)),
        Instant::now() + Duration::from_secs(30),
        "library single-parse meter",
    );
    assert!(
        meter_res.ok().contains("\"kind\":\"library\""),
        "{}",
        meter_res.show()
    );
    let meter_text = fs::read_to_string(&meter_path).expect("read meter file");
    let stub_len = "\nfn main() {}\n".len();
    let expected_bytes = LIB_ONLY.len() + stub_len;
    assert!(
        meter_text
            .lines()
            .any(|line| line == format!("Parse {expected_bytes}")),
        "valid stdin library must be parsed once (`Parse {expected_bytes}`), not twice:\n{meter_text}"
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
        let writer = std::thread::spawn(recant_meter::carry(move || {
            let mut file = fs::OpenOptions::new()
                .write(true)
                .open(&fifo_writer)
                .expect("open fifo for write");
            file.write_all(manifest_text.as_bytes())
                .expect("write manifest once");
        }));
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
        (
            &["--list", "--params", "one.params", "-"],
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

    let bad_list_manifest = test_open_pipe(
        d,
        &["--list", "-", "--stdin-filepath", "bad/a.rc", "--json"],
    );
    assert_eq!(
        bad_list_manifest.code,
        Some(Exit::Diagnostics as i32),
        "{}",
        bad_list_manifest.show()
    );
    assert!(
        bad_list_manifest.out.contains("unknown table"),
        "--list must reject malformed manifest before reading stdin: {}",
        bad_list_manifest.show()
    );

    let bad_doc_list_manifest = test_open_pipe(
        d,
        &[
            "--doc",
            "--list",
            "-",
            "--stdin-filepath",
            "bad/a.rc",
            "--json",
        ],
    );
    assert_eq!(
        bad_doc_list_manifest.code,
        Some(Exit::Diagnostics as i32),
        "{}",
        bad_doc_list_manifest.show()
    );
    assert!(
        bad_doc_list_manifest.out.contains("unknown table"),
        "--doc --list must reject malformed manifest before reading stdin: {}",
        bad_doc_list_manifest.show()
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

    let literal_missing = test_open_pipe(d, &["--json", "--", "-"]);
    assert_eq!(
        literal_missing.code,
        Some(Exit::Diagnostics as i32),
        "{}",
        literal_missing.show()
    );

    fs::write(d.join("-"), SIMPLE_PROG).expect("write literal - file");
    let literal_present = test_open_pipe(d, &["--json", "--", "-"]);
    assert!(
        literal_present
            .ok()
            .contains("\"path\":\"-\",\"kind\":\"program\",\"passed\":true")
            && literal_present.out.contains("\"vectors_passed\":2"),
        "literal `-- -` must run existing valid file named `-` without reading stdin: {}",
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
fn test_cache_rejects_invalid_import_paths_and_reuses_bad_manifests_and_imports() {
    let helper = "edition \"2027\"\nconst STEP: u32 = 2\n";
    let tree = Tree::new(
        "test-cache-paths",
        &[
            ("helper.rc", helper),
            (
                "a.rc",
                "// run: [1] -> [3]\nedition \"2027\"\nimport \"helper.rc\" as H\nx: u32\nfn main() { x += H::STEP }\n",
            ),
            (
                "b_missing.rc",
                "// run: [1] -> [3]\nedition \"2027\"\nimport \"./missing/../helper.rc\" as H\nx: u32\nfn main() { x += H::STEP }\n",
            ),
            (
                "b_dot.rc",
                "// run: [1] -> [3]\nedition \"2027\"\nimport \"helper.rc/.\" as H\nx: u32\nfn main() { x += H::STEP }\n",
            ),
        ],
    );

    for bad in ["b_missing.rc", "b_dot.rc"] {
        let disk_res = test_in(tree.path(), &["--json", "a.rc", bad], "");
        assert_eq!(
            disk_res.code,
            Some(Exit::Diagnostics as i32),
            "disk {bad}: {}",
            disk_res.show()
        );
        assert!(
            disk_res
                .out
                .contains("\"path\":\"a.rc\",\"kind\":\"program\",\"passed\":true")
                && disk_res.out.contains(&format!(
                    "\"path\":\"{bad}\",\"kind\":\"program\",\"passed\":false"
                ))
                && disk_res.out.contains("R-WF-025"),
            "disk {bad}: {}",
            disk_res.show()
        );

        let virt_res = test_in(
            tree.path(),
            &["--json", bad, "-", "--stdin-filepath", "helper.rc"],
            helper,
        );
        assert_eq!(
            virt_res.code,
            Some(Exit::Diagnostics as i32),
            "virtual {bad}: {}",
            virt_res.show()
        );
        assert!(
            virt_res.out.contains(&format!(
                "\"path\":\"{bad}\",\"kind\":\"program\",\"passed\":false"
            )) && virt_res.out.contains("R-WF-025"),
            "virtual {bad}: {}",
            virt_res.show()
        );
    }

    #[cfg(unix)]
    {
        let manifest = "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2027\"\n\n[dependencies]\npkg = { path = \"vendor\" }\n";
        let vendor_manifest =
            "[package]\nname = \"pkg\"\nversion = \"0.1.0\"\nedition = \"2027\"\n";
        let leaf = "edition \"2027\"\nconst fn step() -> u32 { 1 }\n";
        let lib = "edition \"2027\"\nimport \"leaf.rc\" as leaf\nconst STEP: u32 = leaf::step()\n";
        let a_src = "// run: [1] -> [2]\nedition \"2027\"\nimport \"pkg/lib.rc\" as pkg\nx: u32\nfn main() { x += pkg::STEP }\n";
        let b_src = "// run: [4] -> [5]\nedition \"2027\"\nimport \"pkg/lib.rc\" as pkg\nx: u32\nfn main() { x += pkg::STEP }\n";

        let fifo_tree = Tree::new("test-fifo-shared", &[("a.rc", a_src), ("b.rc", b_src)]);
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
            .args(["test", "--json", "a.rc", "b.rc"])
            .current_dir(fifo_tree.path())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn recant test");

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

        let out = wait_output_bounded(child).expect("wait recant test");
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(
            out.status.code(),
            Some(Exit::Ok as i32),
            "fifo test: stdout={stdout}\nstderr={stderr}"
        );
        assert_eq!(stderr, "", "fifo test: stderr={stderr}");
        assert!(
            stdout.contains("\"files_total\":2") && stdout.contains("\"vectors_passed\":2"),
            "fifo test: stdout={stdout}"
        );

        let bad_vendor_tree = Tree::new(
            "test-fifo-bad-vendor-manifest",
            &[
                ("recant.toml", manifest),
                ("a.rc", a_src),
                ("b.rc", b_src),
                ("vendor/lib.rc", lib),
                ("vendor/leaf.rc", leaf),
            ],
        );
        let bad_vendor_m = bad_vendor_tree.path().join("vendor/recant.toml");
        mkfifo(&bad_vendor_m);
        let mut bad_vendor_child = Command::new(env!("CARGO_BIN_EXE_recant"))
            .args(["test", "--json", "a.rc", "b.rc"])
            .current_dir(bad_vendor_tree.path())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn recant test bad vendor");
        write_fifo_bounded(&bad_vendor_m, b"[broken\n", &mut bad_vendor_child)
            .expect("feed bad vendor manifest once");
        let bad_vendor_out =
            wait_output_bounded(bad_vendor_child).expect("wait recant test bad vendor");
        let bv_stdout = String::from_utf8_lossy(&bad_vendor_out.stdout);
        assert_eq!(
            bad_vendor_out.status.code(),
            Some(Exit::Diagnostics as i32),
            "bad vendor: stdout={bv_stdout}"
        );
        assert!(
            bv_stdout.contains("\"files_total\":2")
                && bv_stdout.contains("\"files_failed\":2")
                && bv_stdout.contains("R-WF-025"),
            "bad vendor: stdout={bv_stdout}"
        );

        let bad_root_tree = Tree::new(
            "test-fifo-bad-root-manifest",
            &[("sub1/a.rc", SIMPLE_PROG), ("sub2/b.rc", SIMPLE_PROG)],
        );
        let bad_root_m = bad_root_tree.path().join("recant.toml");
        mkfifo(&bad_root_m);
        let mut bad_root_child = Command::new(env!("CARGO_BIN_EXE_recant"))
            .args(["test", "--json", "sub1/a.rc", "sub2/b.rc"])
            .current_dir(bad_root_tree.path())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn recant test bad root");
        write_fifo_bounded(&bad_root_m, b"[broken\n", &mut bad_root_child)
            .expect("feed bad root manifest once");
        let bad_root_out = wait_output_bounded(bad_root_child).expect("wait recant test bad root");
        let br_stdout = String::from_utf8_lossy(&bad_root_out.stdout);
        assert_eq!(
            bad_root_out.status.code(),
            Some(Exit::Diagnostics as i32),
            "bad root: stdout={br_stdout}"
        );
        assert!(
            br_stdout.contains("\"files_total\":2") && br_stdout.contains("\"files_failed\":2"),
            "bad root: stdout={br_stdout}"
        );

        let swap_tree = Tree::new(
            "test-fifo-abs-symlink-swap",
            &[
                (
                    "a.rc",
                    "// run: [0] -> [3]\nedition \"2027\"\nimport \"shared.rc\" as shared\nx: u32\nfn main() { x += shared::OLD }\n",
                ),
                (
                    "b.rc",
                    "// run: [0] -> [7]\nedition \"2027\"\nimport \"shared.rc\" as shared\nx: u32\nfn main() { x += shared::NEW }\n",
                ),
                (
                    "shared.rc",
                    "edition \"2027\"\nimport \"gate1.rc\" as g1\nimport \"gate2.rc\" as g2\nconst OLD: u32 = g1::A + g2::B\n",
                ),
                ("new.rc", "edition \"2027\"\nconst NEW: u32 = 7\n"),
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
                "test",
                "--json",
                abs_a.to_str().expect("utf8 a"),
                abs_b.to_str().expect("utf8 b"),
            ])
            .current_dir(swap_tree.path())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn recant test swap");
        write_fifo_bounded(
            &gate1,
            b"edition \"2027\"\nconst A: u32 = 1\n",
            &mut swap_child,
        )
        .expect("feed gate1");
        fs::remove_file(&abs_shared).expect("remove shared.rc");
        std::os::unix::fs::symlink(&abs_new, &abs_shared).expect("replace shared.rc with symlink");
        write_fifo_bounded(
            &gate2,
            b"edition \"2027\"\nconst B: u32 = 2\n",
            &mut swap_child,
        )
        .expect("feed gate2");
        let swap_out = wait_output_bounded(swap_child).expect("wait recant test swap");
        let swap_stdout = String::from_utf8_lossy(&swap_out.stdout);
        let swap_stderr = String::from_utf8_lossy(&swap_out.stderr);
        assert_eq!(
            swap_out.status.code(),
            Some(Exit::Ok as i32),
            "test swap: stdout={swap_stdout}\nstderr={swap_stderr}"
        );
        assert_eq!(swap_stderr, "", "test swap: stderr={swap_stderr}");
        assert!(
            swap_stdout.contains("\"files_total\":2")
                && swap_stdout.contains("\"vectors_passed\":2"),
            "test swap: stdout={swap_stdout}"
        );
    }
}

#[test]
fn test_cache_handles_virtual_absent_dirs_pkg_markers_and_dangling_symlinks() {
    let helper = "edition \"2027\"\nconst STEP: u32 = 2\n";
    let tree = Tree::new(
        "test-virtual-absent-dir",
        &[
            ("helper.rc", helper),
            ("regular.rc", helper),
            (
                "a.rc",
                "// run: [1] -> [3]\nedition \"2027\"\nimport \"helper.rc\" as H\nx: u32\nfn main() { x += H::STEP }\n",
            ),
            (
                "single_missing.rc",
                "// run: [1] -> [5]\nedition \"2027\"\nimport \"helper.rc\" as A\nimport \"./missing/../helper.rc\" as B\nx: u32\nfn main() { x += A::STEP + B::STEP }\n",
            ),
            (
                "single_dot.rc",
                "// run: [1] -> [5]\nedition \"2027\"\nimport \"helper.rc\" as A\nimport \"helper.rc/.\" as B\nx: u32\nfn main() { x += A::STEP + B::STEP }\n",
            ),
        ],
    );

    let ok_virt = test_in(
        tree.path(),
        &[
            "--json",
            "a.rc",
            "-",
            "--stdin-filepath",
            "dir/new/virtual.rc",
        ],
        "// run: [1] -> [3]\nedition \"2027\"\nimport \"../../helper.rc\" as H\nx: u32\nfn main() { x += H::STEP }\n",
    );
    assert_eq!(ok_virt.code, Some(Exit::Ok as i32), "{}", ok_virt.show());
    assert!(
        ok_virt.out.contains("\"vectors_passed\":2"),
        "{}",
        ok_virt.show()
    );

    for bad_import in [
        "../../missing/../helper.rc",
        "../../regular.rc/../helper.rc",
        "../../helper.rc/.",
    ] {
        let src = format!(
            "// run: [1] -> [3]\nedition \"2027\"\nimport \"{bad_import}\" as H\nx: u32\nfn main() {{ x += H::STEP }}\n"
        );
        let res = test_in(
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
        assert_eq!(
            res.code,
            Some(Exit::Diagnostics as i32),
            "{bad_import}: {}",
            res.show()
        );
        assert!(
            res.out
                .contains("\"path\":\"dir/new/virtual.rc\",\"kind\":\"program\",\"passed\":false")
                && res.out.contains("R-WF-025"),
            "{bad_import}: {}",
            res.show()
        );
    }

    for single in ["single_missing.rc", "single_dot.rc"] {
        let res = test_in(tree.path(), &["--json", single], "");
        assert_eq!(
            res.code,
            Some(Exit::Diagnostics as i32),
            "{single}: {}",
            res.show()
        );
        assert!(res.out.contains("R-WF-025"), "{single}: {}", res.show());
    }

    let pkg_manifest = "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2027\"\n\n[dependencies]\npkg = { path = \"vendor\" }\n";
    let pkg_tree = Tree::new(
        "test-pkg-virtual-dir-marker",
        &[
            ("recant.toml", pkg_manifest),
            (
                "ok.rc",
                "// run: [1] -> [3]\nedition \"2027\"\nimport \"pkg/lib.rc\" as L\nx: u32\nfn main() { x += L::STEP }\n",
            ),
            (
                "bad_dot.rc",
                "// run: [1] -> [3]\nedition \"2027\"\nimport \"pkg/lib.rc/.\" as L\nx: u32\nfn main() { x += L::STEP }\n",
            ),
            (
                "bad_slash.rc",
                "// run: [1] -> [3]\nedition \"2027\"\nimport \"pkg/lib.rc/\" as L\nx: u32\nfn main() { x += L::STEP }\n",
            ),
        ],
    );
    fs::create_dir_all(pkg_tree.path().join("vendor")).expect("vendor dir");
    let pkg_ok = test_in(
        pkg_tree.path(),
        &["--json", "ok.rc", "-", "--stdin-filepath", "vendor/lib.rc"],
        helper,
    );
    assert_eq!(pkg_ok.code, Some(Exit::Ok as i32), "{}", pkg_ok.show());
    for bad in ["bad_dot.rc", "bad_slash.rc"] {
        let res = test_in(
            pkg_tree.path(),
            &["--json", bad, "-", "--stdin-filepath", "vendor/lib.rc"],
            helper,
        );
        assert_eq!(
            res.code,
            Some(Exit::Diagnostics as i32),
            "{bad}: {}",
            res.show()
        );
        assert!(res.out.contains("R-WF-025"), "{bad}: {}", res.show());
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
            "test-dangling-dir-symlink",
            &[
                ("helper.rc", helper),
                (
                    "good.rc",
                    "// run: [1] -> [3]\nedition \"2027\"\nimport \"./alias/helper.rc\" as H\nx: u32\nfn main() { x += H::STEP }\n",
                ),
                (
                    "bad_parent.rc",
                    "// run: [1] -> [3]\nedition \"2027\"\nimport \"./alias/../helper.rc\" as H\nx: u32\nfn main() { x += H::STEP }\n",
                ),
                (
                    "bad_perm.rc",
                    "// run: [1] -> [3]\nedition \"2027\"\nimport \"./locked/../helper.rc\" as H\nx: u32\nfn main() { x += H::STEP }\n",
                ),
                (
                    "cache_seed.rc",
                    "// run: [1] -> [3]\nedition \"2027\"\nimport \"helper.rc\" as H\nx: u32\nfn main() { x += H::STEP }\n",
                ),
                (
                    "marked_dot_imp.rc",
                    "// run: [1] -> [3]\nedition \"2027\"\nimport \"./marked_dot.rc\" as H\nx: u32\nfn main() { x += H::STEP }\n",
                ),
                (
                    "marked_slash_imp.rc",
                    "// run: [1] -> [3]\nedition \"2027\"\nimport \"./marked_slash.rc\" as H\nx: u32\nfn main() { x += H::STEP }\n",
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

        let ok_alias = test_in(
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
        assert_eq!(ok_alias.code, Some(Exit::Ok as i32), "{}", ok_alias.show());

        for marked in ["marked_dot_imp.rc", "marked_slash_imp.rc"] {
            let res = test_in(
                sym_tree.path(),
                &["--json", marked, "-", "--stdin-filepath", "helper.rc"],
                helper,
            );
            assert_eq!(
                res.code,
                Some(Exit::Diagnostics as i32),
                "{marked}: {}",
                res.show()
            );
            assert!(res.out.contains("R-WF-025"), "{marked}: {}", res.show());
        }

        let bad_parent = test_in(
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
        assert_eq!(
            bad_parent.code,
            Some(Exit::Diagnostics as i32),
            "{}",
            bad_parent.show()
        );
        assert!(bad_parent.out.contains("R-WF-025"), "{}", bad_parent.show());

        if fs::read_to_string(sym_tree.path().join("locked/../helper.rc")).is_err() {
            let bad_perm_disk = test_in(
                sym_tree.path(),
                &["--json", "cache_seed.rc", "bad_perm.rc"],
                "",
            );
            assert_eq!(
                bad_perm_disk.code,
                Some(Exit::Diagnostics as i32),
                "{}",
                bad_perm_disk.show()
            );
            assert!(
                bad_perm_disk.out.contains("R-WF-025"),
                "{}",
                bad_perm_disk.show()
            );

            let bad_perm_virt = test_in(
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
            assert_eq!(
                bad_perm_virt.code,
                Some(Exit::Diagnostics as i32),
                "{}",
                bad_perm_virt.show()
            );
            assert!(
                bad_perm_virt.out.contains("R-WF-025"),
                "{}",
                bad_perm_virt.show()
            );
        }
    }
}
