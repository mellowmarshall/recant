#![doc = "`recant cost -` (#1796) costs one source from standard input,"]
#![doc = "`--stdin-filepath PATH` names it, resolves its imports and finds its project,"]
#![doc = "and `-- -` is a file named `-` that never reads standard input."]

use crate::support::{Temp, recant_in};
use recant_cli::exit::Exit;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const CLEAN: &str = "x\nprocedure main\n  x += 1\n";
const CLEAN_2027: &str = "edition \"2027\"\nx: u32\nfn main() {\n  x += 1\n}\n";
const BROKEN: &str = "x\nprocedure main\n  x += \n";
const BROKEN_2027: &str = "edition \"2027\"\nx: u32\nfn main() {\n  x += y\n}\n";
const BURN: &str = "a b\n\nprocedure main\n  if a == 0 then skip else b += a; burn a fi b == 0\n";
const TWO: &str = "x0 x1\n\nprocedure xswap\n  x0 ^= x1;\n  x1 ^= x0;\n  x0 ^= x1\n\nprocedure main\n  call xswap\n";
const LIB: &str = "edition \"2027\"\nconst fn two() -> u32 { 2 }\n";
const IMPORTER: &str = "edition \"2027\"\nimport \"lib.rc\" as lib\nconst N: u32 = lib::two()\nx: u32\nfn main() {\n  x += N\n}\n";
const BUDGETED: &str = "edition \"2027\"\nx: u32\n#[budget(data <= 0)]\nfn main() {\n  x += 1\n}\n";
const MANIFEST: &str =
    "[package]\nname = 'p'\nversion = '1'\n[energy]\nbudgets = 'p.budgets'\nparams = 'p.params'\n";
const PARAMS_1MHZ: &str = include_str!("../../../recant-energy/params/stage2_1mhz.params");
const INVALID_UTF8: &[u8] = &[0xff, 0xfe, b'\n'];
const HEAD: &str = "-: worst case per procedure (event counts; aJ ";
const MD_ROW: &str = "| `main` | 1 | 0 | 0 | 0 | 0 | 1 | ";
const ROW: &str = "  main  data=1 erased_bits=0 fanouts=0 parks=0 memory=0 control=1  aJ ";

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

#[doc = "What `recant cost ARGS` gave in a directory with bytes as its standard input."]
struct Piped {
    code: Option<i32>,
    out: String,
    err: String,
}

impl Piped {
    fn is(&self, exit: Exit) -> bool {
        self.code == Some(exit as i32)
    }

    fn show(&self) -> String {
        format!("{:?}\n{}\n{}", self.code, self.out, self.err)
    }

    #[doc = "It ended with `exit` and its standard output holds each of `wants`."]
    #[track_caller]
    fn prints(&self, exit: Exit, wants: &[&str]) {
        assert!(self.is(exit), "{}", self.show());
        for want in wants {
            assert!(self.out.contains(want), "{want}: {}", self.show());
        }
    }

    #[doc = "It ended with `exit`, printed nothing and its standard error starts with `want`."]
    #[track_caller]
    fn says(&self, exit: Exit, want: &str) {
        assert!(self.is(exit), "{}", self.show());
        assert_eq!(self.out, "", "{}", self.show());
        assert!(self.err.starts_with(want), "{want}: {}", self.show());
    }
}

fn cost_at(dir: &Path, args: &[&str], input: &[u8]) -> Piped {
    let source = Temp::new("cost-stdin-input");
    fs::write(source.path(), input).expect("stdin file");
    let o = Command::new(env!("CARGO_BIN_EXE_recant"))
        .arg("cost")
        .args(args)
        .current_dir(dir)
        .stdin(fs::File::open(source.path()).expect("stdin file"))
        .output()
        .expect("the binary runs");
    Piped {
        code: o.status.code(),
        out: String::from_utf8(o.stdout).expect("UTF-8"),
        err: String::from_utf8(o.stderr).expect("UTF-8"),
    }
}

fn cost(tree: &Tree, args: &[&str], input: &str) -> Piped {
    cost_at(tree.path(), args, input.as_bytes())
}

fn json(text: &str, assertions: &str) {
    let file = Temp::with("cost-stdin.json", text);
    let parsed = Command::new("python3")
        .args([
            "-I",
            "-c",
            &format!("import json,sys\ns=json.load(sys.stdin)\n{assertions}"),
        ])
        .stdin(fs::File::open(file.path()).expect("JSON file"))
        .output()
        .expect("python3 runs");
    assert!(
        parsed.status.success(),
        "{text}\n{}",
        String::from_utf8_lossy(&parsed.stderr)
    );
}

#[test]
fn cost_stdin_reports_both_editions_in_human_json_and_markdown() {
    let tree = Tree::new("cost-stdin-forms", &[]);
    for (src, line) in [(CLEAN, 3), (CLEAN_2027, 4)] {
        let human = cost(&tree, &["-"], src);
        let note = format!("\n  -:{line}: R-NRG-001 statement-events: data=1 ");
        human.prints(Exit::Ok, &[ROW, &note]);
        assert_eq!(human.err, "");
        assert!(human.out.starts_with(HEAD), "{}", human.show());
        let found = cost(&tree, &["--json", "-"], src);
        found.prints(Exit::Ok, &[]);
        json(
            &found.out,
            &format!(
                "assert s['program'] == '-' and [p['name'] for p in s['procedures']] == ['main']\nassert s['procedures'][0]['worst']['data'] == 1\nassert [d['program'] for d in s['diagnostics']] == ['-', '-'] and s['diagnostics'][0]['line'] == {line}"
            ),
        );
        let md = cost(&tree, &["-", "--markdown"], src);
        let note = format!("\n- -:{line}: R-NRG-001 statement-events: ");
        md.prints(Exit::Ok, &[MD_ROW, &note]);
        assert!(md.out.starts_with("## Cost: `-` (aJ "), "{}", md.show());
    }
    assert!(tree.names().is_empty(), "{:?}", tree.names());
}

#[test]
fn cost_stdin_takes_opt_proc_summary_and_zero_burn() {
    let tree = Tree::new("cost-stdin-flags", &[]);
    let place = "\n  -:main block 0 statement 0: R-NRG-001 statement-events: ";
    cost(&tree, &["-", "--opt"], CLEAN).prints(Exit::Ok, &[ROW, place]);
    let all = cost(&tree, &["-", "--summary"], TWO);
    all.prints(Exit::Ok, &["\n  xswap  data=3 ", "\n  main  data=3 "]);
    assert!(!all.out.contains("statements:"), "{}", all.show());
    let one = cost(&tree, &["--proc", "xswap", "-", "--summary"], TWO);
    one.prints(Exit::Ok, &["\n  xswap  data=3 "]);
    assert_eq!(one.out.matches("  aJ ").count(), 1, "{}", one.show());
    let found = cost(&tree, &["-", "--proc", "xswap", "--json"], TWO);
    found.prints(Exit::Ok, &[]);
    json(
        &found.out,
        "assert [p['name'] for p in s['procedures']] == ['xswap'] and {d['procedure'] for d in s['diagnostics']} == {'xswap'}",
    );
    let none = cost(&tree, &["-", "--proc", "nope"], TWO);
    none.says(
        Exit::Usage,
        "recant: -: no procedure `nope`; available: main, xswap",
    );

    let clean = cost(&tree, &["-", "--zero-burn"], CLEAN);
    clean.prints(Exit::Ok, &[ROW]);
    assert!(!clean.out.contains("R-NRG-003"), "{}", clean.show());
    cost(&tree, &["-", "--summary"], BURN).prints(Exit::Ok, &["erased_bits=32"]);
    let refusal =
        "\n  -:4: R-NRG-003 over-budget: `main` is over its budget erased_bits<=0 (--zero-burn)";
    let burn = cost(&tree, &["--zero-burn", "-", "--summary"], BURN);
    burn.prints(Exit::Diagnostics, &[refusal]);
    let burn = cost(&tree, &["-", "--zero-burn", "--json"], BURN);
    burn.prints(Exit::Diagnostics, &[]);
    json(
        &burn.out,
        "assert [(d['code'], d['line'], d['program']) for d in s['diagnostics'] if d['severity'] == 'error'] == [('R-NRG-003', 4, '-')]",
    );
    let burn = cost(&tree, &["-", "--zero-burn", "--markdown"], BURN);
    burn.prints(Exit::Diagnostics, &["\n- -:4: R-NRG-003 over-budget: "]);
}

#[test]
fn cost_stdin_names_stdin_in_its_diagnostics() {
    let tree = Tree::new("cost-stdin-broken", &[]);
    let named = ["-", "--stdin-filepath", "sub/virtual.rc"];
    for (src, at) in [
        (BROKEN, "3:7: R-SYN-001 syntax: "),
        (BROKEN_2027, "4:8: R-"),
    ] {
        for flags in [vec![], vec!["--json"], vec!["--markdown"], vec!["--opt"]] {
            let r = cost(&tree, &[&["-"], &flags[..]].concat(), src);
            r.says(Exit::Diagnostics, &format!("-:{at}"));
            let r = cost(&tree, &[&named[..], &flags[..]].concat(), src);
            r.says(Exit::Diagnostics, &format!("sub/virtual.rc:{at}"));
        }
    }
    for args in [
        vec!["-"],
        vec!["-", "--json"],
        vec!["--stdin-filepath", "v.rc", "-"],
        vec!["-", "--lift", "f"],
    ] {
        cost_at(tree.path(), &args, INVALID_UTF8).says(Exit::Io, "recant: stdin: ");
    }
    assert!(tree.names().is_empty(), "{:?}", tree.names());
}

#[test]
fn cost_stdin_filepath_names_stdin_and_resolves_imports() {
    let tree = Tree::new("cost-stdin-filepath", &[("dir/lib.rc", LIB)]);
    let other = tree.path().join("other");
    fs::create_dir(&other).expect("another directory");
    cost(&tree, &["-"], IMPORTER).says(Exit::Diagnostics, "-:2:1: R-WF-025 import: ");
    let named = ["--stdin-filepath", "dir/virtual.rc"];
    let human = cost(&tree, &[&named[..], &["-"]].concat(), IMPORTER);
    let note = "\n  dir/virtual.rc:6: R-NRG-001 statement-events: ";
    human.prints(Exit::Ok, &[ROW, note]);
    assert_eq!(human.err, "");
    assert!(
        human
            .out
            .starts_with(&format!("dir/virtual.rc{}", &HEAD[1..])),
        "{}",
        human.show()
    );
    let found = cost(&tree, &[&["-", "--json"], &named[..]].concat(), IMPORTER);
    found.prints(Exit::Ok, &[]);
    json(
        &found.out,
        "assert s['program'] == 'dir/virtual.rc' and {d['program'] for d in s['diagnostics']} == {'dir/virtual.rc'}",
    );
    let md = cost(
        &tree,
        &[&named[..], &["--markdown", "-"]].concat(),
        IMPORTER,
    );
    let wants = [
        "## Cost: `dir/virtual.rc` (aJ ",
        "\n- dir/virtual.rc:6: R-NRG-001 ",
    ];
    md.prints(Exit::Ok, &wants);

    let abs = tree.path().join("dir/virtual.rc");
    let abs = abs.to_str().expect("UTF-8 path");
    let away = ["-", "--stdin-filepath", abs, "--summary"];
    let away = cost_at(&other, &away, IMPORTER.as_bytes());
    away.prints(Exit::Ok, &[&format!("{abs}{}", &HEAD[1..]), ROW]);
    let wrong = ["-", "--stdin-filepath", "dir/virtual.rc"];
    let wrong = cost_at(&other, &wrong, IMPORTER.as_bytes());
    wrong.says(Exit::Diagnostics, "dir/virtual.rc:2:1: R-WF-025 import: ");
    let nowhere = cost(&tree, &["-", "--stdin-filepath", "nope/deep/v.rc"], CLEAN);
    nowhere.prints(Exit::Ok, &["nope/deep/v.rc: worst case ", ROW]);
    assert_eq!(tree.names(), ["dir", "other"]);
    assert!(!tree.path().join("dir/virtual.rc").exists());
}

#[test]
fn cost_stdin_is_checked_against_budgets_params_and_the_project() {
    let tree = Tree::new(
        "cost-stdin-budgets",
        &[
            ("tight.budgets", "v.rc main data<=0\n"),
            ("loose.budgets", "v.rc main data<=9\n"),
            ("dash.budgets", "- main data<=0\n"),
            ("one.params", PARAMS_1MHZ),
            ("proj/recant.toml", MANIFEST),
            ("proj/p.budgets", "src/virtual.rc main data<=0\n"),
            ("proj/p.params", PARAMS_1MHZ),
        ],
    );
    let named = ["--stdin-filepath", "v.rc", "-", "--summary", "--budgets"];
    let loose = cost(&tree, &[&named[..], &["loose.budgets"]].concat(), CLEAN);
    loose.prints(Exit::Ok, &[ROW]);
    assert!(!loose.out.contains("R-NRG-003"), "{}", loose.show());
    let tight = cost(&tree, &[&named[..], &["tight.budgets"]].concat(), CLEAN);
    let refusal =
        "\n  v.rc:3: R-NRG-003 over-budget: `main` is over its budget data<=0 (tight.budgets:1)";
    tight.prints(Exit::Diagnostics, &[refusal]);
    let dash = cost(&tree, &["-", "--budgets", "dash.budgets", "--json"], CLEAN);
    dash.prints(Exit::Diagnostics, &[]);
    json(
        &dash.out,
        "assert [(d['code'], d['program'], d['line']) for d in s['diagnostics'] if d['severity'] == 'error'] == [('R-NRG-003', '-', 3)]",
    );

    cost(&tree, &["-", "--summary"], CLEAN).prints(Exit::Ok, &["stage2-10MHz"]);
    let given = cost(&tree, &["-", "--summary", "--params", "one.params"], CLEAN);
    given.prints(Exit::Ok, &["stage2-1MHz"]);
    assert!(!given.out.contains("stage2-10MHz"), "{}", given.show());
    let missing = cost(&tree, &["-", "--params", "nope.params"], CLEAN);
    missing.says(Exit::Io, "recant: nope.params: ");

    let project = ["-", "--stdin-filepath", "proj/src/virtual.rc", "--summary"];
    let human = cost(&tree, &project, CLEAN);
    let wants = [
        "src/virtual.rc: worst case per procedure ",
        "stage2-1MHz",
        "\n  src/virtual.rc:3: R-NRG-003 over-budget: ",
        "p.budgets:1): ",
    ];
    human.prints(Exit::Diagnostics, &wants);
    assert!(human.out.starts_with(wants[0]), "{}", human.show());
    let found = cost(&tree, &[&project[..], &["--json"]].concat(), CLEAN);
    found.prints(Exit::Diagnostics, &[]);
    json(
        &found.out,
        "assert s['program'] == 'src/virtual.rc' and 'stage2-1MHz' in s['label']\nassert [(d['code'], d['line']) for d in s['diagnostics']] == [('R-NRG-003', 3)]",
    );
    let flag = [&project[..], &["--budgets", "loose.budgets"]].concat();
    cost(&tree, &flag, CLEAN).prints(Exit::Ok, &[ROW]);
    let sub = tree.path().join("proj/nested");
    fs::create_dir(&sub).expect("project subdirectory");
    let unnamed_in_sub = cost_at(&sub, &["-", "--json"], CLEAN.as_bytes());
    unnamed_in_sub.prints(Exit::Ok, &[]);
    json(
        &unnamed_in_sub.out,
        "assert s['program'] == '-' and 'stage2-1MHz' in s['label']",
    );
    let repo_sub = tree.path().join("repo/sub");
    fs::create_dir_all(tree.path().join("repo/config")).expect("repo config");
    fs::create_dir_all(&repo_sub).expect("repo subdir");
    fs::write(
        tree.path().join("repo/config/energy.budgets"),
        "sub/dir/virtual.rc main data<=0\n",
    )
    .expect("repo budget");
    let repo_named = cost_at(
        &repo_sub,
        &["-", "--stdin-filepath", "dir/virtual.rc", "--json"],
        CLEAN.as_bytes(),
    );
    repo_named.prints(Exit::Diagnostics, &[]);
    json(
        &repo_named.out,
        "assert s['program'] == 'sub/dir/virtual.rc' and [(d['code'], d['line']) for d in s['diagnostics'] if d['severity'] == 'error'] == [('R-NRG-003', 3)]",
    );
    assert!(!tree.path().join("proj/src").exists());
}

#[test]
fn cost_stdin_enforces_in_source_budgets() {
    let tree = Tree::new("cost-stdin-in-source", &[]);
    let refusal = ":5: R-NRG-003 over-budget: `main` is over its budget data<=0 (";
    let unnamed = cost(&tree, &["-", "--summary"], BUDGETED);
    unnamed.prints(Exit::Diagnostics, &[&format!("\n  -{refusal}-:3)")]);
    let named = ["--stdin-filepath", "v.rc", "-"];
    let human = cost(&tree, &[&named[..], &["--summary"]].concat(), BUDGETED);
    human.prints(Exit::Diagnostics, &[&format!("\n  v.rc{refusal}v.rc:3)")]);
    let found = cost(
        &tree,
        &[&named[..], &["--json", "--opt"]].concat(),
        BUDGETED,
    );
    found.prints(Exit::Diagnostics, &[]);
    json(
        &found.out,
        "assert s['program'] == 'v.rc' and [d['code'] for d in s['diagnostics'] if d['severity'] == 'error'] == ['R-NRG-003']",
    );
    let md = cost(&tree, &[&named[..], &["--markdown"]].concat(), BUDGETED);
    md.prints(Exit::Diagnostics, &[&format!("\n- v.rc{refusal}v.rc:3)")]);
    assert!(tree.names().is_empty(), "{:?}", tree.names());
}

#[test]
fn cost_stdin_lifts_a_function_of_piped_llvm_ir() {
    let tree = Tree::new("cost-stdin-lift", &[]);
    let ir = crate::analyze_lifted::kernels_ir(0);
    let file = tree.path().join("kernels.ll");
    fs::write(&file, ir).expect("the IR file");
    let lift = ["--lift", "kernels::chacha20::rounds", "--summary"];
    let on_disk = cost(&tree, &[&["kernels.ll"], &lift[..]].concat(), "");
    on_disk.prints(Exit::Ok, &["under the entry contract"]);
    fs::remove_file(&file).expect("the IR file is removed");
    let named = ["-", "--stdin-filepath", "kernels.ll"];
    let piped = cost(&tree, &[&named[..], &lift[..]].concat(), ir);
    let id = "kernels.ll@kernels::chacha20::rounds: worst case per procedure ";
    piped.prints(Exit::Ok, &[id, "under the entry contract"]);
    let rows = |text: &str| -> Vec<String> { text.lines().skip(1).map(String::from).collect() };
    assert_eq!(rows(&piped.out), rows(&on_disk.out));
    let found = cost(
        &tree,
        &[&["-"], &lift[..], &["--opt", "--json"]].concat(),
        ir,
    );
    found.prints(Exit::Ok, &[]);
    json(
        &found.out,
        "m = s['procedures'][0]\nassert s['program'] == '-@kernels::chacha20::rounds' and m['name'] == 'main' and m['worst']['memory'] == 32 and m['contract'] is None",
    );
    let absent = cost(&tree, &["-", "--lift", "kernels::nope"], ir);
    absent.says(Exit::Compile, "recant: -: kernels::nope: ");
    assert!(tree.names().is_empty(), "{:?}", tree.names());
}

#[test]
fn cost_dash_after_the_terminator_is_a_file_named_dash() {
    let tree = Tree::new("cost-stdin-literal", &[]);
    let missing = cost(&tree, &["--", "-"], CLEAN);
    missing.says(Exit::Io, "recant: -: ");
    assert!(missing.err.contains("No such file"), "{}", missing.show());
    fs::write(tree.path().join("-"), BROKEN).expect("a file named -");
    cost(&tree, &["--", "-"], CLEAN).says(Exit::Diagnostics, "-:3:7: R-SYN-001");
    fs::write(tree.path().join("-"), TWO).expect("a file named -");
    let literal = cost_at(tree.path(), &["--summary", "--", "-"], INVALID_UTF8);
    literal.prints(Exit::Ok, &["\n  xswap  data=3 "]);
    assert_eq!(literal.err, "");
    let piped_beside_dash = cost(&tree, &["-", "--json"], CLEAN);
    piped_beside_dash.prints(Exit::Ok, &[]);
    json(
        &piped_beside_dash.out,
        "assert s['program'] == '-' and [p['name'] for p in s['procedures']] == ['main']",
    );
    assert_eq!(tree.names(), ["-"]);
}

#[test]
fn cost_stdin_conflicts_are_usage_errors() {
    let tree = Tree::new("cost-stdin-usage", &[("b.rc", CLEAN), ("c.rc", CLEAN)]);
    let both = "stdin `-` and the file `b.rc` together: `cost` takes one input";
    for (args, want) in [
        (vec![], "no input file"),
        (vec!["--json"], "no input file"),
        (vec!["-", "-"], "stdin `-` cannot be given twice"),
        (vec!["b.rc", "-"], both),
        (vec!["-", "b.rc"], both),
        (vec!["b.rc", "c.rc"], "a second file `c.rc`"),
        (vec!["--", "b.rc", "-"], "a second file `-`"),
        (vec!["--stdin-filepath", "a.rc"], "no input file"),
        (
            vec!["--stdin-filepath", "a.rc", "b.rc"],
            "--stdin-filepath requires stdin `-`",
        ),
        (
            vec!["--stdin-filepath", "a.rc", "--", "-"],
            "--stdin-filepath requires stdin `-`",
        ),
        (
            vec!["--stdin-filepath", "", "-"],
            "--stdin-filepath needs a non-empty PATH",
        ),
        (
            vec!["--stdin-filepath=", "-"],
            "`cost` takes no flag `--stdin-filepath=`",
        ),
        (
            vec!["-", "--stdin-filepath"],
            "`--stdin-filepath` needs a value",
        ),
        (
            vec!["-", "--stdin-filepath", "a.rc", "--stdin-filepath", "b.rc"],
            "`--stdin-filepath` is given twice",
        ),
    ] {
        let r = cost_at(tree.path(), &args, INVALID_UTF8);
        r.says(Exit::Usage, &format!("recant: {want} ("));
    }
    assert_eq!(tree.names(), ["b.rc", "c.rc"]);
}

#[test]
fn cost_help_man_and_completions_list_stdin() {
    let tree = Tree::new("cost-stdin-help", &[]);
    let help = recant_in(tree.path(), &["--help"]);
    assert_eq!(help.code, Exit::Ok, "{help:?}");
    for want in [
        "  recant cost FILE [--lift FUNC] [--json | --markdown] [--budgets FILE] [--params PARAMS]\n",
        "[--opt] [--proc NAME] [--summary] [--zero-burn]\n                   [--stdin-filepath PATH] (input: FILE|-)\n",
        "(R-NRG-002, R-NRG-003, exit 1); - reads the one\n             source from stdin, after -- it is a file named -; --stdin-filepath PATH names\n             stdin in the report and resolves its imports and project from PATH's directory\n",
    ] {
        assert!(help.out.contains(want), "{want}: {}", help.out);
    }
    let man = recant_in(tree.path(), &["man", "recant"]);
    assert_eq!((man.code, man.err.as_str()), (Exit::Ok, ""), "{man:?}");
    let text = man.out.replace("\\-", "-");
    for want in [
        "Passing - instead of a file costs one source from standard input;\nafter -- it is a file named -.\n.BI --stdin-filepath \" PATH\"\nnames that source in the report and resolves its imports and its\nproject from the directory of PATH.\n",
        "or in the cost report, where it resolves imports and the project",
    ] {
        assert!(text.contains(want), "{want}: {text}");
    }
    for (shell, want) in [
        ("bash", "\"--stdin-filepath --lift --json --markdown "),
        ("zsh", "'--stdin-filepath[Name stdin (-)"),
        ("fish", "subcommand_from cost' -l stdin-filepath -r -d "),
    ] {
        let r = recant_in(tree.path(), &["completions", shell]);
        assert_eq!(r.code, Exit::Ok, "{r:?}");
        assert!(r.out.contains(want), "{shell}: {}", r.out);
    }
    assert!(tree.names().is_empty(), "{:?}", tree.names());
}
