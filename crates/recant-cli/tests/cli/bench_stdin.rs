#![doc = "`recant bench -` (#1855) benchmarks one source from standard input,"]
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
fn main() {
  x += 1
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

const LIB: &str = "\
edition \"2027\"
const K: u32 = 2
struct Pair {
  a: u32,
  b: u32,
}
fn bump(p: &mut Pair) {
  p.a += K
}
";

const IMPORTER: &str = "\
edition \"2027\"
import \"lib.rc\" as lib
p: lib::Pair
arr: [u32; 4]
fn main() {
  cant lib::bump(&mut p)
  arr[0] += lib::K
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
fn main() {
  cant lib::bump(&mut p)
}
";

const INVALID_UTF8: &[u8] = &[0xff, 0xfe, b'\n'];
const REFUSED: &str = "recant: error: --zero-burn failed: ";
const COUNT: &str = " contains 1 burn/unburn instruction(s)\n";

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

#[doc = "Result of running `recant bench ARGS` with bytes piped to standard input."]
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

fn bench_bytes(dir: &Path, args: &[&str], input: &[u8]) -> Piped {
    let source = Temp::new("bench-stdin-input");
    fs::write(source.path(), input).expect("stdin file");
    let o = Command::new(env!("CARGO_BIN_EXE_recant"))
        .arg("bench")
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

fn bench_pipe(tree: &Tree, args: &[&str], src: &str) -> Piped {
    bench_bytes(tree.path(), args, src.as_bytes())
}

#[doc = "Run `recant bench ARGS` with an open stdin pipe and a 5s bound, proving stdin stays unread."]
fn bench_unread_stdin(tree: &Tree, args: &[&str]) -> Piped {
    let mut child = Command::new(env!("CARGO_BIN_EXE_recant"))
        .arg("bench")
        .args(args)
        .current_dir(tree.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn recant bench");
    let _hold_stdin = child.stdin.take().expect("piped stdin");
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if child.try_wait().expect("poll child").is_some() {
            break;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("recant bench {args:?} blocked reading stdin");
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

#[doc = "Strip timing sub-objects from recant.bench.v1 JSON so deterministic fields can be compared byte-for-byte."]
fn strip_timing(json: &str) -> String {
    let mut out = String::new();
    let mut rest = json;
    while let Some(pos) = rest.find(",\"timing\":{") {
        out.push_str(&rest[..pos]);
        let after = &rest[pos + ",\"timing\":".len()..];
        let mut depth = 0usize;
        let mut end = 0usize;
        for (i, ch) in after.char_indices() {
            match ch {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        end = i + 1;
                        break;
                    }
                }
                _ => {}
            }
        }
        rest = &after[end..];
    }
    out.push_str(rest);
    let mut cleaned = String::new();
    let mut scan = out.as_str();
    while let Some(pos) = scan.find(",\"speedup\":") {
        cleaned.push_str(&scan[..pos]);
        let after = &scan[pos + ",\"speedup\":".len()..];
        let end = after.find(['}', ',']).unwrap_or(after.len());
        scan = &after[end..];
    }
    cleaned.push_str(scan);
    cleaned
}

#[test]
fn bench_stdin_matches_file_across_formats_variants_engines_sets_arrays_and_io() {
    let tree = Tree::new(
        "bench-stdin-parity",
        &[
            ("clean.rc", CLEAN_2027),
            ("arr.rc", ARRAY_2027),
            ("io.rc", IO_2027),
        ],
    );

    for flags in [
        &["--iterations", "2", "--warmup", "0", "--json"][..],
        &[
            "--iterations",
            "2",
            "--warmup",
            "0",
            "--engine",
            "both",
            "--json",
        ],
        &["--iterations", "2", "--warmup", "0", "--opt", "--json"],
        &[
            "--iterations",
            "2",
            "--warmup",
            "0",
            "--compare-opt",
            "--json",
        ],
        &[
            "--iterations",
            "2",
            "--warmup",
            "0",
            "--round-trip",
            "--json",
        ],
        &[
            "--iterations",
            "2",
            "--warmup",
            "0",
            "--store",
            "5",
            "--json",
        ],
        &[
            "--iterations",
            "2",
            "--warmup",
            "0",
            "--set",
            "x=5",
            "--json",
        ],
        &[
            "--iterations",
            "2",
            "--warmup",
            "0",
            "--zero-burn",
            "--json",
        ],
    ] {
        let stdin_args = [&["-", "--stdin-filepath", "clean.rc"], flags].concat();
        let file_args = [&["clean.rc"], flags].concat();
        assert_eq!(
            strip_timing(bench_pipe(&tree, &stdin_args, CLEAN_2027).ok()),
            strip_timing(bench_pipe(&tree, &file_args, "").ok()),
            "clean.rc flags={flags:?}"
        );
    }

    let bare_json = bench_pipe(
        &tree,
        &["-", "--iterations", "2", "--warmup", "0", "--json"],
        CLEAN_2027,
    );
    assert!(
        bare_json.ok().contains("\"file\":\"-\""),
        "bare JSON: {}",
        bare_json.out
    );
    let bare_human = bench_pipe(
        &tree,
        &["-", "--iterations", "2", "--warmup", "0"],
        CLEAN_2027,
    );
    assert!(
        bare_human.ok().starts_with("recant bench -\n"),
        "bare human: {}",
        bare_human.out
    );
    let bare_md = bench_pipe(
        &tree,
        &["-", "--iterations", "2", "--warmup", "0", "--markdown"],
        CLEAN_2027,
    );
    assert!(
        bare_md.ok().starts_with("## recant bench `-`\n"),
        "bare markdown: {}",
        bare_md.out
    );
    for (name, heading) in [
        ("dir/virtual.rc", "## recant bench `dir/virtual.rc`\n"),
        ("weird`name.rc", "## recant bench ``weird`name.rc``\n"),
        ("`edge.rc`", "## recant bench `` `edge.rc` ``\n"),
        ("a``b.rc", "## recant bench ```a``b.rc```\n"),
        (" spaced.rc ", "## recant bench `  spaced.rc  `\n"),
        ("./--json", "## recant bench `./--json`\n"),
        (
            "dir/one\n## two.rc",
            "## recant bench `dir/one\\n## two.rc`\n",
        ),
        (
            "dir/one\r## two.rc",
            "## recant bench `dir/one\\r## two.rc`\n",
        ),
    ] {
        let md = bench_pipe(
            &tree,
            &[
                "-",
                "--stdin-filepath",
                name,
                "--iterations",
                "2",
                "--warmup",
                "0",
                "--markdown",
            ],
            CLEAN_2027,
        );
        let out = md.ok();
        assert!(
            out.starts_with(heading),
            "named markdown for `{name}`: {out}"
        );
        assert_eq!(
            out.lines().filter(|l| l.starts_with("## ")).count(),
            1,
            "single heading for `{name}`: {out}"
        );
    }
    let dotted_flag = bench_pipe(
        &tree,
        &[
            "-",
            "--stdin-filepath",
            "./--json",
            "--iterations",
            "2",
            "--warmup",
            "0",
            "--json",
        ],
        CLEAN_2027,
    );
    assert!(
        dotted_flag.ok().contains("\"file\":\"./--json\""),
        "literal ./--json: {}",
        dotted_flag.out
    );

    for flags in [
        &["--iterations", "2", "--warmup", "0", "--json"][..],
        &[
            "--iterations",
            "2",
            "--warmup",
            "0",
            "--set",
            "a[2]=1",
            "--json",
        ],
    ] {
        let stdin_args = [&["-", "--stdin-filepath", "arr.rc"], flags].concat();
        let file_args = [&["arr.rc"], flags].concat();
        assert_eq!(
            strip_timing(bench_pipe(&tree, &stdin_args, ARRAY_2027).ok()),
            strip_timing(bench_pipe(&tree, &file_args, "").ok()),
            "arr.rc flags={flags:?}"
        );
    }

    let io_stdin = bench_pipe(
        &tree,
        &[
            "-",
            "--stdin-filepath",
            "io.rc",
            "--iterations",
            "2",
            "--warmup",
            "0",
            "--input",
            "7",
            "--json",
        ],
        IO_2027,
    );
    let io_file = bench_pipe(
        &tree,
        &[
            "io.rc",
            "--iterations",
            "2",
            "--warmup",
            "0",
            "--input",
            "7",
            "--json",
        ],
        "",
    );
    assert_eq!(strip_timing(io_stdin.ok()), strip_timing(io_file.ok()));
}

#[test]
fn bench_stdin_filepath_resolves_imports_packages_baselines_diagnostics_and_zero_burn() {
    let tree = Tree::new(
        "bench-stdin-filepath",
        &[
            ("dir/lib.rc", LIB),
            ("proj/recant.toml", PKG_MANIFEST),
            ("proj/vendor/lib.rc", LIB),
        ],
    );

    let on_disk = {
        let f = tree.path().join("dir/real.rc");
        fs::write(&f, IMPORTER).expect("write dir/real.rc");
        let out = bench_pipe(
            &tree,
            &[
                "dir/real.rc",
                "--iterations",
                "2",
                "--warmup",
                "0",
                "--set",
                "p.a=4",
                "--compare-opt",
                "--json",
            ],
            "",
        )
        .ok()
        .to_owned();
        fs::remove_file(&f).expect("remove dir/real.rc");
        out
    };
    let piped = bench_pipe(
        &tree,
        &[
            "-",
            "--stdin-filepath",
            "dir/real.rc",
            "--iterations",
            "2",
            "--warmup",
            "0",
            "--set",
            "p.a=4",
            "--compare-opt",
            "--json",
        ],
        IMPORTER,
    );
    assert_eq!(strip_timing(piped.ok()), strip_timing(&on_disk));

    let pkg_before = bench_pipe(
        &tree,
        &[
            "--stdin-filepath",
            "proj/src/virtual.rc",
            "-",
            "--iterations",
            "2",
            "--warmup",
            "0",
            "--save-baseline",
            "snap.json",
            "--json",
        ],
        PKG_IMPORTER,
    );
    assert!(
        pkg_before.ok().contains("\"file\":\"proj/src/virtual.rc\""),
        "{}",
        pkg_before.out
    );
    let saved_text = fs::read_to_string(tree.path().join("snap.json")).expect("saved baseline");
    assert!(
        saved_text.contains("\"file\":\"proj/src/virtual.rc\""),
        "{saved_text}"
    );
    let compared = bench_pipe(
        &tree,
        &[
            "-",
            "--stdin-filepath",
            "proj/src/virtual.rc",
            "--iterations",
            "2",
            "--warmup",
            "0",
            "--baseline",
            "snap.json",
            "--fail-on-regression",
            "--json",
        ],
        PKG_IMPORTER,
    );
    assert!(
        compared.ok().contains("\"passed\":true"),
        "{}",
        compared.out
    );

    bench_pipe(&tree, &["-", "--zero-burn"], BURN_2027)
        .says(Exit::Diagnostics, &format!("{REFUSED}-{COUNT}"));
    bench_pipe(
        &tree,
        &["-", "--stdin-filepath", "dir/virtual.rc", "--zero-burn"],
        BURN_2027,
    )
    .says(
        Exit::Diagnostics,
        &format!("{REFUSED}dir/virtual.rc{COUNT}"),
    );
    bench_pipe(
        &tree,
        &[
            "-",
            "--stdin-filepath",
            "dir/virtual.rc",
            "--compare-opt",
            "--zero-burn",
        ],
        BURN_2027,
    )
    .says(
        Exit::Diagnostics,
        &format!("{REFUSED}dir/virtual.rc (baseline){COUNT}"),
    );

    bench_pipe(&tree, &["-"], BROKEN_2027).says(Exit::Diagnostics, "-:4:8: ");
    bench_pipe(
        &tree,
        &["-", "--stdin-filepath", "dir/virtual.rc"],
        BROKEN_2027,
    )
    .says(Exit::Diagnostics, "dir/virtual.rc:4:8: ");
    bench_bytes(tree.path(), &["-"], INVALID_UTF8).says(Exit::Io, "recant: stdin:");
}

#[test]
fn bench_literal_dash_reads_file_and_errors_precede_stdin() {
    let tree = Tree::new(
        "bench-stdin-usage",
        &[
            ("-", CLEAN_2027),
            ("a.rc", CLEAN_2027),
            ("bad.json", "{\"schema\":"),
            ("broken_proj/recant.toml", "[package\n"),
            ("real_dir/keep.txt", "ok\n"),
        ],
    );
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("virtual.rc", tree.path().join("dangling.json"))
            .expect("dangling symlink");
        std::os::unix::fs::symlink("dangling.json", tree.path().join("chained.json"))
            .expect("chained symlink");
        std::os::unix::fs::symlink("real_dir", tree.path().join("alias_dir")).expect("dir symlink");
    }

    let literal = bench_unread_stdin(
        &tree,
        &["--iterations", "2", "--warmup", "0", "--json", "--", "-"],
    );
    assert!(literal.ok().contains("\"file\":\"-\""), "{}", literal.out);

    for (args, exit, want) in [
        (
            &["-", "-"][..],
            Exit::Usage,
            "recant: stdin `-` cannot be given twice",
        ),
        (
            &["-", "a.rc"],
            Exit::Usage,
            "recant: stdin `-` and the file `a.rc` together: `bench` takes one input",
        ),
        (
            &["a.rc", "-"],
            Exit::Usage,
            "recant: stdin `-` and the file `a.rc` together: `bench` takes one input",
        ),
        (
            &["-", "--", "-"],
            Exit::Usage,
            "recant: stdin `-` and the file `-` together: `bench` takes one input",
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
            "recant: `--stdin-filepath` needs a value",
        ),
        (
            &["-", "--stdin-filepath", "--json"],
            Exit::Usage,
            "recant: `--stdin-filepath` needs a value",
        ),
        (
            &["-", "--stdin-filepath", "--stdin-filepath"],
            Exit::Usage,
            "recant: `--stdin-filepath` needs a value",
        ),
        (
            &["-", "--stdin-filepath", "--opt"],
            Exit::Usage,
            "recant: `--stdin-filepath` needs a value",
        ),
        (
            &["-", "--stdin-filepath", "--", "-"],
            Exit::Usage,
            "recant: `--stdin-filepath` needs a value",
        ),
        (
            &["-", "--set", "x[=1"],
            Exit::Usage,
            "recant: --set `x[`: malformed index in `x[`",
        ),
        (
            &["-", "--set", "a[x]=1"],
            Exit::Usage,
            "recant: --set `a[x]`: index `x` is not a non-negative integer",
        ),
        (
            &["-", "--set", "p..x=1"],
            Exit::Usage,
            "recant: --set `p..x`: malformed path segment ``",
        ),
        (
            &["-", "--stdin-filepath", "a.rc", "--stdin-filepath", "b.rc"],
            Exit::Usage,
            "recant: `--stdin-filepath` is given twice",
        ),
        (
            &["-", "--set", "x=1", "--store", "0"],
            Exit::Usage,
            "recant: --set cannot be combined with --store",
        ),
        (
            &["-", "--opt", "--compare-opt"],
            Exit::Usage,
            "recant: --opt and --compare-opt cannot be combined",
        ),
        (
            &["-", "--json", "--markdown"],
            Exit::Usage,
            "recant: --json and --markdown cannot be combined",
        ),
        (
            &["-", "--iterations", "0"],
            Exit::Usage,
            "recant: --iterations: at least 1 timed iteration",
        ),
        (
            &[
                "-",
                "--stdin-filepath",
                "virtual.rc",
                "--save-baseline",
                "virtual.rc",
            ],
            Exit::Usage,
            "recant: `--save-baseline virtual.rc` would overwrite the input",
        ),
        (
            &[
                "-",
                "--stdin-filepath",
                "virtual.rc",
                "--save-baseline",
                "./virtual.rc",
            ],
            Exit::Usage,
            "recant: `--save-baseline ./virtual.rc` would overwrite the input",
        ),
        (
            &["-", "--baseline", "missing.json"],
            Exit::Io,
            "recant: missing.json: ",
        ),
        (
            &["-", "--baseline", "bad.json"],
            Exit::Diagnostics,
            "recant: baseline bad.json: ",
        ),
    ] {
        bench_unread_stdin(&tree, args).says(exit, want);
    }

    let manifest = bench_unread_stdin(&tree, &["-", "--stdin-filepath", "broken_proj/src/a.rc"]);
    manifest.says(Exit::Diagnostics, "recant: ");
    assert!(
        manifest.err.contains("recant.toml"),
        "expected manifest error, got: {}",
        manifest.show()
    );

    #[cfg(unix)]
    {
        for (virt, out) in [
            ("virtual.rc", "dangling.json"),
            ("virtual.rc", "chained.json"),
            ("real_dir/virtual.rc", "alias_dir/virtual.rc"),
        ] {
            bench_unread_stdin(
                &tree,
                &["-", "--stdin-filepath", virt, "--save-baseline", out],
            )
            .says(
                Exit::Usage,
                &format!("recant: `--save-baseline {out}` would overwrite the input"),
            );
            assert!(
                !tree.path().join(virt).exists(),
                "virtual target `{virt}` must not be created"
            );
        }
    }

    for args in [
        &["-", "--stdin-filepath", "--json"][..],
        &["-", "--stdin-filepath", "--stdin-filepath"],
        &["-", "--set", "x[=1"],
        &["-", "--baseline", "missing.json"],
        &["-", "--baseline", "bad.json"],
        &["-", "--stdin-filepath", "broken_proj/src/a.rc"],
    ] {
        let res = bench_bytes(tree.path(), args, INVALID_UTF8);
        assert!(
            !res.err.starts_with("recant: stdin:"),
            "should fail before reading stdin: {}",
            res.show()
        );
    }
}

#[test]
fn bench_help_man_and_completions_list_stdin() {
    let tree = Tree::new("bench-stdin-help", &[]);
    let help = recant_in(tree.path(), &["--help"]);
    assert_eq!(help.code, Exit::Ok, "{help:?}");
    for want in [
        "                      [--save-baseline FILE] [--baseline FILE [--fail-on-regression] [--max-regression-pct PCT]]\n                      [--stdin-filepath PATH] (input: FILE.rc|-)\n",
        "- reads the one source from stdin, after -- it is\n             a file named -; --stdin-filepath PATH names stdin in diagnostics, refusals,\n             reports and JSON and resolves its imports and project from PATH's directory.\n",
    ] {
        assert!(help.out.contains(want), "{want}: {}", help.out);
    }
    let man = recant_in(tree.path(), &["man", "recant"]);
    assert_eq!((man.code, man.err.as_str()), (Exit::Ok, ""), "{man:?}");
    let text = man.out.replace("\\-", "-");
    for want in [
        ".B bench\nVerify and time a program on R-MIR, PISA-T or natively, optionally against the optimizer or C\nPassing - instead of a file benchmarks one source from standard input;\nafter -- it is a file named -.\n.BI --stdin-filepath \" PATH\"\nnames that source in diagnostics, refusals, reports and JSON and resolves\nits imports and its project from the directory of PATH.\n",
        "or in bench, where it resolves imports and the project",
    ] {
        assert!(text.contains(want), "{want}: {text}");
    }
    for (shell, want) in [
        (
            "bash",
            "\"--store --set --input --engine --against --iterations --warmup --fuel --budget --steps --opt --compare-opt --round-trip --zero-burn --json --markdown --save-baseline --baseline --fail-on-regression --max-regression-pct --stdin-filepath\"",
        ),
        (
            "fish",
            "subcommand_from bench' -l stdin-filepath -r -d 'Name stdin (-)",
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
        .split_once("        bench)\n")
        .and_then(|(_, rest)| rest.split_once("\n          ;;"))
        .map(|(body, _)| body)
        .expect("zsh bench branch");
    assert!(
        branch.contains("'--stdin-filepath[")
            && branch.contains("or in bench, where it resolves imports and the project"),
        "zsh bench branch: {branch}"
    );
    assert!(tree.names().is_empty(), "{:?}", tree.names());
}
