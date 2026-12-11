#![doc = "`recant analyze -` (#1849) analyzes one source or lifted LLVM IR from standard input,"]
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
const DENY_BURN: &str = "a b\n\n#[deny(thermodynamic_loss)]\nprocedure main\n  if a == 0 then skip else b += a; burn a fi b == 0\n";
const BROKEN_2027: &str = "edition \"2027\"\nx: u32\nfn main() {\n  x += y\n}\n";
const LIB: &str = "edition \"2027\"\nconst K: u32 = 2\nfn bump(v: &mut u32) {\n  v += K\n}\n";
const IMPORTER: &str = "edition \"2027\"\nimport \"lib.rc\" as lib\nx: u32\nfn main() {\n  cant lib::bump(&mut x)\n}\n";
const IMPORT_ARRAY: &str = "edition \"2027\"\nimport \"lib.rc\" as lib\narr: [u32; 4]\nfn main() {\n  arr[0] += lib::K\n}\n";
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

#[doc = "Result of running `recant analyze ARGS` with bytes piped to standard input."]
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

fn analyze_bytes(dir: &Path, args: &[&str], input: &[u8]) -> Piped {
    let source = Temp::new("analyze-stdin-input");
    fs::write(source.path(), input).expect("stdin file");
    let o = Command::new(env!("CARGO_BIN_EXE_recant"))
        .arg("analyze")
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

fn analyze_pipe(tree: &Tree, args: &[&str], src: &str) -> Piped {
    analyze_bytes(tree.path(), args, src.as_bytes())
}

#[doc = "Run `recant analyze ARGS` with an open stdin pipe and a 5s bound, proving stdin stays unread."]
fn analyze_unread_stdin(tree: &Tree, args: &[&str]) -> Piped {
    let mut child = Command::new(env!("CARGO_BIN_EXE_recant"))
        .arg("analyze")
        .args(args)
        .current_dir(tree.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn recant analyze");
    let _hold_stdin = child.stdin.take().expect("piped stdin");
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if child.try_wait().expect("poll child").is_some() {
            break;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("recant analyze {args:?} blocked reading stdin");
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

#[test]
fn analyze_stdin_matches_file_across_tables_json_sets_io_arrays_and_params() {
    let tree = Tree::new(
        "analyze-stdin-parity",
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
        &["--params", "one.params"],
        &["--params", "one.params", "--json"],
        &["--store", "5", "--json"],
        &["--set", "x=5", "--json"],
        &["--cmos-ops", "4", "--json"],
        &["--deny-thermodynamic-loss", "--json"],
        &["--zero-burn", "--json"],
    ] {
        let stdin_args = [&["-", "--stdin-filepath", "clean.rc"], flags].concat();
        let file_args = [&["clean.rc"], flags].concat();
        assert_eq!(
            analyze_pipe(&tree, &stdin_args, CLEAN_2027).ok(),
            analyze_pipe(&tree, &file_args, "").ok(),
            "clean.rc flags={flags:?}"
        );
    }

    let bare_json = analyze_pipe(&tree, &["-", "--json"], CLEAN_2027);
    assert!(
        bare_json.ok().contains("\"file\":\"-\""),
        "bare stdin JSON: {}",
        bare_json.out
    );
    let bare_table = analyze_pipe(&tree, &["-"], CLEAN_2027);
    assert!(
        bare_table.ok().starts_with("analysis of -: "),
        "bare stdin table: {}",
        bare_table.out
    );

    for flags in [&[][..], &["--json"], &["--set", "a[2]=1", "--json"]] {
        let stdin_args = [&["-", "--stdin-filepath", "arr.rc"], flags].concat();
        let file_args = [&["arr.rc"], flags].concat();
        assert_eq!(
            analyze_pipe(&tree, &stdin_args, ARRAY_2027).ok(),
            analyze_pipe(&tree, &file_args, "").ok(),
            "arr.rc flags={flags:?}"
        );
    }

    for flags in [&["--input", "7"][..], &["--input", "7", "--json"]] {
        let stdin_args = [&["-", "--stdin-filepath", "io.rc"], flags].concat();
        let file_args = [&["io.rc"], flags].concat();
        assert_eq!(
            analyze_pipe(&tree, &stdin_args, IO_2027).ok(),
            analyze_pipe(&tree, &file_args, "").ok(),
            "io.rc flags={flags:?}"
        );
    }
}

#[test]
fn analyze_stdin_filepath_resolves_imports_project_params_deny_diagnostics_and_zero_burn() {
    let tree = Tree::new(
        "analyze-stdin-filepath",
        &[
            ("dir/lib.rc", LIB),
            ("proj/recant.toml", MANIFEST),
            ("proj/p.params", PARAMS_1MHZ),
            ("proj/src/lib.rc", LIB),
            ("override.params", PARAMS_1MHZ),
        ],
    );

    let on_disk = {
        let f = tree.path().join("dir/real.rc");
        fs::write(&f, IMPORTER).expect("write dir/real.rc");
        let out = analyze_pipe(&tree, &["dir/real.rc", "--set", "x=8", "--json"], "")
            .ok()
            .to_owned();
        fs::remove_file(&f).expect("remove dir/real.rc");
        out
    };
    let piped = analyze_pipe(
        &tree,
        &[
            "-",
            "--stdin-filepath",
            "dir/real.rc",
            "--set",
            "x=8",
            "--json",
        ],
        IMPORTER,
    );
    assert_eq!(piped.ok(), on_disk);

    let arr_disk = {
        let f = tree.path().join("dir/arr.rc");
        fs::write(&f, IMPORT_ARRAY).expect("write dir/arr.rc");
        let out = analyze_pipe(&tree, &["dir/arr.rc", "--json"], "")
            .ok()
            .to_owned();
        fs::remove_file(&f).expect("remove dir/arr.rc");
        out
    };
    let arr_piped = analyze_pipe(
        &tree,
        &["-", "--stdin-filepath", "dir/arr.rc", "--json"],
        IMPORT_ARRAY,
    );
    assert_eq!(arr_piped.ok(), arr_disk);

    let proj_disk = {
        let f = tree.path().join("proj/src/virtual.rc");
        fs::write(&f, IMPORTER).expect("write proj/src/virtual.rc");
        let out = analyze_pipe(&tree, &["proj/src/virtual.rc", "--json"], "")
            .ok()
            .to_owned();
        fs::remove_file(&f).expect("remove proj/src/virtual.rc");
        out
    };
    let proj_piped = analyze_pipe(
        &tree,
        &["-", "--stdin-filepath", "proj/src/virtual.rc", "--json"],
        IMPORTER,
    );
    assert_eq!(proj_piped.ok(), proj_disk);
    assert!(
        proj_piped.out.contains("p.params"),
        "project params from recant.toml: {}",
        proj_piped.out
    );
    let override_piped = analyze_pipe(
        &tree,
        &[
            "-",
            "--stdin-filepath",
            "proj/src/virtual.rc",
            "--params",
            "override.params",
            "--json",
        ],
        IMPORTER,
    );
    assert!(
        override_piped.ok().contains("override.params") && !override_piped.out.contains("p.params"),
        "explicit --params override retained: {}",
        override_piped.out
    );

    let deny_disk = {
        let f = tree.path().join("dir/deny.rc");
        fs::write(&f, DENY_BURN).expect("write dir/deny.rc");
        let res = analyze_pipe(&tree, &["dir/deny.rc", "--store", "1,0", "--json"], "");
        fs::remove_file(&f).expect("remove dir/deny.rc");
        res
    };
    let deny_piped = analyze_pipe(
        &tree,
        &[
            "-",
            "--stdin-filepath",
            "dir/deny.rc",
            "--store",
            "1,0",
            "--json",
        ],
        DENY_BURN,
    );
    assert_eq!(deny_piped.code, deny_disk.code);
    assert_eq!(deny_piped.out, deny_disk.out);
    assert_eq!(deny_piped.err, deny_disk.err);
    assert_eq!(deny_piped.code, Some(Exit::Diagnostics as i32));
    assert!(deny_piped.out.contains("\"deny\":"));

    analyze_pipe(&tree, &["-"], BROKEN_2027).says(Exit::Diagnostics, "-:4:8: ");
    analyze_pipe(
        &tree,
        &["-", "--stdin-filepath", "dir/virtual.rc"],
        BROKEN_2027,
    )
    .says(Exit::Diagnostics, "dir/virtual.rc:4:8: ");

    analyze_pipe(&tree, &["-", "--zero-burn"], BURN)
        .says(Exit::Diagnostics, &format!("{REFUSED}-{COUNT}"));
    analyze_pipe(
        &tree,
        &["-", "--stdin-filepath", "dir/virtual.rc", "--zero-burn"],
        BURN,
    )
    .says(
        Exit::Diagnostics,
        &format!("{REFUSED}dir/virtual.rc{COUNT}"),
    );

    analyze_bytes(tree.path(), &["-"], INVALID_UTF8).says(Exit::Io, "recant: stdin:");
}

#[test]
fn analyze_stdin_lifts_piped_llvm_ir() {
    let tree = Tree::new("analyze-stdin-lift", &[]);
    let ir = crate::analyze_lifted::kernels_ir(0);
    let file = tree.path().join("kernels.ll");
    fs::write(&file, ir).expect("write kernels.ll");
    let base = ["--lift", "kernels::qr", "--cmos-ops", "12", "--json"];
    let on_disk = analyze_pipe(&tree, &[&["kernels.ll"], &base[..]].concat(), "")
        .ok()
        .to_owned();
    let on_disk_opt = analyze_pipe(&tree, &[&["kernels.ll", "--opt"], &base[..]].concat(), "")
        .ok()
        .to_owned();
    fs::remove_file(&file).expect("remove kernels.ll");

    let piped = analyze_pipe(
        &tree,
        &[&["-", "--stdin-filepath", "kernels.ll"], &base[..]].concat(),
        ir,
    );
    assert_eq!(piped.ok(), on_disk);

    let piped_opt = analyze_pipe(
        &tree,
        &[&["-", "--stdin-filepath", "kernels.ll", "--opt"], &base[..]].concat(),
        ir,
    );
    assert_eq!(piped_opt.ok(), on_disk_opt);

    let bare = analyze_pipe(&tree, &[&["-"], &base[..]].concat(), ir);
    assert!(
        bare.ok().contains("\"file\":\"-\""),
        "lifted stdin JSON: {}",
        bare.out
    );

    analyze_pipe(
        &tree,
        &["-", "--lift", "kernels::nope", "--cmos-ops", "12"],
        ir,
    )
    .says(Exit::Compile, "recant: -: kernels::nope: ");
    assert!(tree.names().is_empty(), "{:?}", tree.names());
}

#[test]
fn analyze_literal_dash_reads_file_and_usage_errors_fail_before_reading_stdin() {
    let tree = Tree::new(
        "analyze-stdin-usage",
        &[
            ("-", CLEAN_2027),
            ("a.rc", CLEAN_2027),
            ("one.params", PARAMS_1MHZ),
            ("broken_proj/recant.toml", "[package\n"),
        ],
    );

    let literal = analyze_pipe(&tree, &["--json", "--", "-"], BROKEN_2027);
    assert!(literal.ok().contains("\"file\":\"-\""), "{}", literal.out);
    let open_literal = analyze_unread_stdin(&tree, &["--json", "--", "-"]);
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
            "recant: stdin `-` and the file `a.rc` together: `analyze` takes one input",
        ),
        (
            &["a.rc", "-"],
            Exit::Usage,
            "recant: stdin `-` and the file `a.rc` together: `analyze` takes one input",
        ),
        (
            &["-", "--", "-"],
            Exit::Usage,
            "recant: stdin `-` and the file `-` together: `analyze` takes one input",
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
            &["-", "--set", "x=1", "--lift", "foo", "--cmos-ops", "4"],
            Exit::Usage,
            "recant: --set requires a Recant source file, not --lift",
        ),
        (
            &["-", "--opt"],
            Exit::Usage,
            "recant: `analyze --opt` needs `--lift`",
        ),
        (
            &["-", "--lift", "foo"],
            Exit::Usage,
            "recant: an energy figure",
        ),
        (
            &["-", "--params", "nope.params"],
            Exit::Io,
            "recant: nope.params: ",
        ),
        (
            &["-", "--stdin-filepath", "broken_proj/src/a.rc"],
            Exit::Diagnostics,
            "recant: ",
        ),
        (
            &[
                "-",
                "--stdin-filepath",
                "broken_proj/src/a.rc",
                "--params",
                "one.params",
            ],
            Exit::Diagnostics,
            "recant: ",
        ),
        (
            &[
                "-",
                "--stdin-filepath",
                "broken_proj/src/k.ll",
                "--lift",
                "kernels::qr",
                "--cmos-ops",
                "12",
                "--params",
                "one.params",
            ],
            Exit::Diagnostics,
            "recant: ",
        ),
    ] {
        analyze_unread_stdin(&tree, args).says(exit, want);
    }
    for args in [
        &[
            "-",
            "--stdin-filepath",
            "broken_proj/src/a.rc",
            "--params",
            "one.params",
        ][..],
        &[
            "-",
            "--stdin-filepath",
            "broken_proj/src/k.ll",
            "--lift",
            "kernels::qr",
            "--cmos-ops",
            "12",
            "--params",
            "one.params",
        ],
    ] {
        analyze_bytes(tree.path(), args, INVALID_UTF8).says(Exit::Diagnostics, "recant: ");
    }
}

#[test]
fn analyze_help_man_and_completions_list_stdin() {
    let tree = Tree::new("analyze-stdin-help", &[]);
    let help = recant_in(tree.path(), &["--help"]);
    assert_eq!(help.code, Exit::Ok, "{help:?}");
    for want in [
        "  recant analyze FILE [--lift FUNC [--opt]] [--store W,W,... | --set PATH=VALUE ...] [--input W,W,...]\n                      [--fuel N] [--budget N]\n                      [--steps N] [--json] [--params PARAMS]\n                      [--cmos-ops N | --cmos-rv32 CRATE.rs] [--deny-thermodynamic-loss]\n                      [--zero-burn] [--stdin-filepath PATH] (input: FILE|-)\n",
        "src/analyze_json.rs the --json schema). --zero-burn: as profile's;\n             - reads the one source from stdin, after -- it is a file named -;\n             --stdin-filepath PATH names stdin in diagnostics, refusals, tables and --json\n             and resolves its imports and project from PATH's directory\n",
    ] {
        assert!(help.out.contains(want), "{want}: {}", help.out);
    }
    let man = recant_in(tree.path(), &["man", "recant"]);
    assert_eq!((man.code, man.err.as_str()), (Exit::Ok, ""), "{man:?}");
    let text = man.out.replace("\\-", "-");
    for want in [
        ".B analyze\nAttribute energy cost and thermodynamic tier per procedure and source line\nPassing - instead of a file analyzes one source from standard input;\nafter -- it is a file named -.\n.BI --stdin-filepath \" PATH\"\nnames that source in diagnostics, refusals, tables and JSON and resolves\nits imports and its project from the directory of PATH.\n",
        "or in profile, where it resolves imports and the project, or in analyze, where it resolves imports and the project",
    ] {
        assert!(text.contains(want), "{want}: {text}");
    }
    for (shell, want) in [
        (
            "bash",
            "\"--lift --opt --store --set --input --fuel --budget --steps --json --params --cmos-ops --cmos-rv32 --deny-thermodynamic-loss --zero-burn --stdin-filepath\"",
        ),
        (
            "fish",
            "subcommand_from analyze' -l stdin-filepath -r -d 'Name stdin (-)",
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
        .split_once("        analyze)\n")
        .and_then(|(_, rest)| rest.split_once("\n          ;;"))
        .map(|(body, _)| body)
        .expect("zsh analyze branch");
    assert!(
        branch.contains("'--stdin-filepath[")
            && branch.contains("or in analyze, where it resolves imports and the project"),
        "zsh analyze branch: {branch}"
    );
    assert!(tree.names().is_empty(), "{:?}", tree.names());
}

#[test]
fn analyze_public_api_command_and_command_src_compat() {
    let tree = Tree::new("analyze-stdin-api", &[("clean.rc", CLEAN_2027)]);
    let opts = recant_cli::args::RunOpts {
        engine: recant_cli::args::Engine::Mir,
        backward: false,
        store: None,
        fuel: 1000,
        budget: 1000,
        steps: 1000,
    };
    let energy = recant_cli::args::EnergyOpts {
        params: None,
        cmos_ops: None,
        cmos_rv32: None,
    };
    let disk_file = tree.path().join("clean.rc");
    let disk_path = disk_file.to_str().expect("utf8 path");
    assert_eq!(
        recant_cli::analyze::command(
            disk_path,
            None,
            false,
            (&opts, &[], &[]),
            true,
            &energy,
            (false, true),
        ),
        Ok(Exit::Ok)
    );
    assert_eq!(
        recant_cli::analyze::command_src(
            (disk_path, CLEAN_2027),
            None,
            false,
            (&opts, &[], &[]),
            true,
            &energy,
            (false, true),
        ),
        Ok(Exit::Ok)
    );
}
