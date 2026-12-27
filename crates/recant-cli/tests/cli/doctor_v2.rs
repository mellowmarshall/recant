//! `recant doctor --project DIR --strict` (#1475) on the real binary: the
//! project's manifest, sources and configured energy files are required
//! checks, `--strict` gates on the optional tools too, and bad flags or
//! project paths are usage errors.

use crate::cli_json::{Json, parse};
use crate::doctor::{Dir, RECANT, doctor};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::process::{Command, Output};

const PARAMS: &str = include_str!("../../../recant-energy/params/stage2_1mhz.params");
const MANIFEST: &str = "[package]\nname = 'app'\nversion = '1'\n";
const ENERGY: &str = "[energy]\nparams = 'energy/params'\nbudgets = 'energy/budgets'\n";

pub(crate) struct DoctorDoc {
    pub(crate) doc: Json,
    pub(crate) checks: BTreeMap<String, Json>,
    pub(crate) names: Vec<String>,
}

impl DoctorDoc {
    pub(crate) fn check(&self, name: &str) -> &Json {
        self.checks
            .get(name)
            .unwrap_or_else(|| panic!("missing doctor check `{name}` in {:?}", self.names))
    }
}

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

pub(crate) fn parse_doctor(out: &Output, code: i32) -> DoctorDoc {
    assert_eq!(out.status.code(), Some(code), "{out:?}");
    assert!(out.stderr.is_empty(), "{out:?}");
    let text = std::str::from_utf8(&out.stdout).expect("UTF-8 JSON");
    let doc = parse(text);
    assert_eq!(
        doc.keys(),
        ["checks", "optional", "required", "status", "strict"],
        "{doc:?}"
    );
    let mut checks = BTreeMap::new();
    let mut names = Vec::new();
    for c in doc.field("checks").as_arr() {
        let name = c.field("name").as_str().to_owned();
        names.push(name.clone());
        checks.insert(name, c.clone());
    }
    DoctorDoc { doc, checks, names }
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
    let d = parse_doctor(&out, out.status.code().unwrap_or(-1));
    assert_eq!(d.doc.field("required").as_i64(), 9);
    assert!(!d.doc.field("strict").as_bool());
    assert_eq!(&d.names[6..9], ["manifest", "sources", "test_roots"]);
    assert!(!d.checks.contains_key("budgets"));
    let t = d.check("test_roots");
    assert!(
        t.field("required").as_bool()
            && t.field("status").as_str() == "ok"
            && t.field("version").as_str() == "2 roots, 3 .rc files"
            && t.field("path").as_str() == dir
    );
    let m = d.check("manifest");
    assert!(
        m.field("required").as_bool()
            && m.field("status").as_str() == "ok"
            && m.field("version").as_str() == "edition 2027"
            && m.field("path").as_str() == format!("{dir}/recant.toml")
    );
    let s = d.check("sources");
    assert!(
        s.field("required").as_bool()
            && s.field("status").as_str() == "ok"
            && s.field("version").as_str() == "3 .rc files"
            && s.field("path").as_str() == dir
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
    let d = parse_doctor(&run(&scratch, &["--json", "--project", dir]), 1);
    assert_ne!(d.doc.field("status").as_str(), "ok");
    let (m, s) = (d.check("manifest"), d.check("sources"));
    assert!(
        m.field("status").as_str() == "missing"
            && m.field("path").is_null()
            && m.field("hint").as_str().contains("recant init")
    );
    assert!(
        s.field("status").as_str() == "missing"
            && s.field("path").as_str() == dir
            && s.field("hint").as_str().contains(".rc")
    );
    write(&empty, "recant.toml", "[package\nname = 'app'\n");
    write(&empty, "lib/a.rc", "x\nprocedure main\n  x += 1\n");
    let d = parse_doctor(&run(&scratch, &["--project", dir, "--json"]), 1);
    let m = d.check("manifest");
    assert!(
        m.field("status").as_str() == "mismatch"
            && m.field("path").as_str().ends_with("/recant.toml")
            && m.field("version").is_null()
            && m.field("hint").as_str().contains("recant.toml:")
            && m.field("hint").as_str().contains(']')
    );
    assert_eq!(d.check("sources").field("version").as_str(), "1 .rc file");
    assert!(!d.checks.contains_key("budgets") && !d.checks.contains_key("params"));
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
    let d = parse_doctor(&ok, ok.status.code().unwrap_or(-1));
    assert_eq!(d.doc.field("required").as_i64(), 10);
    assert_eq!(
        &d.names[6..10],
        ["manifest", "sources", "budgets", "params"]
    );
    assert_eq!(
        d.check("manifest").field("version").as_str(),
        "edition 2026"
    );
    assert_eq!(d.check("sources").field("version").as_str(), "1 .rc file");
    let (b, p) = (d.check("budgets"), d.check("params"));
    assert!(
        b.field("required").as_bool()
            && b.field("status").as_str() == "ok"
            && b.field("version").as_str() == "1 entry"
            && b.field("path").as_str() == format!("{dir}/energy/budgets")
    );
    assert!(
        p.field("required").as_bool()
            && p.field("status").as_str() == "ok"
            && p.field("version").as_str() == "UNCALIBRATED"
            && p.field("path").as_str() == format!("{dir}/energy/params")
    );

    write(&project, "energy/params", "nonsense line\n");
    write(&project, "energy/budgets", "src/main.rc main data<=\n");
    let d = parse_doctor(&run(&scratch, &["--project", dir, "--json"]), 1);
    let (b, p) = (d.check("budgets"), d.check("params"));
    assert!(
        b.field("status").as_str() == "mismatch"
            && b.field("version").is_null()
            && b.field("hint").as_str().contains("energy/budgets")
    );
    assert!(
        p.field("status").as_str() == "mismatch"
            && p.field("version").is_null()
            && p.field("hint").as_str().contains("energy/params")
    );

    fs::remove_dir_all(project.join("energy")).expect("remove energy files");
    let d = parse_doctor(&run(&scratch, &["--project", dir, "--json"]), 1);
    for (name, key) in [("budgets", "energy/budgets"), ("params", "energy/params")] {
        let c = d.check(name);
        let hint = c.field("hint").as_str();
        assert!(
            c.field("status").as_str() == "missing"
                && c.field("path").is_null()
                && hint.contains(key)
                && hint.contains("configured but missing")
        );
    }
}

fn check_gate(d: &DoctorDoc, strict: bool) {
    let rank = |s: &str| match s {
        "ok" => 0,
        "missing" => 1,
        "mismatch" => 2,
        other => panic!("unexpected status {other}"),
    };
    assert_eq!(d.doc.field("strict").as_bool(), strict);
    let list = d.doc.field("checks").as_arr();
    assert!(
        list.iter()
            .filter(|c| !c.field("required").as_bool())
            .all(|c| c.field("status").as_str() == "missing")
    );
    let req = d.doc.field("required").as_i64() as usize;
    let gated = if strict { list } else { &list[..req] };
    let worst = gated
        .iter()
        .map(|c| c.field("status").as_str())
        .max_by_key(|s| rank(s))
        .unwrap_or("ok");
    assert_eq!(d.doc.field("status").as_str(), worst);
    if strict {
        assert_ne!(d.doc.field("status").as_str(), "ok");
    }
}

#[test]
fn doctor_strict_gates_on_optional_tools() {
    let scratch = Dir::new();
    let strict = run(&scratch, &["--strict", "--json"]);
    check_gate(&parse_doctor(&strict, 1), true);
    let plain = run(&scratch, &["--json"]);
    let code = plain.status.code().unwrap_or(-1);
    check_gate(&parse_doctor(&plain, code), false);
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
    usage(&scratch, &["--project", missing], "is not a directory");
    usage(&scratch, &["--project", file], "is not a directory");
    usage(&scratch, &["--strict", "--strict"], "duplicate --strict");
    usage(&scratch, &["--project"], "--project needs a directory");
    usage(
        &scratch,
        &["--verbose"],
        "recant doctor [--json] [--project DIR] [--strict]",
    );
    let help = run(&scratch, &["--strict", "--help"]);
    assert_eq!(help.status.code(), Some(0), "{help:?}");
}
