#![doc = "`recant bindgen -` (#1817) generates host bindings from standard input,"]
#![doc = "`--stdin-filepath PATH` names it and resolves its imports,"]
#![doc = "and `-- -` is a file named `-` that never reads standard input."]

use crate::support::{Temp, recant_in};
use recant_cli::exit::Exit;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const CLEAN: &str = "edition \"2027\"\nconst N: u32 = 3\nx: u32\nfn main() {\n  x += N\n}\n";
const BROKEN: &str = "edition \"2027\"\nx: u32\nfn main() {\n  x += missing\n}\n";
const BURN: &str = "a b\n\nprocedure main\n  if a == 0 then skip else b += a; burn a fi b == 0\n";
const LIB: &str = "edition \"2027\"\nconst fn two() -> u32 { 2 }\n";
const IMPORTER: &str = "edition \"2027\"\nimport \"lib.rc\" as lib\nconst N: u32 = lib::two()\nx: u32\nfn main() {\n  x += N\n}\n";
const INVALID_UTF8: &[u8] = &[0xff, 0xfe, b'\n'];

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

#[doc = "What `recant bindgen ARGS` gave in a directory with bytes as its standard input."]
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

fn bindgen_at(dir: &Path, args: &[&str], stdin: &[u8]) -> Piped {
    let source = Temp::new("bindgen-stdin-input");
    fs::write(source.path(), stdin).expect("stdin scratch file");
    let input = fs::File::open(source.path()).expect("open stdin scratch file");
    let out = Command::new(env!("CARGO_BIN_EXE_recant"))
        .current_dir(dir)
        .arg("bindgen")
        .args(args)
        .stdin(input)
        .output()
        .expect("run recant bindgen");
    Piped {
        code: out.status.code(),
        out: String::from_utf8_lossy(&out.stdout).into_owned(),
        err: String::from_utf8_lossy(&out.stderr).into_owned(),
    }
}

fn bindgen(tree: &Tree, args: &[&str], stdin: &str) -> Piped {
    bindgen_at(tree.path(), args, stdin.as_bytes())
}

#[test]
fn bindgen_stdin_matches_file_across_languages_and_flags() {
    let tree = Tree::new("bindgen-stdin-parity", &[("a.rc", CLEAN)]);
    for lang in ["c", "rust", "py", "cpp", "go", "ts", "js"] {
        let from_file = bindgen(&tree, &["a.rc", "--lang", lang], "");
        let from_stdin = bindgen(&tree, &["-", "--lang", lang], CLEAN);
        assert_eq!(from_stdin.ok(), from_file.ok(), "{lang}");
    }
    for extra in [
        &["--opt"][..],
        &["--consts"],
        &["--opt", "--consts", "--name", "custom"],
    ] {
        let mut f_args = vec!["a.rc", "--lang", "c"];
        f_args.extend_from_slice(extra);
        let mut s_args = vec!["-", "--lang", "c"];
        s_args.extend_from_slice(extra);
        assert_eq!(
            bindgen(&tree, &s_args, CLEAN).ok(),
            bindgen(&tree, &f_args, CLEAN).ok(),
            "{extra:?}"
        );
    }
    let from_file_json = bindgen(&tree, &["a.rc", "--lang", "c", "--consts", "--json"], "");
    let from_stdin_json = bindgen(&tree, &["-", "--lang", "c", "--consts", "--json"], CLEAN);
    assert_eq!(
        from_stdin_json.ok(),
        from_file_json
            .ok()
            .replace("\"file\":\"a.rc\"", "\"file\":\"-\"")
    );
    let named_json = bindgen(
        &tree,
        &[
            "-",
            "--lang",
            "c",
            "--consts",
            "--json",
            "--stdin-filepath",
            "sub/virtual.rc",
        ],
        CLEAN,
    );
    assert_eq!(
        named_json.ok(),
        from_file_json
            .ok()
            .replace("\"file\":\"a.rc\"", "\"file\":\"sub/virtual.rc\"")
    );
    let wrote = bindgen(&tree, &["-", "--lang", "c", "--out", "out.h"], CLEAN);
    assert_eq!(wrote.ok(), "");
    assert_eq!(
        fs::read_to_string(tree.path().join("out.h")).unwrap(),
        bindgen(&tree, &["a.rc", "--lang", "c"], "").ok()
    );
    let up = bindgen(
        &tree,
        &["-", "--lang", "c", "--out", "out.h", "--check"],
        CLEAN,
    );
    assert_eq!(up.ok(), "");
    let miss = bindgen(
        &tree,
        &["-", "--lang", "c", "--out", "missing.h", "--check"],
        CLEAN,
    );
    miss.says(
        Exit::Diagnostics,
        "recant: missing.h: binding file is missing",
    );
    fs::write(tree.path().join("out.h"), "stale\n").unwrap();
    let drifted = bindgen(
        &tree,
        &["-", "--lang", "c", "--out", "out.h", "--check", "--diff"],
        CLEAN,
    );
    assert_eq!(drifted.code, Some(Exit::Diagnostics as i32));
    assert!(drifted.out.contains("--- a/out.h"), "{}", drifted.show());
    assert!(
        drifted.err.contains("out.h: binding is out of date"),
        "{}",
        drifted.show()
    );
}

#[test]
fn bindgen_stdin_zero_burn_refuses_burning_and_passes_clean() {
    let tree = Tree::new("bindgen-stdin-zero-burn", &[("clean.rc", CLEAN)]);
    let clean = bindgen(&tree, &["-", "--lang", "c", "--zero-burn"], CLEAN);
    assert_eq!(
        clean.ok(),
        bindgen(&tree, &["clean.rc", "--lang", "c"], "").ok()
    );
    let refused = bindgen(&tree, &["-", "--lang", "c", "--zero-burn"], BURN);
    refused.says(
        Exit::Diagnostics,
        "recant: error: --zero-burn failed: - contains 1 burn site(s); no binding was generated\n",
    );
    let named = bindgen(
        &tree,
        &[
            "-",
            "--lang",
            "c",
            "--zero-burn",
            "--out",
            "out.h",
            "--stdin-filepath",
            "sub/virtual.rc",
        ],
        BURN,
    );
    named.says(
        Exit::Diagnostics,
        "recant: error: --zero-burn failed: sub/virtual.rc contains 1 burn site(s); out.h was not written\n",
    );
    assert!(!tree.path().join("out.h").exists());
    let json = bindgen(
        &tree,
        &[
            "-",
            "--lang",
            "c",
            "--zero-burn",
            "--json",
            "--stdin-filepath",
            "sub/virtual.rc",
        ],
        BURN,
    );
    assert_eq!(json.code, Some(Exit::Diagnostics as i32));
    assert_eq!(json.err, "");
    assert!(json.out.contains("\"ok\":false"), "{}", json.show());
    assert!(
        json.out.contains("\"status\":\"refused\""),
        "{}",
        json.show()
    );
    assert!(
        json.out.contains("\"file\":\"sub/virtual.rc\""),
        "{}",
        json.show()
    );
    assert!(json.out.contains("\"code\":null"), "{}", json.show());
}

#[test]
fn bindgen_stdin_filepath_resolves_imports_and_names_diagnostics() {
    let tree = Tree::new(
        "bindgen-stdin-imports",
        &[("sub/lib.rc", LIB), ("sub/real.rc", IMPORTER)],
    );
    let from_file = bindgen(&tree, &["sub/real.rc", "--lang", "c", "--consts"], "");
    let from_virtual = bindgen(
        &tree,
        &[
            "-",
            "--lang",
            "c",
            "--consts",
            "--stdin-filepath",
            "sub/virtual.rc",
        ],
        IMPORTER,
    );
    assert!(!tree.path().join("sub/virtual.rc").exists());
    assert_eq!(from_virtual.ok(), from_file.ok());
    let unnamed_import = bindgen(&tree, &["-", "--lang", "c", "--consts"], IMPORTER);
    assert_eq!(unnamed_import.code, Some(Exit::Diagnostics as i32));
    assert!(
        unnamed_import.err.contains("-:"),
        "{}",
        unnamed_import.show()
    );
    let diag_named = bindgen(
        &tree,
        &["-", "--lang", "c", "--stdin-filepath", "sub/broken.rc"],
        BROKEN,
    );
    assert_eq!(diag_named.code, Some(Exit::Diagnostics as i32));
    assert_eq!(diag_named.out, "");
    assert!(
        diag_named.err.contains("sub/broken.rc:"),
        "{}",
        diag_named.show()
    );
    let diag_unnamed = bindgen(&tree, &["-", "--lang", "c"], BROKEN);
    assert_eq!(diag_unnamed.code, Some(Exit::Diagnostics as i32));
    assert!(diag_unnamed.err.contains("-:"), "{}", diag_unnamed.show());
    let bad_utf8 = bindgen_at(tree.path(), &["-", "--lang", "c"], INVALID_UTF8);
    assert_eq!(bad_utf8.code, Some(Exit::Io as i32));
    assert!(bad_utf8.err.contains("UTF-8"), "{}", bad_utf8.show());
}

#[test]
fn bindgen_literal_dash_file_and_overwrite_guard() {
    let tree = Tree::new("bindgen-stdin-dash", &[("-", BROKEN), ("b.rc", CLEAN)]);
    let piped = bindgen(&tree, &["-", "--lang", "c"], CLEAN);
    let from_b = bindgen(&tree, &["b.rc", "--lang", "c"], "");
    assert_eq!(piped.ok(), from_b.ok());
    let literal = bindgen(&tree, &["--lang", "c", "--", "-"], CLEAN);
    assert_eq!(literal.code, Some(Exit::Diagnostics as i32));
    assert!(literal.err.contains("-:"), "{}", literal.show());
    let guard_literal = bindgen(&tree, &["--lang", "c", "--out", "-", "--", "-"], CLEAN);
    guard_literal.says(Exit::Usage, "recant: --out must not replace the input file");
    assert_eq!(fs::read_to_string(tree.path().join("-")).unwrap(), BROKEN);
    let write_dash = bindgen(&tree, &["-", "--lang", "c", "--out", "-"], CLEAN);
    assert_eq!(write_dash.ok(), "");
    assert_eq!(
        fs::read_to_string(tree.path().join("-")).unwrap(),
        from_b.ok()
    );
    let abs_virtual = tree
        .path()
        .join("virtual.rc")
        .to_string_lossy()
        .into_owned();
    for args in [
        vec![
            "-",
            "--lang",
            "c",
            "--stdin-filepath",
            "b.rc",
            "--out",
            "b.rc",
        ],
        vec![
            "-",
            "--lang",
            "c",
            "--stdin-filepath",
            "b.rc",
            "--out",
            "./b.rc",
        ],
        vec![
            "-",
            "--lang",
            "c",
            "--stdin-filepath",
            "virtual.rc",
            "--out",
            "virtual.rc",
        ],
        vec![
            "-",
            "--lang",
            "c",
            "--stdin-filepath",
            "virtual.rc",
            "--out",
            "./virtual.rc",
        ],
        vec![
            "-",
            "--lang",
            "c",
            "--stdin-filepath",
            "./virtual.rc",
            "--out",
            "virtual.rc",
        ],
        vec![
            "-",
            "--lang",
            "c",
            "--stdin-filepath",
            "virtual.rc",
            "--out",
            &abs_virtual,
        ],
        vec![
            "-",
            "--lang",
            "c",
            "--stdin-filepath",
            "missing/virtual.rc",
            "--out",
            "./missing/virtual.rc",
        ],
    ] {
        let refused = bindgen_at(tree.path(), &args, INVALID_UTF8);
        refused.says(Exit::Usage, "recant: --out must not replace the input file");
    }
    assert_eq!(fs::read_to_string(tree.path().join("b.rc")).unwrap(), CLEAN);
    assert!(!tree.path().join("virtual.rc").exists());
    assert!(!tree.path().join("missing").exists());
    let ok_out = bindgen(
        &tree,
        &[
            "-",
            "--lang",
            "c",
            "--stdin-filepath",
            "b.rc",
            "--out",
            "out.h",
        ],
        CLEAN,
    );
    assert_eq!(ok_out.ok(), "");
    assert_eq!(fs::read_to_string(tree.path().join("b.rc")).unwrap(), CLEAN);
    assert_eq!(tree.names(), ["-", "b.rc", "out.h"]);
}

#[test]
fn bindgen_stdin_conflicts_are_usage_errors() {
    let tree = Tree::new("bindgen-stdin-usage", &[("b.rc", CLEAN), ("c.rc", CLEAN)]);
    let both = "stdin `-` and the file `b.rc` together: `bindgen` takes one input";
    for (args, want) in [
        (vec!["--lang", "c"], "bindgen needs FILE.rc"),
        (
            vec!["-", "-", "--lang", "c"],
            "stdin `-` cannot be given twice",
        ),
        (vec!["b.rc", "-", "--lang", "c"], both),
        (vec!["-", "b.rc", "--lang", "c"], both),
        (
            vec!["b.rc", "c.rc", "--lang", "c"],
            "bindgen takes exactly one file",
        ),
        (
            vec!["--lang", "c", "--", "b.rc", "-"],
            "bindgen takes exactly one file",
        ),
        (
            vec!["--lang", "c", "--stdin-filepath", "a.rc"],
            "bindgen needs FILE.rc",
        ),
        (
            vec!["b.rc", "--lang", "c", "--stdin-filepath", "a.rc"],
            "--stdin-filepath requires stdin `-`",
        ),
        (
            vec!["--lang", "c", "--stdin-filepath", "a.rc", "--", "-"],
            "--stdin-filepath requires stdin `-`",
        ),
        (
            vec!["-", "--lang", "c", "--stdin-filepath", ""],
            "--stdin-filepath needs a non-empty PATH",
        ),
        (
            vec!["-", "--stdin-filepath", "--lang", "c"],
            "--stdin-filepath needs a value",
        ),
        (
            vec![
                "-",
                "--lang",
                "c",
                "--stdin-filepath",
                "a.rc",
                "--stdin-filepath",
                "b.rc",
            ],
            "duplicate option --stdin-filepath",
        ),
    ] {
        let r = bindgen_at(tree.path(), &args, INVALID_UTF8);
        r.says(Exit::Usage, &format!("recant: {want} ("));
    }
    assert_eq!(tree.names(), ["b.rc", "c.rc"]);
}

#[test]
fn bindgen_help_man_and_completions_list_stdin() {
    let tree = Tree::new("bindgen-stdin-help", &[]);
    let help = recant_in(tree.path(), &["--help"]);
    assert_eq!(help.code, Exit::Ok, "{help:?}");
    for want in [
        "  recant bindgen FILE.rc --lang c|rust|python|py|cpp|c++|go|ts|typescript|js|javascript [--out FILE] [--name PREFIX]\n                 [--opt] [--consts] [--check [--diff]] [--json] [--zero-burn]\n                 [--stdin-filepath PATH] (input: FILE.rc|-)\n",
        "--stdin-filepath PATH names stdin in diagnostics, refusals and --json\n             and resolves its imports from PATH's directory\n",
    ] {
        assert!(help.out.contains(want), "{want}: {}", help.out);
    }
    let man = recant_in(tree.path(), &["man", "recant"]);
    assert_eq!((man.code, man.err.as_str()), (Exit::Ok, ""), "{man:?}");
    let text = man.out.replace("\\-", "-");
    for want in [
        ".B bindgen\nGenerate C99, C++20, Go, safe Rust or Python 3 host bindings for a Recant kernel\nPassing - instead of a file binds one source from standard input;\nafter -- it is a file named -.\n.BI --stdin-filepath \" PATH\"\nnames that source in diagnostics, refusals and JSON and resolves\nits imports from the directory of PATH.\n",
        "or in build, where it resolves imports and the project, or in bindgen, where it resolves imports",
    ] {
        assert!(text.contains(want), "{want}: {text}");
    }
    for (shell, want) in [
        (
            "bash",
            "\"--lang --out --name --opt --consts --check --json --zero-burn --diff --stdin-filepath\"",
        ),
        (
            "fish",
            "subcommand_from bindgen' -l stdin-filepath -r -d 'Name stdin (-)",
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
        .split_once("        bindgen)\n")
        .and_then(|(_, rest)| rest.split_once("\n          ;;"))
        .map(|(body, _)| body)
        .expect("zsh bindgen branch");
    assert!(
        branch.contains("'--stdin-filepath[")
            && branch.contains("or in bindgen, where it resolves imports"),
        "zsh bindgen branch: {branch}"
    );
    assert!(tree.names().is_empty(), "{:?}", tree.names());
}

#[test]
fn bindgen_manifest_dependencies_and_consts_match_file_and_stdin() {
    let manifest =
        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n\n[dependencies]\ndep = \"vendor/dep\"\n";
    let leaf = "edition \"2027\"\nconst BASE: u32 = 10\nenum Mode { Idle, Active }\nstruct Inner { v: u32 }\n";
    let lib = "edition \"2027\"\nimport \"leaf.rc\"\nconst fn offset(k: u32) -> u32 { BASE + k }\nstruct Pair { a: Inner, b: u32 }\nfn bump(x: &mut u32) {\n  x += BASE\n}\n";
    let main = "edition \"2027\"\nimport \"dep/lib.rc\" as dep\nconst N: u32 = dep::offset(5)\nconst M: dep::Mode = dep::Mode::Active\nconst P: dep::Pair = dep::Pair { a: dep::Inner { v: 7 }, b: 9 }\np: dep::Pair\nmode: dep::Mode\narr: [u32; 4]\nfn main() {\n  local scratch: [u32; 2] {\n    cant dep::bump(&mut p.b)\n    arr[0] += N\n    scratch[0] += 1\n    scratch[0] -= 1\n  } delocal scratch\n}\n";
    let tree = Tree::new(
        "bindgen-manifest-deps",
        &[
            ("recant.toml", manifest),
            ("vendor/dep/src/leaf.rc", leaf),
            ("vendor/dep/src/lib.rc", lib),
            ("main.rc", main),
        ],
    );
    for lang in ["c", "rust", "py", "cpp", "go", "ts", "js"] {
        let from_file = bindgen(&tree, &["main.rc", "--lang", lang, "--consts"], "");
        let from_stdin = bindgen(
            &tree,
            &[
                "-",
                "--lang",
                lang,
                "--consts",
                "--stdin-filepath",
                "virtual.rc",
            ],
            main,
        );
        assert_eq!(from_stdin.ok(), from_file.ok(), "{lang}");
    }
    for extra in [&["--opt", "--consts"][..], &["--zero-burn", "--consts"]] {
        let mut f_args = vec!["main.rc", "--lang", "c"];
        f_args.extend_from_slice(extra);
        let mut s_args = vec!["-", "--lang", "c", "--stdin-filepath", "virtual.rc"];
        s_args.extend_from_slice(extra);
        assert_eq!(
            bindgen(&tree, &s_args, main).ok(),
            bindgen(&tree, &f_args, "").ok(),
            "{extra:?}"
        );
    }
    let f_json = bindgen(&tree, &["main.rc", "--lang", "c", "--consts", "--json"], "");
    let s_json = bindgen(
        &tree,
        &[
            "-",
            "--lang",
            "c",
            "--consts",
            "--json",
            "--stdin-filepath",
            "virtual.rc",
        ],
        main,
    );
    assert_eq!(
        s_json.ok(),
        f_json
            .ok()
            .replace("\"file\":\"main.rc\"", "\"file\":\"virtual.rc\"")
    );
    assert!(f_json.ok().contains("\"consts\":3"), "{}", f_json.show());
    assert!(!tree.path().join("virtual.rc").exists());

    fs::write(
        tree.path().join("vendor/dep/src/leaf.rc"),
        "edition \"2027\"\nconst BASE: u32 = 10\nenum Mode { Idle, Active }\nstruct Inner { v: Missing }\n",
    )
    .expect("break imported record");
    let broken_file = bindgen(&tree, &["main.rc", "--lang", "c", "--consts"], "");
    assert_eq!(
        broken_file.code,
        Some(Exit::Diagnostics as i32),
        "{}",
        broken_file.show()
    );
    assert!(
        broken_file.err.contains("R-WF-018"),
        "{}",
        broken_file.show()
    );
    let broken_stdin = bindgen(
        &tree,
        &[
            "-",
            "--lang",
            "c",
            "--consts",
            "--stdin-filepath",
            "virtual.rc",
        ],
        main,
    );
    assert_eq!(
        broken_stdin.code,
        Some(Exit::Diagnostics as i32),
        "{}",
        broken_stdin.show()
    );
    assert!(
        broken_stdin.err.contains("R-WF-018"),
        "{}",
        broken_stdin.show()
    );
}
