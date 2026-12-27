use crate::cli_json::{Json, parse};
use crate::support::{Ran, Temp, examples_dir, no_tools, recant, recant_tools};
use recant_cli::exit::Exit;
use recant_cli::sarif::normalize_uri;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

const GOOD: &str = "edition \"2027\"\nx: u32\nfn main() {\n  x += 1\n}\n";
const LIBRARY: &str = "edition \"2027\"\n\nfn bump(x: &mut u32) {\n  x += 1\n}\n";
const BROKEN_LIBRARY: &str = "edition \"2027\"\n\nfn bump(x: &mut u32) {\n  x += y\n}\n";
const BROKEN: &str = "edition \"2027\"\nx: u32\nfn main() {\n  x += y\n}\n";

struct Directory(Temp);

impl Directory {
    fn new() -> Self {
        let temp = Temp::new("check-v2");
        fs::create_dir_all(temp.path()).unwrap();
        Self(temp)
    }

    fn root(&self) -> &Path {
        self.0.path()
    }

    fn at(&self, path: &str) -> String {
        self.root().join(path).display().to_string()
    }

    fn write(&self, path: &str, text: &str) -> String {
        let full = self.root().join(path);
        fs::create_dir_all(full.parent().unwrap()).unwrap();
        fs::write(&full, text).unwrap();
        full.display().to_string()
    }
}

impl Drop for Directory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(self.root());
    }
}

fn check(args: &[&str]) -> Ran {
    let mut all = vec!["check"];
    all.extend_from_slice(args);
    recant(&all)
}

fn json_of(result: &Ran) -> Json {
    parse(&result.out)
}

fn files_of(result: &Ran) -> Vec<String> {
    result
        .out
        .split("{\"file\":\"")
        .skip(1)
        .map(|rest| rest[..rest.find('"').unwrap()].to_owned())
        .collect()
}

#[test]
fn check_v2_single_file_keeps_its_output_and_exit_codes() {
    let d = Directory::new();
    let good = d.write("good.rc", GOOD);
    let lib = d.write("lib.rc", LIBRARY);
    let plain = check(&[&good]);
    assert_eq!(
        (plain.code, plain.out.as_str(), plain.err.as_str()),
        (Exit::Ok, "", "")
    );
    let bare = check(&[&good, "--json"]);
    assert_eq!((bare.code, bare.out.as_str()), (Exit::Ok, "[]\n"));
    let sarif = check(&["--format", "sarif", "--", &good]);
    assert_eq!(sarif.code, Exit::Ok);
    let s = json_of(&sarif);
    assert_eq!(s.field("version").as_str(), "2.1.0");
    assert!(
        s.field("runs").as_arr()[0]
            .field("results")
            .as_arr()
            .is_empty()
    );
    let missing = check(&[&lib, "--json"]);
    assert_eq!(missing.code, Exit::Diagnostics, "{missing:?}");
    assert!(
        missing.out.starts_with("[\n{\"code\":\"R-WF-002\""),
        "{}",
        missing.out
    );
    let library = check(&[&lib, "--library", "--fail-fast"]);
    assert_eq!(
        (library.code, library.out.as_str(), library.err.as_str()),
        (Exit::Ok, "", "")
    );
}

#[test]
fn check_v2_directory_discovers_sorted_rc_files_and_skips_noise() {
    let d = Directory::new();
    d.write("z.rc", GOOD);
    d.write("a/m.rc", GOOD);
    d.write("a/notes.txt", "not recant");
    d.write(".git/x.rc", BROKEN);
    d.write("target/x.rc", BROKEN);
    let root = d.root().display().to_string();
    let ok = check(&[&root, "--json"]);
    assert_eq!(ok.code, Exit::Ok, "{ok:?}");
    assert_eq!(files_of(&ok), [d.at("a/m.rc"), d.at("z.rc")]);
    let human = check(&[&root]);
    assert_eq!(
        (human.code, human.out.as_str()),
        (Exit::Ok, "Checked 2 files: 2 ok, 0 failed\n")
    );
    d.write("a/n.rc", BROKEN);
    let bad = check(&[&root]);
    assert_eq!(bad.code, Exit::Diagnostics);
    assert_eq!(bad.out, "Checked 3 files: 2 ok, 1 failed\n");
    assert!(
        bad.err
            .contains(&format!("{}:4:8: R-WF-003", d.at("a/n.rc"))),
        "{}",
        bad.err
    );
}

#[test]
fn check_v2_explicit_files_and_overlapping_paths_check_each_file_once() {
    let d = Directory::new();
    let a = d.write("a.rc", GOOD);
    let b = d.write("b.rc", GOOD);
    let both = check(&[&b, &a]);
    assert_eq!(
        (both.code, both.out.as_str()),
        (Exit::Ok, "Checked 2 files: 2 ok, 0 failed\n")
    );
    let root = d.root().display().to_string();
    let overlap = check(&[&root, &a, "--json"]);
    assert_eq!(overlap.code, Exit::Ok);
    assert_eq!(files_of(&overlap), [a, b]);
}

#[test]
fn check_v2_library_accepts_modules_without_main() {
    let d = Directory::new();
    let lib = d.write("lib.rc", LIBRARY);
    assert_eq!(check(&[&lib]).code, Exit::Diagnostics);
    assert_eq!(check(&[&lib, "--library"]).code, Exit::Ok);
    let broken = d.write("broken.rc", BROKEN_LIBRARY);
    let r = check(&[&broken, "--library", "--json"]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    assert!(r.out.contains("\"code\":\"R-WF-003\""), "{}", r.out);
    assert!(!r.out.contains("R-WF-002"), "{}", r.out);
    let human = check(&[&broken, "--library"]);
    assert!(human.err.contains("4:8: R-WF-003"), "{}", human.err);
    assert!(!human.err.contains("main"), "{}", human.err);

    let project = Directory::new();
    let made = recant(&[
        "init",
        &project.root().display().to_string(),
        "--template",
        "lib",
    ]);
    assert_eq!(made.code, Exit::Ok, "{made:?}");
    project.write("src/extra.rc", LIBRARY);
    let src = project.at("src");
    assert_eq!(check(&[&src]).code, Exit::Diagnostics);
    let r = check(&[&src, "--library", "--json"]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    let s = json_of(&r);
    assert!(s.field("ok").as_bool() && s.field("files_checked").as_i64() == 3);
    let by_name: BTreeMap<&str, &Json> = s
        .field("files")
        .as_arr()
        .iter()
        .map(|x| (x.field("file").as_str().rsplit('/').next().unwrap(), x))
        .collect();
    assert!(by_name["extra.rc"].field("library").as_bool());
    assert!(!by_name["main.rc"].field("library").as_bool());

    let scoped = examples_dir().join("scoped").display().to_string();
    assert_eq!(check(&[&scoped]).code, Exit::Diagnostics);
    let r = check(&[&scoped, "--library"]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    assert!(
        r.out.ends_with(" failed\n") && r.out.contains(", 0 failed"),
        "{}",
        r.out
    );
}

#[test]
fn check_v2_fail_fast_stops_at_the_first_failure() {
    let d = Directory::new();
    d.write("a.rc", BROKEN);
    d.write("b.rc", GOOD);
    d.write("c.rc", GOOD);
    let root = d.root().display().to_string();
    let human = check(&[&root, "--fail-fast"]);
    assert_eq!(human.code, Exit::Diagnostics);
    assert_eq!(human.out, "Checked 1 file: 0 ok, 1 failed (2 skipped)\n");
    let r = check(&[&root, "--fail-fast", "--json"]);
    assert_eq!(r.code, Exit::Diagnostics);
    let s = json_of(&r);
    assert_eq!(
        (
            s.field("files_checked").as_i64(),
            s.field("files_failed").as_i64(),
            s.field("stopped_early").as_bool(),
        ),
        (1, 1, true)
    );
    fs::write(d.root().join("a.rc"), GOOD).unwrap();
    fs::write(d.root().join("c.rc"), BROKEN).unwrap();
    let last = check(&[&root, "--fail-fast", "--json"]);
    assert_eq!(last.code, Exit::Diagnostics);
    let s = json_of(&last);
    assert_eq!(
        (
            s.field("files_checked").as_i64(),
            s.field("files_failed").as_i64(),
            s.field("stopped_early").as_bool(),
        ),
        (3, 1, false)
    );
}

#[test]
fn check_v2_json_report_has_exact_keys() {
    let d = Directory::new();
    d.write("a.rc", BROKEN);
    d.write("lib.rc", LIBRARY);
    let r = check(&[&d.root().display().to_string(), "--library", "--json"]);
    assert_eq!(r.code, Exit::Diagnostics);
    assert_eq!(r.out.lines().count(), 1);
    let s = json_of(&r);
    assert_eq!(
        s.keys(),
        [
            "files",
            "files_checked",
            "files_failed",
            "files_passed",
            "ok",
            "stopped_early",
        ]
    );
    assert_eq!(
        (
            s.field("ok").as_bool(),
            s.field("files_checked").as_i64(),
            s.field("files_passed").as_i64(),
            s.field("files_failed").as_i64(),
            s.field("stopped_early").as_bool(),
        ),
        (false, 2, 1, 1, false)
    );
    let files = s.field("files").as_arr();
    for f in files {
        assert_eq!(
            f.keys(),
            [
                "budgets",
                "diagnostics",
                "file",
                "laws_checked",
                "library",
                "ok",
                "proofs",
            ]
        );
    }
    let (a, l) = (&files[0], &files[1]);
    assert!(!a.field("ok").as_bool() && !a.field("library").as_bool());
    assert_eq!(
        a.field("diagnostics").as_arr()[0].field("code").as_str(),
        "R-WF-003"
    );
    assert!(
        l.field("ok").as_bool()
            && l.field("library").as_bool()
            && l.field("diagnostics").as_arr().is_empty()
            && l.field("proofs").is_null()
            && l.field("budgets").is_null()
    );
    assert!(
        l.field("laws_checked")
            .as_arr()
            .iter()
            .any(|x| x.as_str() == "L3")
    );
}

#[test]
fn check_v2_sarif_merges_every_file_into_one_run() {
    let d = Directory::new();
    let a = d.write("a.rc", BROKEN);
    let b = d.write("b.rc", LIBRARY);
    d.write("c.rc", GOOD);
    let r = check(&[&d.root().display().to_string(), "--format", "sarif"]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    let s = json_of(&r);
    assert_eq!(s.field("version").as_str(), "2.1.0");
    let runs = s.field("runs").as_arr();
    assert_eq!(runs.len(), 1);
    let rules = runs[0]
        .field("tool")
        .field("driver")
        .field("rules")
        .as_arr();
    let ids: Vec<&str> = rules.iter().map(|x| x.field("id").as_str()).collect();
    let uniq: BTreeSet<&str> = ids.iter().copied().collect();
    assert_eq!(ids.len(), uniq.len());
    let got: Vec<(&str, &str)> = runs[0]
        .field("results")
        .as_arr()
        .iter()
        .map(|x| {
            (
                x.field("ruleId").as_str(),
                x.field("locations").as_arr()[0]
                    .field("physicalLocation")
                    .field("artifactLocation")
                    .field("uri")
                    .as_str(),
            )
        })
        .collect();
    let want_a = normalize_uri(&a);
    let want_b = normalize_uri(&b);
    assert_eq!(
        got,
        [("R-WF-003", want_a.as_str()), ("R-WF-002", want_b.as_str())]
    );
}

#[test]
fn check_v2_usage_errors_exit_2() {
    let d = Directory::new();
    let good = d.write("good.rc", GOOD);
    let text = d.write("notes.txt", "x");
    let empty = d.at("empty");
    fs::create_dir_all(&empty).unwrap();
    let cases: [&[&str]; 5] = [
        &[&empty],
        &[&text, &good],
        &[&good, "--library", "--library"],
        &[&good, "--explain"],
        &[&good, "--bogus"],
    ];
    for args in cases {
        let r = check(args);
        assert_eq!(r.code, Exit::Usage, "{args:?}\n{r:?}");
    }
    assert!(check(&[&empty]).err.contains("no .rc files found"));
    assert_eq!(check(&[]).code, Exit::Usage);
    assert_eq!(check(&["--", &good, "--json"]).code, Exit::Usage);
}

#[test]
fn check_v2_library_enforces_budgets_deny_prove_and_params() {
    let d = Directory::new();
    let over_budget = d.write(
        "over_budget.rc",
        "edition \"2027\"\nb: u32\n#[budget(erased_bits <= 0)]\nfn leaky() {\n  burn b\n}\n",
    );
    let r = check(&[&over_budget, "--library"]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    assert!(r.err.contains("R-NRG-003"), "{r:?}");

    let deny_lib = d.write(
        "deny_lib.rc",
        "edition \"2027\"\nb: u32\n#[deny(thermodynamic_loss)]\nfn leaky() {\n  burn b\n}\n",
    );
    let r = check(&[&deny_lib, "--library"]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    assert!(r.err.contains("R-NRG-004"), "{r:?}");

    let lib = d.write("clean_lib.rc", LIBRARY);
    let bad_params = check(&[&lib, "--library", "--params", "/nonexistent"]);
    assert_eq!(bad_params.code, Exit::Usage, "{bad_params:?}");

    let contract_lib = d.write(
        "contract_lib.rc",
        "x\n\nprocedure bad\n  ensures x == old(x) + 2\n  x += 1\n",
    );
    let no_z3 = recant_tools(
        &["check", &contract_lib, "--library", "--prove", "--json"],
        &no_tools(),
    );
    assert_eq!(no_z3.code, Exit::Diagnostics, "{no_z3:?}");
    let s = json_of(&no_z3);
    assert!(!s.field("ok").as_bool());
    let proofs = s.field("proofs");
    assert!(
        !proofs.is_null()
            && proofs.field("contract_count").as_i64() == 1
            && !proofs.field("error").is_null()
    );

    let ext_lib = d.write(
        "ext_budget_lib.rc",
        "edition \"2027\"\nx: u32\nfn step() {\n  x += 1\n}\n",
    );
    let lib_id = recant_cli::energy_budget::locate(&ext_lib).0;
    let tight = d.write("tight.budgets", &format!("{lib_id} step data<=0\n"));
    let over = check(&[&ext_lib, "--library", "--budgets", &tight, "--json"]);
    assert_eq!(over.code, Exit::Diagnostics, "{over:?}");
    let s = json_of(&over);
    assert!(!s.field("ok").as_bool());
    let refusals = s.field("budgets").field("refusals").as_arr();
    assert_eq!(refusals.len(), 1);
    assert_eq!(refusals[0].field("code").as_str(), "R-NRG-003");

    let loose = d.write("loose.budgets", &format!("{lib_id} step data<=10\n"));
    let ok = check(&[&ext_lib, "--library", "--budgets", &loose, "--json"]);
    assert_eq!(ok.code, Exit::Ok, "{ok:?}");
    let s = json_of(&ok);
    assert!(s.field("ok").as_bool());
    let entries = s.field("budgets").field("entries").as_arr();
    assert!(entries.len() == 1 && entries[0].field("ok").as_bool());

    let bad_main = d.write("main.budgets", &format!("{lib_id} main data<=10\n"));
    let no_main = check(&[&ext_lib, "--library", "--budgets", &bad_main]);
    assert_eq!(no_main.code, Exit::Usage, "{no_main:?}");
    assert!(
        no_main.err.contains("has no procedure `main`"),
        "{no_main:?}"
    );
}
