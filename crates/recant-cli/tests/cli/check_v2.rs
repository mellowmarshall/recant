use crate::support::{Ran, Temp, examples_dir, no_tools, recant, recant_tools};
use recant_cli::exit::Exit;
use recant_cli::sarif::normalize_uri;
use std::fs;
use std::path::Path;
use std::process::Command;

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

fn json(result: &Ran, assertions: &str) {
    let file = Temp::with("check-v2.json", &result.out);
    let parsed = Command::new("python3")
        .args([
            "-I",
            "-c",
            &format!("import json,sys\ns=json.load(sys.stdin)\n{assertions}"),
        ])
        .stdin(fs::File::open(file.path()).unwrap())
        .output()
        .unwrap();
    assert!(
        parsed.status.success(),
        "{result:?}\n{}",
        String::from_utf8_lossy(&parsed.stderr)
    );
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
    json(
        &sarif,
        "assert s['version'] == '2.1.0' and s['runs'][0]['results'] == []",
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
    json(
        &r,
        "f={x['file'].split('/')[-1]:x for x in s['files']}\n\
         assert s['ok'] and s['files_checked'] == 3\n\
         assert f['extra.rc']['library'] and not f['main.rc']['library']",
    );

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
    json(
        &r,
        "assert (s['files_checked'], s['files_failed'], s['stopped_early']) == (1, 1, True)",
    );
    fs::write(d.root().join("a.rc"), GOOD).unwrap();
    fs::write(d.root().join("c.rc"), BROKEN).unwrap();
    let last = check(&[&root, "--fail-fast", "--json"]);
    assert_eq!(last.code, Exit::Diagnostics);
    json(
        &last,
        "assert (s['files_checked'], s['files_failed'], s['stopped_early']) == (3, 1, False)",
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
    json(
        &r,
        "assert list(s) == ['ok','files_checked','files_passed','files_failed','stopped_early','files']\n\
         assert (s['ok'], s['files_checked'], s['files_passed'], s['files_failed'], s['stopped_early']) == (False, 2, 1, 1, False)\n\
         a, l = s['files']\n\
         assert all(list(f) == ['file','ok','library','laws_checked','diagnostics','proofs','budgets'] for f in s['files'])\n\
         assert not a['ok'] and not a['library'] and a['diagnostics'][0]['code'] == 'R-WF-003'\n\
         assert l['ok'] and l['library'] and l['diagnostics'] == [] and l['proofs'] is None and l['budgets'] is None\n\
         assert 'L3' in l['laws_checked']",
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
    json(
        &r,
        &format!(
            "assert s['version'] == '2.1.0' and len(s['runs']) == 1\n\
             run = s['runs'][0]\n\
             ids = [x['id'] for x in run['tool']['driver']['rules']]\n\
             assert len(ids) == len(set(ids))\n\
             got = [(x['ruleId'], x['locations'][0]['physicalLocation']['artifactLocation']['uri']) for x in run['results']]\n\
             assert got == [('R-WF-003', {:?}), ('R-WF-002', {:?})], got",
            normalize_uri(&a),
            normalize_uri(&b)
        ),
    );
}

#[test]
fn check_v2_usage_errors_exit_2() {
    let d = Directory::new();
    let good = d.write("good.rc", GOOD);
    let text = d.write("notes.txt", "x");
    let empty = d.at("empty");
    fs::create_dir_all(&empty).unwrap();
    d.write("only_text/readme.txt", "x");
    let only_text = d.at("only_text");
    let cases: [&[&str]; 8] = [
        &[&empty],
        &[&only_text],
        &[&text, &good],
        &[&good, "--library", "--library"],
        &[&good, "--fail-fast", "--fail-fast"],
        &[&good, "--explain"],
        &[&empty, &good, "--explain"],
        &[&good, "--bogus"],
    ];
    for args in cases {
        let r = check(args);
        assert_eq!(r.code, Exit::Usage, "{args:?}\n{r:?}");
    }
    assert!(check(&[&empty]).err.contains("no .rc files found"));
    assert_eq!(check(&[]).code, Exit::Usage);
    assert_eq!(check(&["--json"]).code, Exit::Usage);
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
    json(
        &no_z3,
        "assert not s['ok'] and s['proofs'] is not None and s['proofs']['contract_count'] == 1 and s['proofs']['error'] is not None",
    );

    let ext_lib = d.write(
        "ext_budget_lib.rc",
        "edition \"2027\"\nx: u32\nfn step() {\n  x += 1\n}\n",
    );
    let lib_id = recant_cli::energy_budget::locate(&ext_lib).0;
    let tight = d.write("tight.budgets", &format!("{lib_id} step data<=0\n"));
    let over = check(&[&ext_lib, "--library", "--budgets", &tight, "--json"]);
    assert_eq!(over.code, Exit::Diagnostics, "{over:?}");
    json(
        &over,
        "assert not s['ok'] and s['budgets'] is not None and len(s['budgets']['refusals']) == 1 and s['budgets']['refusals'][0]['code'] == 'R-NRG-003'",
    );

    let loose = d.write("loose.budgets", &format!("{lib_id} step data<=10\n"));
    let ok = check(&[&ext_lib, "--library", "--budgets", &loose, "--json"]);
    assert_eq!(ok.code, Exit::Ok, "{ok:?}");
    json(
        &ok,
        "assert s['ok'] and s['budgets'] is not None and len(s['budgets']['entries']) == 1 and s['budgets']['entries'][0]['ok']",
    );

    let bad_main = d.write("main.budgets", &format!("{lib_id} main data<=10\n"));
    let no_main = check(&[&ext_lib, "--library", "--budgets", &bad_main]);
    assert_eq!(no_main.code, Exit::Usage, "{no_main:?}");
    assert!(
        no_main.err.contains("has no procedure `main`"),
        "{no_main:?}"
    );
}

#[test]
fn check_v2_help_completions_and_man_name_the_new_flags() {
    let help = recant(&["--help"]);
    assert!(help.out.contains("recant check PATH..."), "{}", help.out);
    for flag in ["--library", "--fail-fast"] {
        assert!(help.out.contains(flag), "{flag}");
        for shell in ["bash", "zsh", "fish"] {
            let r = recant(&["completions", shell]);
            assert_eq!(r.code, Exit::Ok);
            let name = flag.trim_start_matches('-');
            assert!(
                r.out.contains(flag) || r.out.contains(name),
                "{shell} {flag}"
            );
        }
        let man = recant(&["man"]);
        assert_eq!(man.code, Exit::Ok);
        assert!(man.out.contains(&flag.replace('-', "\\-")), "{flag}");
    }
    let man = recant(&["man"]).out;
    assert!(
        man.contains("Check modules with no main entry point"),
        "{man}"
    );
}
