use crate::support::{Ran, Temp, recant};
use recant_cli::exit::Exit;
use std::fs;
use std::path::Path;
use std::process::Command;

fn lint(path: &Path, flags: &[&str]) -> Ran {
    let mut args = vec!["lint", path.to_str().unwrap()];
    args.extend_from_slice(flags);
    recant(&args)
}

fn test(path: &Path) -> Ran {
    recant(&["test", path.to_str().unwrap(), "--engine", "both", "--opt"])
}

fn json(result: &Ran, assertions: &str) {
    let file = Temp::with("lint-v4.json", &result.out);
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

fn program(modern: bool, body: &str, run: &str) -> String {
    if modern {
        format!("edition \"2027\"\nx: u32\ny: u32\nfn main() {{\n  {body}\n}}\n// run: {run}\n")
    } else {
        format!("x y\nprocedure main\n  {body}\n// run: {run}\n")
    }
}

fn fixed(source: &str, rule: &str, count: usize) -> String {
    let file = Temp::with("lint-v4.rc", source);
    assert_eq!(test(file.path()).code, Exit::Ok, "{source}");
    let detected = lint(file.path(), &["--rule", rule, "--json"]);
    assert_eq!(detected.code, Exit::Diagnostics, "{source}\n{detected:?}");
    json(
        &detected,
        &format!("assert len(s['lints']) == {count} and all(i['fixable'] for i in s['lints']), s"),
    );
    let result = lint(file.path(), &["--rule", rule, "--fix", "--json"]);
    assert_eq!(result.code, Exit::Ok, "{source}\n{result:?}");
    json(
        &result,
        &format!("assert s['ok'] and s['fixed_count'] == {count}, s"),
    );
    let text = fs::read_to_string(file.path()).unwrap();
    assert_eq!(test(file.path()).code, Exit::Ok, "{text}");
    let again = lint(file.path(), &["--json"]);
    assert_eq!(again.code, Exit::Ok, "{text}\n{again:?}");
    json(&again, "assert s['lints'] == [] and s['fixed_count'] == 0");
    assert_eq!(fs::read_to_string(file.path()).unwrap(), text);
    text
}

fn unchanged(source: &str, assertions: &str) {
    let file = Temp::with("lint-v4-kept.rc", source);
    let result = lint(file.path(), &["--fix", "--json"]);
    json(&result, assertions);
    assert_eq!(fs::read_to_string(file.path()).unwrap(), source);
}

#[test]
fn lint_v4_redundant_match_guard_fixes_true_and_reports_false() {
    for guard in ["if 1", "if (1)", "if 0x1"] {
        let body = format!("match y {{ 1 {guard} => {{ x += 1 }}, _ => {{ x += 2 }} }}");
        let text = fixed(&program(true, &body, "[0, 1] -> [1, 1]"), "LINT-016", 1);
        assert!(text.contains("match y { 1 => { x += 1 }"), "{text}");
    }
    let body = "match y {\n    1 // one\n    if 1 => { x += 1 },\n    _ => { x += 2 }\n  }";
    let text = fixed(
        &program(true, body, "[0, 3] -> [2, 3]"),
        "redundant-match-guard",
        1,
    );
    assert!(text.contains("1 // one\n =>"), "{text}");
    let source = "edition \"2027\"\nconst fn f(n: u32) -> u32 { match n { 1 if true => { n }, 2 if (true) => { 3 }, _ => { 0 } } }\nconst fn g(n: u32) -> u32 { match n { 1 if true => n, _ => 0 } }\nx: u32\nfn main() { x += f(1) + f(2) + g(1) }\n// run: [0] -> [5]\n";
    let text = fixed(source, "redundant-match-guard", 3);
    assert!(!text.contains(" if "), "{text}");
    for body in [
        "match y { 1 if 0 => { x += 1 }, _ => { x += 2 } }",
        "match y { 1 if (0) => { x += 1 }, _ => { x += 2 } }",
    ] {
        unchanged(
            &program(true, body, "[0, 1] -> [2, 1]"),
            "l=s['lints']\nassert [i['code'] for i in l] == ['LINT-016'] and not l[0]['fixable'] and 'never run' in l[0]['message'] and s['fixed_count'] == 0, l",
        );
    }
    unchanged(
        "edition \"2027\"\nconst fn f(n: u32) -> u32 { match n { 1 if false => { n }, _ => { 0 } } }\nx: u32\nfn main() { x += f(1) }\n",
        "l=s['lints']\nassert [(i['code'], i['fixable']) for i in l] == [('LINT-016', False)], l",
    );
    for body in [
        "match y { 1 if y == 1 => { x += 1 }, _ => { x += 2 } }",
        "match y { 1 if // keep\n    1 => { x += 1 }, _ => { x += 2 } }",
    ] {
        let source = program(true, body, "[0, 1] -> [1, 1]");
        let kept = source.contains("keep");
        unchanged(
            &source,
            if kept {
                "assert [(i['code'], i['fixable'], 'always true' in i['message']) for i in s['lints']] == [('LINT-016', False, True)], s"
            } else {
                "assert s['lints'] == []"
            },
        );
    }
}

#[test]
fn lint_v4_redundant_assert_removes_literal_asserts() {
    for modern in [false, true] {
        for (body, run) in [
            ("x += 1; assert 1; x += 2", "[0, 0] -> [3, 0]"),
            ("assert (1); x += 2", "[0, 0] -> [2, 0]"),
            ("x += 2; assert 0x1", "[0, 0] -> [2, 0]"),
        ] {
            let text = fixed(&program(modern, body, run), "redundant-assert", 1);
            assert!(!text.contains("assert"), "{text}");
        }
    }
    let text = fixed(
        &program(false, "assert 1", "[0, 0] -> [0, 0]"),
        "LINT-017",
        1,
    );
    assert!(text.contains("procedure main\n  skip\n"), "{text}");
    let text = fixed(
        &program(
            true,
            "if y == 0 { assert 1 } else { x += 1 }",
            "[0, 0] -> [0, 0]",
        ),
        "LINT-017",
        1,
    );
    assert!(text.contains("if y == 0 { } else"), "{text}");
    let text = fixed(
        &program(
            true,
            "x += 1\n  assert 1 // note\n  x += 2",
            "[0, 0] -> [3, 0]",
        ),
        "LINT-017",
        1,
    );
    assert_eq!(text.matches("// note").count(), 1, "{text}");
    for source in [
        program(true, "assert x == 0; x += 1", "[0, 0] -> [1, 0]"),
        program(false, "assert x = 0; x += 1", "[0, 0] -> [1, 0]"),
        "edition \"2027\"\nconst assert true\nconst fn f(n: u32) -> u32 { assert true; n }\nx: u32\nfn main() { x += f(1) }\n".to_owned(),
        "true x\nprocedure main\n  assert true;\n  x += 1\n".to_owned(),
    ] {
        unchanged(&source, "assert s['lints'] == []");
    }
}

#[test]
fn lint_v4_double_negation_keeps_precedence_and_truthiness() {
    for (body, x, count, kept) in [
        ("x += ~~y", 1, 1, "x += y\n"),
        ("x += ~(~y)", 1, 1, "x += y\n"),
        ("x += ~~(y + 1)", 2, 1, "x += (y + 1)\n"),
        ("x += 2 * ~~(y + 1)", 4, 1, "x += 2 * (y + 1)\n"),
        ("x += ~~~y", 4294967294u32, 1, "x += ~y\n"),
        ("x += ~~~~y", 1, 1, "x += y\n"),
        ("if !!(y == 1) { x += 1 }", 1, 1, "if (y == 1) {"),
        ("if !(!(y == 1)) { x += 1 }", 1, 1, "if (y == 1) {"),
        (
            "if !!(y == 1 && y < 2) { x += 1 }",
            1,
            1,
            "if (y == 1 && y < 2) {",
        ),
        (
            "if !!(y == 1) && !!(y < 2) { x += 1 }",
            1,
            2,
            "if (y == 1) && (y < 2) {",
        ),
    ] {
        let source = program(true, body, &format!("[0, 1] -> [{x}, 1]"));
        let text = fixed(&source, "double-negation", count);
        assert!(text.contains(kept), "{body}: {text}");
    }
    let source = "edition \"2027\"\nconst fn f(n: u32) -> u32 { let ok = !!true && !!(n > 1); if ok { ~~n } else { 0 } }\nx: u32\nfn main() { x += f(2) }\n// run: [0] -> [2]\n";
    let text = fixed(source, "LINT-018", 3);
    assert!(
        text.contains("let ok = true && (n > 1); if ok { n }"),
        "{text}"
    );
    for (body, run) in [
        ("x += !!y", "[0, 5] -> [1, 5]"),
        ("x += !!(y + 1)", "[0, 5] -> [1, 5]"),
        ("x += !(!y)", "[0, 5] -> [1, 5]"),
    ] {
        unchanged(&program(false, body, run), "assert s['lints'] == []");
    }
    for body in ["x ^= ~~!!y", "x ^= ~(~(!(!y)))"] {
        let text = fixed(
            &program(false, body, "[0, 5] -> [1, 5]"),
            "double-negation",
            1,
        );
        assert!(
            text.contains("x ^= !!y\n") || text.contains("x ^= !(!y)\n"),
            "{body}: {text}"
        );
        assert!(!text.contains("x ^= y\n"), "{body}: {text}");
    }
    let file = Temp::with(
        "lint-v4-flags.rc",
        "edition \"2027\"\nb: bool\nx: u32\nfn main() { if !!b { x += 1 } }\n",
    );
    let result = lint(file.path(), &["--json"]);
    json(&result, "assert s['lints'] == []");
}

#[test]
fn lint_v4_zero_shift_removes_shift_by_zero_literals() {
    for (body, x, count, kept) in [
        ("x += y << 0", 3, 1, "x += y\n"),
        ("x += y >> 0", 3, 1, "x += y\n"),
        ("x += y << 0x0", 3, 1, "x += y\n"),
        ("x += y << (0)", 3, 1, "x += y\n"),
        ("x += y << 2 << 0", 12, 1, "x += y << 2\n"),
        ("x += y << 0 << 2", 12, 1, "x += y << 2\n"),
        ("x += y << 0 << 0", 3, 2, "x += y\n"),
        ("x += (y + 1) >> 0 & 7", 4, 1, "x += (y + 1) & 7\n"),
    ] {
        let source = program(true, body, &format!("[0, 3] -> [{x}, 3]"));
        let text = fixed(&source, "zero-shift", count);
        assert!(text.contains(kept), "{body}: {text}");
    }
    let source = "edition \"2027\"\ni: i32\nx: i32\nfn main() { x += i >>$ 0 }\n// run: [0xFFFFFFF8, 0] -> [0xFFFFFFF8, 0xFFFFFFF8]\n";
    let text = fixed(source, "LINT-019", 1);
    assert!(text.contains("x += i }"), "{text}");
    let text = fixed(
        &program(false, "x += y << 0", "[0, 3] -> [3, 3]"),
        "LINT-019",
        1,
    );
    assert!(text.contains("x += y\n"), "{text}");
    for body in [
        "x += y << 1",
        "x += y << y",
        "x += 0 << y",
        "x += y << (1 + 1)",
    ] {
        unchanged(
            &program(true, body, "[0, 0] -> [0, 0]"),
            "assert s['lints'] == []",
        );
    }
    unchanged(
        &program(true, "x += y << // keep\n    0", "[0, 3] -> [3, 3]"),
        "assert [(i['code'], i['fixable']) for i in s['lints']] == [('LINT-019', False)]",
    );
}

#[test]
fn lint_v4_rules_select_exclude_and_report() {
    let source = "edition \"2027\"\nx: u32\ny: u32\nfn main() {\n  match y { 1 if 1 => { x += 1 }, 2 if 0 => { x += 3 }, _ => { x += 2 } }\n  assert 1\n  x += ~~y\n  x += y << 0\n}\n";
    let file = Temp::with("lint-v4-select.rc", source);
    let all = lint(file.path(), &["--json"]);
    json(
        &all,
        "assert sorted(i['code'] for i in s['lints']) == ['LINT-016', 'LINT-016', 'LINT-017', 'LINT-018', 'LINT-019'], s",
    );
    for (flags, codes) in [
        (
            vec!["--rule", "redundant-match-guard"],
            "['LINT-016', 'LINT-016']",
        ),
        (
            vec!["--rule", "LINT-017,zero-shift"],
            "['LINT-017', 'LINT-019']",
        ),
        (
            vec!["--exclude", "LINT-016", "--exclude", "double-negation"],
            "['LINT-017', 'LINT-019']",
        ),
        (
            vec!["--rule", "redundant-assert,LINT-018"],
            "['LINT-017', 'LINT-018']",
        ),
    ] {
        let mut args = flags.clone();
        args.push("--json");
        let result = lint(file.path(), &args);
        json(
            &result,
            &format!("assert sorted(i['code'] for i in s['lints']) == {codes}, s"),
        );
    }
    let sarif = lint(file.path(), &["--format", "sarif"]);
    assert_eq!(sarif.code, Exit::Diagnostics, "{sarif:?}");
    json(
        &sarif,
        "r=s['runs'][0]\nrules={x['id']: (x['name'], x['properties']['law']) for x in r['tool']['driver']['rules']}\nassert rules == {'LINT-016': ('redundant-match-guard', 'L1'), 'LINT-017': ('redundant-assert', 'L1'), 'LINT-018': ('double-negation', 'L1'), 'LINT-019': ('zero-shift', 'L1')}, rules\nfix=sorted((i['ruleId'], i['properties']['fixable']) for i in r['results'])\nassert fix == [('LINT-016', False), ('LINT-016', True), ('LINT-017', True), ('LINT-018', True), ('LINT-019', True)], fix",
    );
    let result = lint(file.path(), &["--fix", "--json"]);
    assert_eq!(result.code, Exit::Diagnostics, "{result:?}");
    json(
        &result,
        "assert s['fixed_count'] == 4 and [i['code'] for i in s['lints'] if not i['fixed']] == ['LINT-016'], s",
    );
    let text = fs::read_to_string(file.path()).unwrap();
    assert!(
        text.contains("1 => { x += 1 }, 2 if 0 =>")
            && !text.contains("assert")
            && text.contains("x += y\n  x += y\n"),
        "{text}"
    );
    for args in [
        vec!["--help"],
        vec!["lint", "--help"],
        vec!["man", "recant"],
    ] {
        let result = recant(&args);
        assert_eq!(result.code, Exit::Ok, "{result:?}");
        assert!(
            result.out.replace("\\-", "-").contains("LINT-023"),
            "{args:?}"
        );
    }
    for shell in ["bash", "zsh", "fish"] {
        let result = recant(&["completions", shell]);
        assert_eq!(result.code, Exit::Ok, "{result:?}");
        for word in [
            "redundant-match-guard",
            "redundant-assert",
            "double-negation",
            "zero-shift",
            "LINT-016",
            "LINT-019",
        ] {
            assert!(result.out.contains(word), "{shell}: missing {word}");
        }
    }
    for flag in ["--rule", "--exclude"] {
        assert_eq!(lint(file.path(), &[flag, "LINT-024"]).code, Exit::Usage);
    }
}
