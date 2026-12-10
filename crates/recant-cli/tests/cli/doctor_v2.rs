//! `recant doctor --project DIR --strict` (#1475) on the real binary: the
//! project's manifest, sources and configured energy files are required
//! checks, `--strict` gates on the optional tools too, and bad flags or
//! project paths are usage errors.

use crate::doctor::{Dir, RECANT, doctor};
use crate::tiers::root;
use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};

const PARAMS: &str = include_str!("../../../recant-energy/params/stage2_1mhz.params");
const MANIFEST: &str = "[package]\nname = 'app'\nversion = '1'\n";
const ENERGY: &str = "[energy]\nparams = 'energy/params'\nbudgets = 'energy/budgets'\n";

pub(crate) fn run(dir: &Dir, flags: &[&str]) -> Output {
    let p = dir.path();
    let empty = p.join("empty");
    fs::create_dir_all(&empty).expect("create empty PATH dir");
    doctor(Path::new(RECANT), p, &empty, &empty, flags)
}

pub(crate) fn write(dir: &Path, file: &str, text: &str) {
    let path = dir.join(file);
    fs::create_dir_all(path.parent().expect("parent")).expect("create parent");
    fs::write(path, text).expect("write file");
}

pub(crate) fn verify(out: &Output, code: i32, script: &str, args: &[&str]) {
    assert_eq!(out.status.code(), Some(code), "{out:?}");
    assert!(out.stderr.is_empty(), "{out:?}");
    let program = format!(
        "import json, sys\ndoc = json.load(sys.stdin)\n\
         assert set(doc) == {{'status', 'required', 'optional', 'strict', 'checks'}}, doc\n\
         checks = {{c['name']: c for c in doc['checks']}}\n\
         names = [c['name'] for c in doc['checks']]\n{script}\n"
    );
    let mut child = Command::new("python3")
        .args(["-c", &program])
        .args(args)
        .stdin(Stdio::piped())
        .spawn()
        .expect("run JSON validator");
    child
        .stdin
        .take()
        .expect("validator stdin")
        .write_all(&out.stdout)
        .expect("write JSON");
    assert!(child.wait().expect("validator exit").success(), "{out:?}");
}

fn usage(dir: &Dir, flags: &[&str], expected: &str) {
    let out = run(dir, flags);
    assert_eq!(out.status.code(), Some(2), "{flags:?}: {out:?}");
    assert!(out.stdout.is_empty(), "{flags:?}: {out:?}");
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains(expected), "{flags:?}: {err}");
}

#[test]
fn doctor_project_checks_an_init_lib_project() {
    let scratch = Dir::new();
    let project = scratch.path().join("app");
    let init = Command::new(RECANT)
        .arg("init")
        .arg(&project)
        .args(["--template", "lib"])
        .output()
        .expect("run recant init");
    assert!(init.status.success(), "{init:?}");
    let dir = project.to_str().expect("UTF-8 path");
    let out = run(&scratch, &["--project", dir, "--json"]);
    verify(
        &out,
        out.status.code().unwrap_or(-1),
        r#"
dir = sys.argv[1]
assert doc["required"] == 9 and doc["strict"] is False, doc
assert names[6:9] == ["manifest", "sources", "test_roots"] and "budgets" not in checks, names
t = checks["test_roots"]
assert t["required"] and t["status"] == "ok" and t["version"] == "2 roots, 3 .rc files", t
assert t["path"] == dir, t
m, s = checks["manifest"], checks["sources"]
assert m["required"] and m["status"] == "ok" and m["version"] == "edition 2027", m
assert m["path"] == dir + "/recant.toml", m
assert s["required"] and s["status"] == "ok" and s["version"] == "3 .rc files" and s["path"] == dir, s
"#,
        &[dir],
    );
    let human = run(&scratch, &["--project", dir]);
    let text = String::from_utf8(human.stdout).expect("UTF-8");
    assert!(text.contains("(9 required, 5 optional)"), "{text}");
    assert!(
        text.contains("edition 2027") && text.contains("2 roots, 3 .rc files"),
        "{text}"
    );
}

#[test]
fn doctor_project_reports_missing_and_malformed_manifests() {
    let scratch = Dir::new();
    let empty = scratch.path().join("bare");
    fs::create_dir(&empty).expect("create bare project");
    let dir = empty.to_str().expect("UTF-8 path");
    verify(
        &run(&scratch, &["--json", "--project", dir]),
        1,
        r#"
assert doc["status"] != "ok", doc
m, s = checks["manifest"], checks["sources"]
assert m["status"] == "missing" and m["path"] is None and "recant init" in m["hint"], m
assert s["status"] == "missing" and s["path"] == sys.argv[1] and ".rc" in s["hint"], s
"#,
        &[dir],
    );
    write(&empty, "recant.toml", "[package\nname = 'app'\n");
    write(&empty, "lib/a.rc", "x\nprocedure main\n  x += 1\n");
    verify(
        &run(&scratch, &["--project", dir, "--json"]),
        1,
        r#"
m = checks["manifest"]
assert m["status"] == "mismatch" and m["path"].endswith("/recant.toml") and m["version"] is None, m
assert "recant.toml:" in m["hint"] and "]" in m["hint"], m
assert checks["sources"]["version"] == "1 .rc file", checks["sources"]
assert "budgets" not in checks and "params" not in checks, names
"#,
        &[],
    );
}

#[test]
fn doctor_project_validates_configured_energy_files() {
    let scratch = Dir::new();
    let project = scratch.path().join("energy-app");
    let dir = project.to_str().expect("UTF-8 path");
    write(&project, "recant.toml", &format!("{MANIFEST}{ENERGY}"));
    write(&project, "src/main.rc", "x\nprocedure main\n  x += 1\n");
    write(&project, "target/skip.rc", "x\n");
    write(&project, ".git/skip.rc", "x\n");
    write(&project, "energy/params", PARAMS);
    write(
        &project,
        "energy/budgets",
        "# budgets\nsrc/main.rc main data<=20\n",
    );
    let ok = run(&scratch, &["--project", dir, "--json"]);
    verify(
        &ok,
        ok.status.code().unwrap_or(-1),
        r#"
dir = sys.argv[1]
assert doc["required"] == 10 and names[6:10] == ["manifest", "sources", "budgets", "params"], names
assert checks["manifest"]["version"] == "edition 2026", checks["manifest"]
assert checks["sources"]["version"] == "1 .rc file", checks["sources"]
b, p = checks["budgets"], checks["params"]
assert b["required"] and b["status"] == "ok" and b["version"] == "1 entry", b
assert b["path"] == dir + "/energy/budgets", b
assert p["required"] and p["status"] == "ok" and p["version"] == "UNCALIBRATED", p
assert p["path"] == dir + "/energy/params", p
"#,
        &[dir],
    );

    write(&project, "energy/params", "nonsense line\n");
    write(&project, "energy/budgets", "src/main.rc main data<=\n");
    verify(
        &run(&scratch, &["--project", dir, "--json"]),
        1,
        r#"
b, p = checks["budgets"], checks["params"]
assert b["status"] == "mismatch" and b["version"] is None and "energy/budgets" in b["hint"], b
assert p["status"] == "mismatch" and p["version"] is None and "energy/params" in p["hint"], p
"#,
        &[],
    );

    fs::remove_dir_all(project.join("energy")).expect("remove energy files");
    verify(
        &run(&scratch, &["--project", dir, "--json"]),
        1,
        r#"
for name, key in (("budgets", "energy/budgets"), ("params", "energy/params")):
    c = checks[name]
    assert c["status"] == "missing" and c["path"] is None and key in c["hint"], c
    assert "configured but missing" in c["hint"], c
"#,
        &[],
    );
}

#[test]
fn doctor_strict_gates_on_optional_tools() {
    let scratch = Dir::new();
    let gate = r#"
rank = {"ok": 0, "missing": 1, "mismatch": 2}
worst = lambda cs: max((c["status"] for c in cs), key=rank.get, default="ok")
strict = sys.argv[1] == "strict"
assert doc["strict"] is strict, doc
assert all(c["status"] == "missing" for c in doc["checks"] if not c["required"]), doc
gated = doc["checks"] if strict else doc["checks"][:doc["required"]]
assert doc["status"] == worst(gated), doc
if strict:
    assert doc["status"] != "ok", doc
"#;
    let strict = run(&scratch, &["--strict", "--json"]);
    verify(&strict, 1, gate, &["strict"]);
    let plain = run(&scratch, &["--json"]);
    let code = plain.status.code().unwrap_or(-1);
    verify(&plain, code, gate, &["plain"]);
    let human = String::from_utf8(run(&scratch, &["--strict"]).stdout).expect("UTF-8");
    assert!(
        human.contains("(6 required, 5 optional, strict)"),
        "{human}"
    );
    let human = String::from_utf8(run(&scratch, &[]).stdout).expect("UTF-8");
    assert!(human.contains("(6 required, 5 optional)\n"), "{human}");
}

#[test]
fn doctor_project_and_strict_reject_bad_flags_and_paths() {
    let scratch = Dir::new();
    let p = scratch.path();
    let file = p.join("file");
    fs::write(&file, "").expect("write regular file");
    let file = file.to_str().expect("UTF-8 path");
    let missing = p.join("missing");
    let missing = missing.to_str().expect("UTF-8 path");
    let dir = p.to_str().expect("UTF-8 path");
    usage(&scratch, &["--project", missing], "is not a directory");
    usage(&scratch, &["--project", file], "is not a directory");
    usage(&scratch, &["--strict", "--strict"], "duplicate --strict");
    usage(&scratch, &["--json", "--json"], "duplicate --json");
    usage(
        &scratch,
        &["--project", dir, "--project", dir],
        "duplicate --project",
    );
    usage(&scratch, &["--project"], "--project needs a directory");
    usage(&scratch, &["--project", ""], "--project needs a directory");
    usage(
        &scratch,
        &["--project", "--json"],
        "--project needs a directory",
    );
    usage(
        &scratch,
        &["--verbose"],
        "recant doctor [--json] [--project DIR] [--strict]",
    );
    usage(
        &scratch,
        &[dir],
        "recant doctor [--json] [--project DIR] [--strict]",
    );
    let help = run(&scratch, &["--strict", "--help"]);
    assert_eq!(help.status.code(), Some(0), "{help:?}");
}

#[test]
fn doctor_v2_help_completions_and_man_list_project_and_strict() {
    let recant = |args: &[&str]| {
        let out = Command::new(RECANT)
            .args(args)
            .current_dir(root())
            .output()
            .expect("run recant");
        assert!(out.status.success(), "{args:?}: {out:?}");
        String::from_utf8(out.stdout).expect("UTF-8")
    };
    let help = recant(&["--help"]);
    assert!(
        help.contains("recant doctor [--json] [--project DIR] [--strict]"),
        "{help}"
    );
    for shell in ["bash", "zsh", "fish"] {
        let text = recant(&["completions", shell]);
        for flag in ["project", "strict"] {
            assert!(text.contains(flag), "{shell} lacks {flag}: {text}");
        }
    }
    let zsh = recant(&["completions", "zsh"]);
    assert!(
        zsh.contains("'--project[") && zsh.contains(":dir:_directories"),
        "{zsh}"
    );
    let man = recant(&["man"]);
    assert!(
        man.contains("\\-\\-project") && man.contains("\\-\\-strict"),
        "{man}"
    );
}
