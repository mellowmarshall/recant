#![doc = "`recant profile -` (#1843) profiles one source or lifted LLVM IR from standard input,"]
#![doc = "`--stdin-filepath PATH` names it and resolves imports and project energy defaults,"]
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
const MANIFEST: &str = "[package]\nname = 'p'\nversion = '1'\n[energy]\nparams = 'p.params'\n";
const PARAMS_1MHZ: &str = include_str!("../../../recant-energy/params/stage2_1mhz.params");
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

#[doc = "Result of running `recant profile ARGS` with bytes piped to standard input."]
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

fn profile_bytes(dir: &Path, args: &[&str], input: &[u8]) -> Piped {
    let source = Temp::new("profile-stdin-input");
    fs::write(source.path(), input).expect("stdin file");
    let o = Command::new(env!("CARGO_BIN_EXE_recant"))
        .arg("profile")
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

fn profile_pipe(tree: &Tree, args: &[&str], src: &str) -> Piped {
    profile_bytes(tree.path(), args, src.as_bytes())
}

#[doc = "Run `recant profile ARGS` with an open stdin pipe and a 5s bound, proving stdin stays unread."]
fn profile_unread_stdin(tree: &Tree, args: &[&str]) -> Piped {
    let mut child = Command::new(env!("CARGO_BIN_EXE_recant"))
        .arg("profile")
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
            panic!("`recant profile {args:?}` blocked waiting on stdin");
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
fn profile_stdin_matches_file_across_tables_json_sets_io_arrays_and_energy() {
    let tree = Tree::new(
        "profile-stdin-parity",
        &[
            ("clean.rc", CLEAN_2027),
            ("arr.rc", ARRAY_2027),
            ("io.rc", IO_2027),
            ("one.params", PARAMS_1MHZ),
        ],
    );

    for flags in [
        &[][..],
        &["--json"],
        &["--opt", "--json"],
        &["--set", "x=5", "--json"],
        &["--store", "5", "--json"],
        &["--zero-burn", "--json"],
        &["--energy"],
        &["--energy", "--json"],
        &["--energy", "--params", "one.params"],
        &["--energy", "--params", "one.params", "--json"],
        &["--energy", "--cmos-ops", "4", "--json"],
    ] {
        let stdin_args = [&["-", "--stdin-filepath", "clean.rc"], flags].concat();
        let file_args = [&["clean.rc"], flags].concat();
        assert_eq!(
            profile_pipe(&tree, &stdin_args, CLEAN_2027).ok(),
            profile_pipe(&tree, &file_args, "").ok(),
            "flags: {flags:?}"
        );
    }

    let unnamed = profile_pipe(&tree, &["-", "--json"], CLEAN_2027);
    assert!(
        unnamed.ok().contains("\"file\":\"-\""),
        "unnamed stdin JSON should report file `-`: {}",
        unnamed.out
    );

    for flags in [&[][..], &["--json"], &["--set", "a[2]=1", "--json"]] {
        let stdin_args = [&["-", "--stdin-filepath", "arr.rc"], flags].concat();
        let file_args = [&["arr.rc"], flags].concat();
        assert_eq!(
            profile_pipe(&tree, &stdin_args, ARRAY_2027).ok(),
            profile_pipe(&tree, &file_args, "").ok(),
            "array flags: {flags:?}"
        );
    }

    for flags in [&["--input", "7"][..], &["--input", "7", "--json"]] {
        let stdin_args = [&["-", "--stdin-filepath", "io.rc"], flags].concat();
        let file_args = [&["io.rc"], flags].concat();
        assert_eq!(
            profile_pipe(&tree, &stdin_args, IO_2027).ok(),
            profile_pipe(&tree, &file_args, "").ok(),
            "io flags: {flags:?}"
        );
    }
}

#[test]
fn profile_stdin_filepath_resolves_imports_project_params_diagnostics_and_zero_burn() {
    let tree = Tree::new(
        "profile-stdin-imports",
        &[
            ("dir/lib.rc", LIB),
            ("dir/real.rc", IMPORTER),
            ("proj/recant.toml", MANIFEST),
            ("proj/p.params", PARAMS_1MHZ),
        ],
    );

    profile_pipe(&tree, &["-"], IMPORTER).says(Exit::Diagnostics, "-:2:1: R-WF-025 import: ");

    for flags in [
        &[][..],
        &["--set", "x=3", "--json"],
        &["--zero-burn", "--json"],
    ] {
        let stdin_args = [&["-", "--stdin-filepath", "dir/virtual.rc"], flags].concat();
        let file_args = [&["dir/real.rc"], flags].concat();
        let got = profile_pipe(&tree, &stdin_args, IMPORTER).ok().to_owned();
        let want = profile_pipe(&tree, &file_args, "")
            .ok()
            .replace("dir/real.rc", "dir/virtual.rc");
        assert_eq!(got, want, "import flags: {flags:?}");
    }

    let proj_named = profile_pipe(
        &tree,
        &[
            "-",
            "--stdin-filepath",
            "proj/src/virtual.rc",
            "--energy",
            "--json",
        ],
        CLEAN_2027,
    );
    let proj_out = proj_named.ok();
    assert!(
        proj_out.contains("\"file\":\"proj/src/virtual.rc\"") && proj_out.contains("stage2-1MHz"),
        "expected project params and virtual filepath: {proj_out}"
    );
    assert!(!tree.path().join("proj/src").exists());

    let nested = tree.path().join("proj/nested");
    fs::create_dir(&nested).expect("nested directory");
    let proj_unnamed = profile_bytes(&nested, &["-", "--energy", "--json"], CLEAN_2027.as_bytes());
    let unnamed_out = proj_unnamed.ok();
    assert!(
        unnamed_out.contains("\"file\":\"-\"") && unnamed_out.contains("stage2-1MHz"),
        "expected CWD project params for unnamed stdin: {unnamed_out}"
    );

    profile_pipe(&tree, &["-"], BROKEN_2027).says(Exit::Diagnostics, "-:4:");
    profile_pipe(
        &tree,
        &["-", "--stdin-filepath", "dir/virtual.rc"],
        BROKEN_2027,
    )
    .says(Exit::Diagnostics, "dir/virtual.rc:4:");

    profile_pipe(&tree, &["-", "--zero-burn"], BURN)
        .says(Exit::Diagnostics, &format!("{REFUSED}-{COUNT}"));
    profile_pipe(
        &tree,
        &["-", "--stdin-filepath", "dir/virtual.rc", "--zero-burn"],
        BURN,
    )
    .says(
        Exit::Diagnostics,
        &format!("{REFUSED}dir/virtual.rc{COUNT}"),
    );

    profile_bytes(tree.path(), &["-"], INVALID_UTF8).says(Exit::Io, "recant: stdin:");
}

#[test]
fn profile_stdin_lifts_piped_llvm_ir() {
    let tree = Tree::new("profile-stdin-lift", &[]);
    let ir = crate::analyze_lifted::kernels_ir(0);
    let file = tree.path().join("kernels.ll");
    fs::write(&file, ir).expect("write kernels.ll");
    let lift = ["--lift", "kernels::qr", "--json"];
    let on_disk = profile_pipe(&tree, &[&["kernels.ll"], &lift[..]].concat(), "")
        .ok()
        .to_owned();
    fs::remove_file(&file).expect("remove kernels.ll");

    let piped = profile_pipe(
        &tree,
        &[&["-", "--stdin-filepath", "kernels.ll"], &lift[..]].concat(),
        ir,
    );
    assert_eq!(piped.ok(), on_disk);

    let energy = profile_pipe(
        &tree,
        &[
            "-",
            "--lift",
            "kernels::qr",
            "--energy",
            "--cmos-ops",
            "12",
            "--json",
        ],
        ir,
    );
    assert!(
        energy.ok().contains("\"file\":\"-\""),
        "lifted energy stdin JSON: {}",
        energy.out
    );

    profile_pipe(&tree, &["-", "--lift", "kernels::nope"], ir)
        .says(Exit::Compile, "recant: -: kernels::nope: ");
    assert!(tree.names().is_empty(), "{:?}", tree.names());
}

#[test]
fn profile_literal_dash_reads_file_and_usage_errors_fail_before_reading_stdin() {
    let tree = Tree::new(
        "profile-stdin-usage",
        &[
            ("-", CLEAN_2027),
            ("a.rc", CLEAN_2027),
            ("one.params", PARAMS_1MHZ),
        ],
    );

    let literal = profile_pipe(&tree, &["--json", "--", "-"], BROKEN_2027);
    assert!(literal.ok().contains("\"file\":\"-\""), "{}", literal.out);
    let open_literal = profile_unread_stdin(&tree, &["--json", "--", "-"]);
    assert_eq!(open_literal.ok(), literal.out);

    for (args, exit, want) in [
        (
            &["-", "-"][..],
            Exit::Usage,
            "recant: stdin `-` cannot be given twice",
        ),
        (
            &["-", "a.rc"],
            Exit::Usage,
            "recant: stdin `-` and the file `a.rc` together: `profile` takes one input",
        ),
        (
            &["a.rc", "-"],
            Exit::Usage,
            "recant: stdin `-` and the file `a.rc` together: `profile` takes one input",
        ),
        (
            &["-", "--", "-"],
            Exit::Usage,
            "recant: stdin `-` and the file `-` together: `profile` takes one input",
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
            &["-", "--set", "x=1", "--lift", "foo"],
            Exit::Usage,
            "recant: --set requires a Recant source file, not --lift",
        ),
        (
            &["-", "--energy", "--lift", "foo"],
            Exit::Usage,
            "recant: an energy figure",
        ),
        (
            &["-", "--params", "one.params"],
            Exit::Usage,
            "recant: `--params` is for --energy or --core",
        ),
        (
            &["-", "--energy", "--params", "nope.params"],
            Exit::Io,
            "recant: nope.params: ",
        ),
    ] {
        profile_unread_stdin(&tree, args).says(exit, want);
    }
}

#[test]
fn profile_help_man_and_completions_list_stdin() {
    let tree = Tree::new("profile-stdin-help", &[]);
    let help = recant_in(tree.path(), &["--help"]);
    assert_eq!(help.code, Exit::Ok, "{help:?}");
    for want in [
        "  recant profile FILE [--lift FUNC] [--store W,W,... | --set PATH=VALUE ...] [--input W,W,...]\n                      [--fuel N] [--budget N]\n                      [--steps N] [--opt [--opt-pebble]] [--opt-park] [--opt-sched] [--json]\n                      [--energy [--params PARAMS] [--cmos-ops N | --cmos-rv32 CRATE.rs]]\n                      [--core [--params PARAMS]]\n                      [--zero-burn] [--stdin-filepath PATH] (input: FILE|-)\n",
        "lifted program with a burn or unburn before either run (exit 1, no output).\n             - reads the one source from stdin, after -- it is a file named -;\n             --stdin-filepath PATH names stdin in diagnostics, refusals, tables and --json\n             and resolves its imports and project from PATH's directory\n",
    ] {
        assert!(help.out.contains(want), "{want}: {}", help.out);
    }
    let man = recant_in(tree.path(), &["man", "recant"]);
    assert_eq!((man.code, man.err.as_str()), (Exit::Ok, ""), "{man:?}");
    let text = man.out.replace("\\-", "-");
    for want in [
        ".B profile\nCount R-MIR and PISA-T steps by class, with an optional energy multiplier or Recant-Core ledger\nPassing - instead of a file profiles one source from standard input;\nafter -- it is a file named -.\n.BI --stdin-filepath \" PATH\"\nnames that source in diagnostics, refusals, tables and JSON and resolves\nits imports and its project from the directory of PATH.\n",
        "or in run, where it resolves imports, or in profile, where it resolves imports and the project",
    ] {
        assert!(text.contains(want), "{want}: {text}");
    }
    for (shell, want) in [
        (
            "bash",
            "\"--lift --store --set --input --fuel --budget --steps --opt --opt-pebble --opt-park --opt-sched --json --energy --core --params --cmos-ops --cmos-rv32 --zero-burn --stdin-filepath\"",
        ),
        (
            "fish",
            "subcommand_from profile' -l stdin-filepath -r -d 'Name stdin (-)",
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
        .split_once("        profile)\n")
        .and_then(|(_, rest)| rest.split_once("\n          ;;"))
        .map(|(body, _)| body)
        .expect("zsh profile branch");
    assert!(
        branch.contains("'--stdin-filepath[")
            && branch.contains("or in profile, where it resolves imports and the project"),
        "zsh profile branch: {branch}"
    );
    assert!(tree.names().is_empty(), "{:?}", tree.names());
}

#[test]
fn profile_public_api_and_import_array_set_parity() {
    let lib_src = "edition \"2027\"\nconst K: u32 = 3\n";
    let array_prog = "edition \"2027\"\nimport \"lib.rc\" as lib\narr: [u32; 4]\nfn main() {\n  arr[0] += lib::K\n}\n";
    let set_prog =
        "edition \"2027\"\nimport \"lib.rc\" as lib\nx: u32\nfn main() {\n  x += lib::K\n}\n";
    let tree = Tree::new(
        "profile-stdin-api",
        &[
            ("dir/lib.rc", lib_src),
            ("dir/arr.rc", array_prog),
            ("dir/set.rc", set_prog),
        ],
    );

    let disk_arr = profile_pipe(&tree, &["dir/arr.rc", "--json"], "")
        .ok()
        .to_owned();
    let disk_set = profile_pipe(&tree, &["dir/set.rc", "--set", "x=8", "--json"], "")
        .ok()
        .to_owned();
    fs::remove_file(tree.path().join("dir/arr.rc")).expect("remove dir/arr.rc");
    fs::remove_file(tree.path().join("dir/set.rc")).expect("remove dir/set.rc");

    let stdin_arr = profile_pipe(
        &tree,
        &["-", "--stdin-filepath", "dir/arr.rc", "--json"],
        array_prog,
    );
    assert_eq!(stdin_arr.ok(), disk_arr);

    let stdin_set = profile_pipe(
        &tree,
        &[
            "-",
            "--stdin-filepath",
            "dir/set.rc",
            "--set",
            "x=8",
            "--json",
        ],
        set_prog,
    );
    assert_eq!(stdin_set.ok(), disk_set);

    let opts = recant_cli::args::RunOpts {
        engine: recant_cli::args::Engine::Mir,
        backward: false,
        store: None,
        fuel: 1000,
        budget: 1000,
        steps: 1000,
    };
    let disk_file = tree.path().join("clean.rc");
    fs::write(&disk_file, CLEAN_2027).expect("write clean.rc");
    let disk_path = disk_file.to_str().expect("utf8 path");
    assert_eq!(
        recant_cli::profile::command(
            disk_path,
            None,
            &opts,
            (&[], &[]),
            (false, true, true),
            None
        ),
        Ok(Exit::Ok)
    );
    assert_eq!(
        recant_cli::profile::command_src(
            (disk_path, CLEAN_2027),
            None,
            &opts,
            (&[], &[]),
            (false, true, true),
            None,
        ),
        Ok(Exit::Ok)
    );
}

#[test]
fn profile_and_analyze_reuse_manifest_without_reopening() {
    let bad = Tree::new(
        "profile-bad-manifest",
        &[
            ("recant.toml", "[unknown]\n"),
            ("one.params", PARAMS_1MHZ),
            ("main.rc", CLEAN_2027),
            ("bad.ll", "not llvm ir\n"),
        ],
    );
    for args in [
        &["-"][..],
        &["-", "--stdin-filepath", "virtual.rc"],
        &["-", "--stdin-filepath", "virtual.rc", "--energy"],
        &[
            "-",
            "--stdin-filepath",
            "virtual.rc",
            "--energy",
            "--params",
            "one.params",
        ],
        &[
            "-",
            "--stdin-filepath",
            "virtual.rc",
            "--lift",
            "f",
            "--energy",
            "--cmos-ops",
            "4",
            "--params",
            "one.params",
        ],
    ] {
        profile_unread_stdin(&bad, args).says(Exit::Diagnostics, "recant: ");
    }

    profile_pipe(&bad, &["missing.rc"], "").says(Exit::Io, "recant: missing.rc: ");
    profile_pipe(
        &bad,
        &["main.rc", "--energy", "--params", "nope.params"],
        "",
    )
    .says(Exit::Io, "recant: nope.params: ");
    profile_pipe(
        &bad,
        &["missing.rc", "--energy", "--params", "one.params"],
        "",
    )
    .says(Exit::Io, "recant: missing.rc: ");
    profile_pipe(
        &bad,
        &[
            "bad.ll",
            "--lift",
            "f",
            "--energy",
            "--cmos-ops",
            "4",
            "--params",
            "one.params",
        ],
        "",
    )
    .says(Exit::Compile, "recant: bad.ll: f: ");
    for args in [
        &["main.rc"][..],
        &["main.rc", "--energy", "--params", "one.params"],
    ] {
        profile_pipe(&bad, args, "").says(Exit::Diagnostics, "main.rc:1:1: R-WF-025 import: ");
    }
}

#[cfg(unix)]
fn write_fifo_bounded(fifo: &Path, data: &str, child: &mut std::process::Child, tag: &str) {
    let path = fifo.to_path_buf();
    let bytes = data.as_bytes().to_vec();
    let (tx, rx) = std::sync::mpsc::channel();
    let handle = std::thread::spawn(recant_meter::carry(move || {
        let res = fs::write(&path, &bytes);
        let _ = tx.send(res);
    }));
    match rx.recv_timeout(Duration::from_secs(5)) {
        Ok(res) => {
            handle.join().expect("fifo writer thread");
            res.unwrap_or_else(|e| panic!("{tag}: write fifo {}: {e}", fifo.display()));
        }
        Err(_) => {
            let _ = child.kill();
            let _ = child.wait();
            let _drain = fs::OpenOptions::new().read(true).write(true).open(fifo);
            let _ = handle.join();
            drop(_drain);
            panic!("{tag}: timed out waiting for reader on {}", fifo.display());
        }
    }
}

#[cfg(unix)]
#[test]
fn profile_and_analyze_fifo_probes_open_manifest_once() {
    use std::io::Write;
    let manifest = "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2027\"\n\n[dependencies]\npkg = { path = \"vendor/pkg\" }\n\n[energy]\nparams = \"p.params\"\n";
    let helper = "edition \"2027\"\nconst STEP: u32 = 3\nstruct Boxed { v: u32 }\n";
    let main_src = "edition \"2027\"\nimport \"pkg/helper.rc\" as pkg\nb: pkg::Boxed\nfn main() {\n  b.v += pkg::STEP\n}\n";

    for (tag, args) in [
        (
            "profile-stdin",
            vec![
                "profile",
                "-",
                "--stdin-filepath",
                "virtual.rc",
                "--set",
                "b.v=4",
                "--json",
            ],
        ),
        (
            "profile-stdin-energy",
            vec![
                "profile",
                "-",
                "--stdin-filepath",
                "virtual.rc",
                "--set",
                "b.v=4",
                "--energy",
                "--json",
            ],
        ),
        (
            "analyze-stdin",
            vec![
                "analyze",
                "-",
                "--stdin-filepath",
                "virtual.rc",
                "--set",
                "b.v=4",
                "--json",
            ],
        ),
    ] {
        let fifo_tree = Tree::new(
            &format!("manifest-once-{tag}"),
            &[
                ("p.params", PARAMS_1MHZ),
                ("vendor/pkg/src/helper.rc", helper),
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
            .expect("start stdin manifest-once probe");
        write_fifo_bounded(&toml_fifo, manifest, &mut child, tag);
        fs::remove_file(&toml_fifo).expect("remove manifest fifo");
        fs::write(&toml_fifo, "[broken]\n").expect("poison manifest after first open");
        let mut pipe = child.stdin.take().expect("piped stdin");
        pipe.write_all(main_src.as_bytes()).expect("write stdin");
        drop(pipe);
        let out = child.wait_with_output().expect("collect output");
        assert_eq!(
            out.status.code(),
            Some(Exit::Ok as i32),
            "{tag} reopened recant.toml:\nstdout={}\nstderr={}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr),
        );
    }

    for (tag, args) in [
        (
            "profile-file-energy",
            vec!["profile", "main.rc", "--set", "b.v=4", "--energy", "--json"],
        ),
        (
            "analyze-file",
            vec!["analyze", "main.rc", "--set", "b.v=4", "--json"],
        ),
    ] {
        let fifo_tree = Tree::new(
            &format!("manifest-once-{tag}"),
            &[
                ("p.params", PARAMS_1MHZ),
                ("vendor/pkg/src/helper.rc", helper),
            ],
        );
        let toml_fifo = fifo_tree.path().join("recant.toml");
        let main_fifo = fifo_tree.path().join("main.rc");
        assert!(
            Command::new("mkfifo")
                .arg(&toml_fifo)
                .status()
                .expect("mkfifo recant.toml")
                .success()
        );
        assert!(
            Command::new("mkfifo")
                .arg(&main_fifo)
                .status()
                .expect("mkfifo main.rc")
                .success()
        );
        let mut child = Command::new(env!("CARGO_BIN_EXE_recant"))
            .current_dir(fifo_tree.path())
            .args(&args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("start file manifest-once probe");
        write_fifo_bounded(&toml_fifo, manifest, &mut child, tag);
        fs::remove_file(&toml_fifo).expect("remove manifest fifo");
        fs::write(&toml_fifo, "[broken]\n").expect("poison manifest after first open");
        write_fifo_bounded(&main_fifo, main_src, &mut child, tag);
        let out = child.wait_with_output().expect("collect file output");
        assert_eq!(
            out.status.code(),
            Some(Exit::Ok as i32),
            "{tag} reopened recant.toml:\nstdout={}\nstderr={}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr),
        );
    }
}
