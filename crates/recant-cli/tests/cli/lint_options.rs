use crate::support::{Ran, Temp, recant};
use recant_cli::exit::Exit;
use std::fs;
use std::process::Command;

fn lint(file: &Temp, flags: &[&str]) -> Ran {
    let mut args = vec!["lint", file.path().to_str().unwrap()];
    args.extend_from_slice(flags);
    recant(&args)
}

fn json(result: &Ran, assertions: &str) {
    let file = Temp::with("lint-options.json", &result.out);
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

fn source() -> &'static str {
    "edition \"2027\"\nx: u32\ny: u32\nfn main() {\n  x += 0\n  x += y\n  x -= y\n}\n// run: [7, 3] -> [7, 3]\n"
}

#[test]
fn lint_rules_select_exclude_repeat_and_combine() {
    let file = Temp::with("rule-selection.rc", source());
    for flags in [
        vec![
            "--rule",
            "zero-update,inverse-pair",
            "--exclude",
            "inverse-pair",
        ],
        vec![
            "--rule",
            "LINT-007",
            "--rule",
            "LINT-008",
            "--exclude",
            "LINT-008",
        ],
        vec!["--exclude", "LINT-008", "--exclude", "manual-uncompute"],
        vec!["--exclude", "inverse-pair,manual-uncompute"],
    ] {
        let mut flags = flags;
        flags.push("--json");
        let result = lint(&file, &flags);
        assert_eq!(result.code, Exit::Diagnostics, "{result:?}");
        json(
            &result,
            "assert [i['code'] for i in s['lints']] == ['LINT-007']",
        );
    }
    for flags in [
        vec!["--rule", "LINT-001"],
        vec!["--rule", "LINT-007", "--exclude", "zero-update"],
    ] {
        assert_eq!(lint(&file, &flags).code, Exit::Ok);
    }
    let result = lint(
        &file,
        &[
            "--rule",
            "zero-update,inverse-pair",
            "--exclude",
            "inverse-pair",
            "--fix",
            "--json",
        ],
    );
    assert_eq!(result.code, Exit::Ok, "{result:?}");
    json(
        &result,
        "assert s['fixed_count'] == 1 and s['lints'][0]['code'] == 'LINT-007'",
    );
    let text = fs::read_to_string(file.path()).unwrap();
    assert!(!text.contains("x += 0"), "{text}");
    for kept in ["x += y", "x -= y"] {
        assert!(text.contains(kept), "{text}");
    }
    assert_eq!(lint(&file, &["--json"]).code, Exit::Diagnostics);
    assert_eq!(
        recant(&["test", file.path().to_str().unwrap(), "--engine", "both"]).code,
        Exit::Ok
    );
}

#[test]
fn lint_invalid_rules_formats_and_conflicts_are_usage_errors() {
    let file = Temp::with("invalid-rules.rc", source());
    for flag in ["--rule", "--exclude"] {
        for value in [
            "",
            ",",
            "zero-update,",
            ",zero-update",
            "LINT-000",
            "LINT-024",
            "LINT-099",
            "triple-swap",
            "unknown",
            "zero-update,,inverse-pair",
        ] {
            let result = lint(&file, &[flag, value, "--fix"]);
            assert_eq!(result.code, Exit::Usage, "{flag} {value}: {result:?}");
            assert!(result.err.contains("rule"), "{result:?}");
            assert_eq!(fs::read_to_string(file.path()).unwrap(), source());
        }
        assert_eq!(lint(&file, &[flag]).code, Exit::Usage);
    }
    for flags in [
        vec!["--format", "xml"],
        vec!["--format", ""],
        vec!["--format"],
        vec!["--json", "--format", "sarif"],
        vec!["--format", "human", "--json"],
    ] {
        assert_eq!(lint(&file, &flags).code, Exit::Usage);
    }
}

#[test]
fn lint_sarif_json_and_human_have_matching_rules_and_spans() {
    let file = Temp::with("lint space.rc", source());
    let native = lint(&file, &["--json"]);
    assert_eq!(native, lint(&file, &["--format", "json"]));
    assert_eq!(native, lint(&file, &["--json", "--format", "json"]));
    let human = lint(&file, &["--format", "human"]);
    assert_eq!(human, lint(&file, &[]));
    for rule in ["LINT-007", "LINT-008"] {
        assert!(human.out.contains(rule), "{human:?}");
    }
    json(
        &native,
        "assert [(i['code'],i['line'],i['col'],i['end_line'],i['end_col']) for i in s['lints']] == [('LINT-007',5,3,5,9),('LINT-008',6,3,7,9)]",
    );
    let sarif = lint(&file, &["--format", "sarif"]);
    assert_eq!(sarif.code, Exit::Diagnostics, "{sarif:?}");
    json(
        &sarif,
        r#"
assert s['version']=='2.1.0' and s['$schema'].endswith('sarif-2.1.0.json')
r, = s['runs']
d=r['tool']['driver']
assert d['name']=='recant' and d['version'] and d['informationUri'].startswith('https://')
assert [i['id'] for i in d['rules']]==['LINT-007','LINT-008']
expected=[('LINT-007',5,3,5,9),('LINT-008',6,3,7,9)]
assert len(r['results'])==2
for i,(rule,line,col,end_line,end_col) in zip(r['results'],expected):
    assert i['ruleId']==rule and i['level']=='warning' and i['message']['text']
    assert i['properties']['fixable'] and not i['properties']['fixed']
    loc=i['locations'][0]['physicalLocation']
    assert '%20' in loc['artifactLocation']['uri']
    assert loc['region']==dict(startLine=line,startColumn=col,endLine=end_line,endColumn=end_col)
"#,
    );
    let filtered = lint(&file, &["--format", "sarif", "--rule", "inverse-pair"]);
    json(
        &filtered,
        "r=s['runs'][0]; assert [i['ruleId'] for i in r['results']]==['LINT-008']; assert [i['id'] for i in r['tool']['driver']['rules']]==['LINT-008']",
    );
    let fixed = lint(&file, &["--format", "sarif", "--fix"]);
    assert_eq!(fixed.code, Exit::Ok, "{fixed:?}");
    json(
        &fixed,
        "assert len(s['runs'][0]['results'])==2 and all(i['properties']['fixed'] for i in s['runs'][0]['results'])",
    );
    let clean = lint(&file, &["--format", "sarif"]);
    assert_eq!(clean.code, Exit::Ok, "{clean:?}");
    json(&clean, "assert s['runs'][0]['results']==[]");
}

#[test]
fn lint_help_completions_and_man_list_new_options() {
    for args in [
        vec!["--help"],
        vec!["lint", "--help"],
        vec!["man", "recant"],
    ] {
        let result = recant(&args);
        assert_eq!(result.code, Exit::Ok, "{result:?}");
        let text = result.out.replace("\\-", "-");
        for word in ["--rule", "--exclude", "--format", "sarif"] {
            assert!(text.contains(word), "{args:?}: {text}");
        }
    }
    for shell in ["bash", "zsh", "fish"] {
        let result = recant(&["completions", shell]);
        assert_eq!(result.code, Exit::Ok, "{result:?}");
        for word in [
            "rule",
            "exclude",
            "format",
            "sarif",
            "zero-update",
            "inverse-pair",
            "LINT-008",
        ] {
            assert!(result.out.contains(word), "{shell}: missing {word}");
        }
    }
}

#[test]
fn lint_modern_burn_fixes_preserve_comments_and_execute() {
    for (body, changed) in [
        ("assert x == 0\n x += y\n burn x // keep", "x -= y"),
        ("assert x == 0; burn x; // keep\n y += 1", ""),
        ("if x == 0 { burn x } fi x == 0 // keep", ""),
    ] {
        let source = format!("edition \"2027\"\nx: u32\ny: u32\nfn main() {{\n {body}\n}}\n");
        let vector = if !changed.is_empty() {
            "[0, 7] -> [0, 7]"
        } else if body.contains("y += 1") {
            "[0, 7] -> [0, 8]"
        } else {
            "[0, 7] -> [0, 7]"
        };
        let file = Temp::with(
            "modern-burn.rc",
            &format!("{source}// run: {vector} with horizon\n"),
        );
        let before = recant(&["test", file.path().to_str().unwrap(), "--engine", "both"]);
        assert_eq!(before.code, Exit::Ok, "{before:?}");
        fs::write(file.path(), format!("{source}// run: {vector}\n")).unwrap();
        let result = lint(&file, &["--fix", "--json", "--rule", "avoidable-burn"]);
        assert_eq!(result.code, Exit::Ok, "{result:?}");
        json(
            &result,
            "assert s['fixed_count'] == 1 and s['lints'][0]['code']=='LINT-002'",
        );
        let text = fs::read_to_string(file.path()).unwrap();
        assert!(
            !text.contains("burn x") && text.contains("// keep") && text.contains(changed),
            "{text}"
        );
        assert_eq!(
            recant(&["test", file.path().to_str().unwrap(), "--engine", "both"]).code,
            Exit::Ok
        );
        assert_eq!(lint(&file, &["--rule", "avoidable-burn"]).code, Exit::Ok);
    }
}
