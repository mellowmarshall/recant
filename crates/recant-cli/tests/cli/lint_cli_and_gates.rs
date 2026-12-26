use crate::lint_json::parse_json;
use crate::lint_uncompute::TempDir;
use crate::support::{Ran, Temp, csv, example, examples_dir, recant, recant_in};
use recant_ast::runs::{Outcome, Run, runs};
use recant_cli::exit::Exit;
use std::fs;
use std::path::Path;

pub(crate) const FIXABLE: &str = "edition \"2027\"\nx: u32\ny: u32\nfn main() {\n  x += 0\n  x += y\n  x -= y\n}\n// run: [7, 3] -> [7, 3]\n";
pub(crate) const CLEAN: &str = "x\nprocedure main\n  x += 1\n";
pub(crate) const BROKEN: &str = "x\nprocedure main\n  x += \n";

pub(crate) fn lint(path: &Path, flags: &[&str]) -> Ran {
    let mut args = vec!["lint", path.to_str().unwrap()];
    args.extend_from_slice(flags);
    recant(&args)
}

pub(crate) fn mir(path: &Path) -> String {
    let r = recant(&["mir", path.to_str().unwrap()]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    r.out
}

pub(crate) fn run_vec(path: &Path, v: &Run, start: &[u32], backward: bool) -> Ran {
    let store = csv(start);
    let fuel = v.fuel.to_string();
    let budget = v.budget.to_string();
    let mut args = vec![
        "run",
        path.to_str().unwrap(),
        "--store",
        &store,
        "--fuel",
        &fuel,
        "--budget",
        &budget,
    ];
    if backward {
        args.push("--backward");
    }
    recant(&args)
}

pub(crate) fn write_tree(tag: &str, files: &[(&str, &str)]) -> TempDir {
    let dir = TempDir::new(tag);
    for (name, src) in files {
        let path = dir.path().join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, src).unwrap();
    }
    dir
}

pub(crate) fn manual_feistel(body: &str) -> String {
    let rep = format!(
        "local u32 p = 0 do\n      p ^= t * MUL;\n      {body};\n      p ^= t * MUL\n    delocal p = 0;"
    );
    example("scoped/with_feistel.rc").replace("with let p = t * MUL do f ^= p end;", &rep)
}

fn file_count(dir: &Path) -> usize {
    fs::read_dir(dir)
        .unwrap()
        .map(|entry| {
            let path = entry.unwrap().path();
            if path.is_dir() {
                file_count(&path)
            } else {
                usize::from(path.extension().is_some_and(|e| e == "rc"))
            }
        })
        .sum()
}

fn recoverable_burn(op: &str) -> String {
    example("memory/burn.rc")
        .replace("a b\n", "a b v\n")
        .replace("[3, 0] -> [0, 3] with horizon", "[3, 0, 0] -> [3, 3, 0]")
        .replace("[0, 0] -> [0, 0]", "[0, 0, 0] -> [0, 0, 0]")
        .replace(
            "b += a;\n    burn a",
            &format!("assert v == 0;\n    v {op} a;\n    b += a;\n    burn v"),
        )
}

#[test]
fn lint_example_tree_determinism_and_schema_parity() {
    let dir = examples_dir();
    let count = file_count(&dir);
    let human = recant_in(&dir, &["lint", "."]);
    assert_eq!(human.code, Exit::Diagnostics, "{human:?}");
    assert!(human.err.contains("memory/park_stops.rc:"), "{human:?}");
    let summary = human.out.lines().last().unwrap();
    assert!(summary.starts_with(&format!("{count} files,")), "{human:?}");
    let result = recant_in(&dir, &["lint", "--json", "."]);
    assert_eq!((result.code, &result.err), (human.code, &human.err));
    assert_eq!(result, recant_in(&dir, &["lint", "--json", "."]));
    let s = parse_json(&result.out);
    assert!(s.has_keys(&["ok", "files", "lints", "fixed_count"]));
    assert!(!s.field("ok").as_bool());
    assert_eq!(s.field("files").as_i64(), count as i64);
    assert_eq!(s.field("fixed_count").as_i64(), 0);
    let lints = s.field("lints").as_arr();
    assert!(!lints.is_empty());
    let keys = [
        "file",
        "line",
        "col",
        "end_line",
        "end_col",
        "code",
        "name",
        "law",
        "severity",
        "message",
        "fixable",
        "fixed",
        "suggestion",
    ];
    let mut sites = Vec::with_capacity(lints.len());
    for i in lints {
        assert!(i.has_keys(&keys));
        assert!(i.field("file").as_str().ends_with(".rc"));
        assert_eq!(i.field("severity").as_str(), "warning");
        assert!(!i.field("fixed").as_bool());
        let start = (i.field("line").as_i64(), i.field("col").as_i64());
        let end = (i.field("end_line").as_i64(), i.field("end_col").as_i64());
        assert!(start <= end);
        sites.push((
            i.field("file").as_str(),
            start.0,
            start.1,
            end.0,
            end.1,
            i.field("code").as_str(),
        ));
    }
    let mut sorted = sites.clone();
    sorted.sort();
    assert_eq!(sites, sorted);

    let file = Temp::with("lint space.rc", FIXABLE);
    let native = lint(file.path(), &["--json"]);
    assert_eq!(native, lint(file.path(), &["--format", "json"]));
    assert_eq!(native, lint(file.path(), &["--json", "--format", "json"]));
    let plain = lint(file.path(), &["--format", "human"]);
    assert_eq!(plain, lint(file.path(), &[]));
    assert!(plain.out.contains("LINT-007") && plain.out.contains("LINT-008"));
    let parsed = parse_json(&native.out);
    let spans: Vec<_> = parsed
        .field("lints")
        .as_arr()
        .iter()
        .map(|i| {
            (
                i.field("code").as_str(),
                i.field("line").as_i64(),
                i.field("col").as_i64(),
                i.field("end_line").as_i64(),
                i.field("end_col").as_i64(),
            )
        })
        .collect();
    assert_eq!(spans, [("LINT-007", 5, 3, 5, 9), ("LINT-008", 6, 3, 7, 9)]);

    let sarif = lint(file.path(), &["--format", "sarif"]);
    assert_eq!(sarif.code, Exit::Diagnostics, "{sarif:?}");
    let s = parse_json(&sarif.out);
    assert_eq!(s.field("version").as_str(), "2.1.0");
    assert!(s.field("$schema").as_str().ends_with("sarif-2.1.0.json"));
    let runs = s.field("runs").as_arr();
    assert_eq!(runs.len(), 1);
    let driver = runs[0].field("tool").field("driver");
    assert_eq!(driver.field("name").as_str(), "recant");
    assert!(!driver.field("version").as_str().is_empty());
    let uri = driver.field("informationUri").as_str();
    assert!(uri.starts_with("https://"), "{uri}");
    let rule_ids: Vec<&str> = driver
        .field("rules")
        .as_arr()
        .iter()
        .map(|r| r.field("id").as_str())
        .collect();
    assert_eq!(rule_ids, ["LINT-007", "LINT-008"]);
    let results = runs[0].field("results").as_arr();
    assert_eq!(results.len(), 2);
    let want = [("LINT-007", 5, 3, 5, 9), ("LINT-008", 6, 3, 7, 9)];
    for (item, (code, sl, sc, el, ec)) in results.iter().zip(want) {
        assert_eq!(item.field("ruleId").as_str(), code);
        assert_eq!(item.field("level").as_str(), "warning");
        assert!(!item.field("message").field("text").as_str().is_empty());
        let props = item.field("properties");
        assert!(props.field("fixable").as_bool() && !props.field("fixed").as_bool());
        let loc = item.field("locations").as_arr()[0].field("physicalLocation");
        let art = loc.field("artifactLocation").field("uri").as_str();
        assert!(art.contains("%20"), "{art}");
        let reg = loc.field("region");
        assert_eq!(
            (
                reg.field("startLine").as_i64(),
                reg.field("startColumn").as_i64(),
                reg.field("endLine").as_i64(),
                reg.field("endColumn").as_i64(),
            ),
            (sl, sc, el, ec)
        );
    }
    let sarif_results = |r: &Ran| {
        let s = parse_json(&r.out);
        let run0 = &s.field("runs").as_arr()[0];
        run0.field("results")
            .as_arr()
            .iter()
            .map(|i| {
                (
                    i.field("ruleId").as_str().to_owned(),
                    i.field("properties").field("fixed").as_bool(),
                )
            })
            .collect::<Vec<_>>()
    };
    let filter_flags = ["--format", "sarif", "--rule", "inverse-pair"];
    let filtered = lint(file.path(), &filter_flags);
    assert_eq!(sarif_results(&filtered), [("LINT-008".to_owned(), false)]);
    let fixed = lint(file.path(), &["--format", "sarif", "--fix"]);
    assert_eq!(fixed.code, Exit::Ok, "{fixed:?}");
    assert_eq!(
        sarif_results(&fixed),
        [("LINT-007".to_owned(), true), ("LINT-008".to_owned(), true)]
    );
    let clean = lint(file.path(), &["--format", "sarif"]);
    assert_eq!(clean.code, Exit::Ok, "{clean:?}");
    assert!(sarif_results(&clean).is_empty());
}

#[test]
fn lint_burn_rewrites_and_budget_preservation() {
    for (op, inv) in [("^=", "^="), ("+=", "-="), ("-=", "+=")] {
        let src = recoverable_burn(op);
        let orig = Temp::with("burn-orig.rc", &src);
        let file = Temp::with("burn-fix.rc", &src);
        let r = lint(file.path(), &["--fix", "--json"]);
        assert_eq!(r.code, Exit::Ok, "{r:?}");
        let s = parse_json(&r.out);
        let item = &s.field("lints").as_arr()[0];
        assert_eq!(s.field("fixed_count").as_i64(), 1);
        assert_eq!(
            (item.field("code").as_str(), item.field("law").as_str()),
            ("LINT-002", "L2/L4")
        );
        let after = fs::read_to_string(file.path()).unwrap();
        assert!(after.contains(&format!("b += a;\n    v {inv} a")));
        assert!(mir(orig.path()).contains("burn") && !mir(file.path()).contains("burn"));
        for v in runs(&src).unwrap() {
            let Outcome::Ok(ref end) = v.want else {
                panic!("unexpected stopped run")
            };
            let f1 = run_vec(orig.path(), &v, &v.start, false);
            let f2 = run_vec(file.path(), &v, &v.start, false);
            assert_eq!(f1, f2);
            if v.start[0] != 0 {
                let b_orig = run_vec(orig.path(), &v, end, true);
                assert_eq!(b_orig.out.trim(), "stop SHorizon");
            }
            let rec = run_vec(file.path(), &v, end, true);
            assert_eq!(rec.out.trim(), Outcome::Ok(v.start.clone()).to_string());
        }
    }
    for (body, changed, vec_s) in [
        (
            "assert x == 0\n x += y\n burn x // keep",
            "x -= y",
            "[0, 7] -> [0, 7]",
        ),
        (
            "assert x == 0; burn x; // keep\n y += 1",
            "",
            "[0, 7] -> [0, 8]",
        ),
        (
            "if x == 0 { burn x } fi x == 0 // keep",
            "",
            "[0, 7] -> [0, 7]",
        ),
    ] {
        let base = format!("edition \"2027\"\nx: u32\ny: u32\nfn main() {{\n {body}\n}}\n");
        let f = Temp::with("modern-burn.rc", &format!("{base}// run: {vec_s}\n"));
        let r = lint(f.path(), &["--fix", "--json", "--rule", "avoidable-burn"]);
        assert_eq!(r.code, Exit::Ok, "{r:?}");
        let text = fs::read_to_string(f.path()).unwrap();
        assert!(!text.contains("burn x") && text.contains("// keep") && text.contains(changed));
        let t = recant(&["test", f.path().to_str().unwrap(), "--engine", "both"]);
        assert_eq!(t.code, Exit::Ok, "{t:?}");
    }
    let zero_burn = recoverable_burn("+=").replace(
        "v += a;\n    b += a;\n    burn v",
        "v += a;\n    b += a;\n    v -= a;\n    burn v // Keep this note",
    );
    let f = Temp::with("zero-burn.rc", &zero_burn);
    assert_eq!(lint(f.path(), &["--fix", "--json"]).code, Exit::Ok);
    let fixed = fs::read_to_string(f.path()).unwrap();
    assert!(fixed.contains("// Keep this note") && !fixed.contains("burn v"));
    let adverse =
        recoverable_burn("+=").replace("b += a;\n    burn v", "b += a;\n    a ^= 1;\n    burn v");
    for src in [example("memory/burn.rc"), adverse] {
        let f = Temp::with("unrec-burn.rc", &src);
        let r = lint(f.path(), &["--fix", "--json"]);
        assert_eq!(r.code, Exit::Ok, "{r:?}");
        assert_eq!(fs::read_to_string(f.path()).unwrap(), src);
    }
    for src in [
        recoverable_burn("+=").replace("[3, 3, 0]", "[3, 4, 0]"),
        recoverable_burn("+=").replace("[3, 3, 0]", "[3, 3, 0] with horizon"),
    ] {
        let f = Temp::with("burn-refuse.rc", &src);
        let r = lint(f.path(), &["--fix", "--json"]);
        assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
        let parsed = parse_json(&r.out);
        let item = &parsed.field("lints").as_arr()[0];
        assert!(item.field("fixable").as_bool() && !item.field("fixed").as_bool());
        assert_eq!(fs::read_to_string(f.path()).unwrap(), src);
    }
    for name in ["scoped/ekf_1d_q16.rc", "scoped/fft8_q15.rc"] {
        let src = example(name);
        let orig = Temp::with("budget-orig.rc", &src);
        let edit = Temp::with("budget-edit.rc", &src);
        let r = lint(edit.path(), &["--fix", "--json"]);
        assert!(matches!(r.code, Exit::Ok | Exit::Diagnostics) && r.err.is_empty());
        assert_eq!(mir(orig.path()), mir(edit.path()), "{name}");
        let chk = recant(&["check", edit.path().to_str().unwrap()]);
        assert_eq!(chk.code, Exit::Ok, "{name}: {chk:?}");
    }
    let tight =
        "a v\n#[budget(data <= 1)]\nprocedure main\n  assert v == 0;\n  v += a;\n  burn v\n";
    let f = Temp::with("tight-budget.rc", tight);
    let p = f.path().to_str().unwrap();
    assert_eq!(recant(&["check", p]).code, Exit::Ok);
    let r = lint(f.path(), &["--fix", "--json"]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    let parsed = parse_json(&r.out);
    let item = &parsed.field("lints").as_arr()[0];
    assert_eq!(item.field("code").as_str(), "LINT-002");
    assert!(!item.field("fixed").as_bool());
    assert_eq!(fs::read_to_string(f.path()).unwrap(), tight);
    assert_eq!(recant(&["check", p]).code, Exit::Ok);
}
