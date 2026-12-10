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
    let file = Temp::with("lint-v5.json", &result.out);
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

fn constant(items: &str, x: u32) -> String {
    format!("edition \"2027\"\n{items}\nx: u32\nfn main() {{ x += f(2) }}\n// run: [0] -> [{x}]\n")
}

fn fixed(source: &str, rule: &str, count: usize) -> String {
    let file = Temp::with("lint-v5.rc", source);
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
    let again = lint(file.path(), &["--fix", "--json"]);
    assert_eq!(again.code, Exit::Ok, "{text}\n{again:?}");
    json(&again, "assert s['lints'] == [] and s['fixed_count'] == 0");
    assert_eq!(fs::read_to_string(file.path()).unwrap(), text);
    text
}

fn unchanged(source: &str, assertions: &str) {
    let file = Temp::with("lint-v5-kept.rc", source);
    let result = lint(file.path(), &["--fix", "--json"]);
    json(&result, assertions);
    assert_eq!(fs::read_to_string(file.path()).unwrap(), source);
}

const CLEAN: &str = "assert s['ok'] and s['lints'] == [], s";

fn advisory(code: &str) -> String {
    format!(
        "assert [(i['code'], i['fixable']) for i in s['lints']] == [('{code}', False)] and s['fixed_count'] == 0, s"
    )
}

#[test]
fn lint_v5_empty_with_unwraps_the_body() {
    for (body, run, kept) in [
        (
            "with {} do { x += 1 }",
            "[0, 3] -> [1, 3]",
            "{\n  x += 1\n}",
        ),
        (
            "with { } do { x += y }",
            "[0, 3] -> [3, 3]",
            "{\n  x += y\n}",
        ),
        (
            "x += 1; with {} do { x += 2; x += 3; }; x += 4",
            "[0, 3] -> [10, 3]",
            "x += 1; x += 2; x += 3; x += 4\n",
        ),
        (
            "with {} do {\n    x += 1\n    // keep\n    if y == 3 {\n      x += 2\n    }\n  };\n  x += 4",
            "[0, 3] -> [7, 3]",
            "{\n  x += 1\n  // keep\n  if y == 3 {\n    x += 2\n  };\n  x += 4\n}",
        ),
        (
            "with {\n  } do {\n    x += y\n  }",
            "[0, 3] -> [3, 3]",
            "{\n  x += y\n}",
        ),
        (
            "x += 1\n  with {} do {}\n  x += 2",
            "[0, 3] -> [3, 3]",
            "{\n  x += 1\n  x += 2\n}",
        ),
        (
            "if y == 0 { with {} do {} } else { x += 1 }",
            "[0, 3] -> [1, 3]",
            "if y == 0 { } else { x += 1 }",
        ),
        (
            "x += 1; with {} do {}; x += 2",
            "[0, 3] -> [3, 3]",
            "x += 1; x += 2\n",
        ),
    ] {
        let text = fixed(&program(true, body, run), "empty-with", 1);
        assert!(text.contains(kept), "{body}: {text}");
        assert!(!text.contains("with"), "{body}: {text}");
    }
    let nested = "edition \"2027\"\nx: u32\ny: u32\nfn main() {\n  with {} do { with { let t: u32 = y } do { x += t } }\n}\n";
    let text = fixed(nested, "LINT-020", 1);
    assert!(
        text.contains("\n  with { let t: u32 = y } do { x += t }\n"),
        "{text}"
    );
    for body in [
        "with { // why\n  } do { x += 1 }",
        "with {} do { // why\n    x += 1\n  }",
        "with {} do {\n    x += 1 // why\n  }",
        "with {} // why\n  do { x += 1 }",
        "with {} do { // why\n  }",
    ] {
        unchanged(
            &program(true, body, "[0, 3] -> [1, 3]"),
            &advisory("LINT-020"),
        );
    }
    unchanged(
        "edition \"2027\"\nx: u32\ny: u32\nfn main() {\n  with { let t: u32 = y } do { x += t }\n  with { let t: u32 = y } do { }\n}\n",
        CLEAN,
    );
    unchanged(
        &program(false, "with x += 1 do y += x end", "[0, 0] -> [0, 1]"),
        CLEAN,
    );
}

#[test]
fn lint_v5_identity_op_removes_identity_terms() {
    for (body, x, count, kept) in [
        ("x += y + 0", 3, 1, "x += y\n"),
        ("x += 0 + y", 3, 1, "x += y\n"),
        ("x += y - 0", 3, 1, "x += y\n"),
        ("x += y | 0", 3, 1, "x += y\n"),
        ("x += 0 | y", 3, 1, "x += y\n"),
        ("x += y ^ 0", 3, 1, "x += y\n"),
        ("x += 0 ^ y", 3, 1, "x += y\n"),
        ("x += y * 1", 3, 1, "x += y\n"),
        ("x += 1 * y", 3, 1, "x += y\n"),
        ("x += y / 1", 3, 1, "x += y\n"),
        ("x += y + (0)", 3, 1, "x += y\n"),
        ("x += y + 0x0", 3, 1, "x += y\n"),
        ("x += (0x1) * y", 3, 1, "x += y\n"),
        ("x += 0 + y + 0", 3, 2, "x += y\n"),
        ("x += y - 0 + y", 6, 1, "x += y + y\n"),
        ("x += 1 * y * 1", 3, 2, "x += y\n"),
        ("x += y / 1 * y", 9, 1, "x += y * y\n"),
        ("x += 0 + (y - 1)", 2, 1, "x += (y - 1)\n"),
        ("x += 1 * 1", 1, 1, "x += 1\n"),
        ("x += (y * 1) - 0", 3, 2, "x += (y)\n"),
        ("x += 0 | y ^ 0", 3, 2, "x += y\n"),
        ("x += y << 1 + 0", 6, 1, "x += y << 1\n"),
    ] {
        let source = program(true, body, &format!("[0, 3] -> [{x}, 3]"));
        let file = Temp::with("lint-v5-identity.rc", &source);
        assert_eq!(test(file.path()).code, Exit::Ok, "{source}");
        let detected = lint(file.path(), &["--rule", "identity-op", "--json"]);
        json(
            &detected,
            &format!(
                "assert len(s['lints']) == {count} and all(i['fixable'] for i in s['lints']), s"
            ),
        );
        let result = lint(file.path(), &["--rule", "LINT-021", "--fix", "--json"]);
        assert_eq!(result.code, Exit::Ok, "{body}\n{result:?}");
        let text = fs::read_to_string(file.path()).unwrap();
        assert!(text.contains(kept), "{body}: {text}");
        assert_eq!(test(file.path()).code, Exit::Ok, "{text}");
        let again = lint(file.path(), &["--rule", "identity-op", "--fix", "--json"]);
        json(&again, "assert s['lints'] == [] and s['fixed_count'] == 0");
        assert_eq!(fs::read_to_string(file.path()).unwrap(), text);
    }
    for body in ["x += y + 0", "x += 1 * y", "x += y ^ 0 ^ 5"] {
        let run = if body.contains('^') { 6 } else { 3 };
        let source = program(false, body, &format!("[0, 3] -> [{run}, 3]"));
        let text = fixed(&source, "identity-op", 1);
        assert!(
            text.contains("x += y\n") || text.contains("x += y ^ 5\n"),
            "{text}"
        );
    }
    let source = constant(
        "const K: u32 = 3 + 0\nconst fn f(n: u32) -> u32 { (n * 1) + (0 ^ K) }",
        5,
    );
    let text = fixed(&source, "LINT-021", 3);
    assert!(
        text.contains("const K: u32 = 3\nconst fn f(n: u32) -> u32 { (n) + (K) }"),
        "{text}"
    );
    let file = Temp::with(
        "lint-v5-zeros.rc",
        &program(true, "x += 0 + 0\n  x += y", "[0, 3] -> [3, 3]"),
    );
    json(
        &lint(file.path(), &["--rule", "identity-op", "--json"]),
        "assert [(i['code'], i['col'], i['fixable']) for i in s['lints']] == [('LINT-021', 10, True)], s",
    );
    for body in [
        "x += 0 - y",
        "x += 1 / (y + 1)",
        "x += y * 0",
        "x += y & 0",
        "x += y % 1",
        "x += y + (0 as u32)",
        "x += y + 1",
        "x += y * 2",
        "x += y / 2",
        "x += 1 - y",
        "x += y << 1",
    ] {
        unchanged(&program(true, body, "[0, 0] -> [0, 0]"), CLEAN);
    }
    unchanged(
        &program(true, "x += y + // keep\n    0", "[0, 3] -> [3, 3]"),
        &advisory("LINT-021"),
    );
    unchanged(
        &program(true, "x += 0 // keep\n    + y", "[0, 3] -> [3, 3]"),
        &advisory("LINT-021"),
    );
}

#[test]
fn lint_v5_redundant_bool_cmp_keeps_or_negates_the_operand() {
    let source = constant(
        "const K: u32 = 3\nconst assert (K == 3) == true\nconst fn f(n: u32) -> u32 { let b = n > 1; let c = (n > 5) == false; let d = false == (b && c); if b == true && d != true && false != b { if true != c { 7 } else { 1 } } else { 0 } }",
        1,
    );
    let text = fixed(&source, "redundant-bool-cmp", 7);
    assert!(
        text.contains("const assert (K == 3)\n")
            && text.contains(
                "let c = !(n > 5); let d = !(b && c); if b && !d && b { if !c { 7 } else { 1 } }"
            ),
        "{text}"
    );
    let source = constant(
        "const fn f(n: u32) -> u32 { let b = n > 1; let c = !b == false; if c == true { 1 } else { 0 } }",
        1,
    );
    let text = fixed(&source, "LINT-022", 2);
    assert!(text.contains("let c = !!b; if c { 1 }"), "{text}");
    let source = constant(
        "const fn f(n: u32) -> u32 { let b = n > 1; if b == // keep\n  true { 1 } else { 0 } }",
        1,
    );
    unchanged(&source, &advisory("LINT-022"));
    for source in [
        constant(
            "const fn f(n: u32) -> u32 { let t = true == true; let u = true != false; if t && u && n > 1 { 1 } else { 0 } }",
            1,
        ),
        "edition \"2027\"\ntrue: u32\nfalse: u32\nx: u32\ny: u32\nfn main() { if x == true { y += 1 }; if false != x { y += 1 } }\n".to_owned(),
        "true x y\nprocedure main\n  if x == true then y += 1 fi\n".to_owned(),
    ] {
        unchanged(&source, CLEAN);
    }
}

#[test]
fn lint_v5_self_comparison_reports_always_true_or_false() {
    let header = "edition \"2027\"\nstruct Inner { y: u32 }\nstruct S { inner: Inner, a: u32 }\ns: S\np: (u32, u32)\na: [u32; 4]\ni: u32\nx: u32\nz: u32\n";
    for (condition, always) in [
        ("i == i", "true"),
        ("i <= i", "true"),
        ("i >= i", "true"),
        ("i != i", "false"),
        ("i < i", "false"),
        ("i > i", "false"),
        ("(i) == i", "true"),
        ("s.a < s.a", "false"),
        ("s.inner.y <= s.inner.y", "true"),
        ("p.0 > p.0", "false"),
    ] {
        let source = format!("{header}fn main() {{\n  if {condition} {{ z += 1 }}\n}}\n");
        unchanged(
            &source,
            &format!(
                "l=s['lints']\nassert [(i['code'], i['name'], i['law'], i['fixable'], i['line'], i['col']) for i in l] == [('LINT-023', 'self-comparison', 'L1', False, 11, 6)] and l[0]['message'] == 'Comparing a value with itself is always {always}', l"
            ),
        );
    }
    for condition in [
        "a[i] == a[i]",
        "i == x",
        "p.0 == p.1",
        "s.a == s.inner.y",
        "i == (i + 1)",
        "i + 1 == i + 1",
    ] {
        let source = format!("{header}fn main() {{\n  if {condition} {{ z += 1 }}\n}}\n");
        unchanged(&source, CLEAN);
    }
    unchanged(
        &program(false, "if x == x then y += 1 fi y != y", "[0, 0] -> [0, 1]"),
        "assert [(i['code'], i['message'].rsplit(' ', 1)[1]) for i in s['lints']] == [('LINT-023', 'true'), ('LINT-023', 'false')], s",
    );
    unchanged(
        &constant(
            "const fn g(n: u32) -> u32 { n }\nconst fn f(n: u32) -> u32 { if g(n) == g(n) && n < 9 { if n != n { 0 } else { 1 } } else { 2 } }",
            1,
        ),
        "assert [(i['code'], i['message'].rsplit(' ', 1)[1]) for i in s['lints']] == [('LINT-023', 'false')], s",
    );
}

#[test]
fn lint_v5_contract_and_loop_clauses_are_skipped() {
    unchanged(
        "n acc\nprocedure main\n  requires n + 0 == n && n == n\n  ensures acc * 1 == acc\n  local i = 0 do\n    from i == 0\n      invariant i <= n && i == i\n      decreases n - 0 - i\n    do\n      skip\n    loop\n      i += 1;\n      acc += i\n    until i == n\n  delocal i = n\n",
        CLEAN,
    );
    unchanged(
        "edition \"2027\"\nx: u32\ny: u32\nfn main()\n  requires x == x\n  requires y + 0 == y\n{\n  x += y\n}\n",
        CLEAN,
    );
}

#[test]
fn lint_v5_rules_select_exclude_and_report() {
    let source = "edition \"2027\"\nconst fn f(n: u32) -> u32 { let b = n > 1; if b == true { n } else { 0 } }\nx: u32\ny: u32\nfn main() {\n  with {} do { x += f(2) }\n  x += y + 0\n  if y == y { x += 1 }\n}\n";
    let file = Temp::with("lint-v5-select.rc", source);
    let all = lint(file.path(), &["--json"]);
    assert_eq!(all.code, Exit::Diagnostics, "{all:?}");
    json(
        &all,
        "assert sorted((i['code'], i['name'], i['law'], i['fixable']) for i in s['lints']) == [('LINT-020', 'empty-with', 'L1', True), ('LINT-021', 'identity-op', 'L1', True), ('LINT-022', 'redundant-bool-cmp', 'L1', True), ('LINT-023', 'self-comparison', 'L1', False)], s",
    );
    for (flags, codes) in [
        (vec!["--rule", "empty-with"], "['LINT-020']"),
        (
            vec!["--rule", "LINT-021,self-comparison"],
            "['LINT-021', 'LINT-023']",
        ),
        (
            vec!["--exclude", "LINT-020", "--exclude", "redundant-bool-cmp"],
            "['LINT-021', 'LINT-023']",
        ),
        (
            vec!["--rule", "identity-op,LINT-022", "--exclude", "LINT-021"],
            "['LINT-022']",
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
        "r=s['runs'][0]\nrules={x['id']: (x['name'], x['properties']['law']) for x in r['tool']['driver']['rules']}\nassert rules == {'LINT-020': ('empty-with', 'L1'), 'LINT-021': ('identity-op', 'L1'), 'LINT-022': ('redundant-bool-cmp', 'L1'), 'LINT-023': ('self-comparison', 'L1')}, rules\nfix=sorted((i['ruleId'], i['properties']['fixable']) for i in r['results'])\nassert fix == [('LINT-020', True), ('LINT-021', True), ('LINT-022', True), ('LINT-023', False)], fix",
    );
    let human = lint(file.path(), &[]);
    assert!(
        human.out.contains(
            "LINT-023 self-comparison [L1] (advisory): Comparing a value with itself is always true"
        ) && human.out.contains("LINT-020 empty-with [L1] (fixable)"),
        "{human:?}"
    );
    let kept = lint(file.path(), &["--exclude", "LINT-021", "--fix", "--json"]);
    json(
        &kept,
        "assert s['fixed_count'] == 2 and sorted(i['code'] for i in s['lints'] if not i['fixed']) == ['LINT-023'], s",
    );
    assert!(
        fs::read_to_string(file.path())
            .unwrap()
            .contains("x += y + 0"),
        "{kept:?}"
    );
    let result = lint(file.path(), &["--fix", "--json"]);
    assert_eq!(result.code, Exit::Diagnostics, "{result:?}");
    json(
        &result,
        "assert s['fixed_count'] == 1 and [i['code'] for i in s['lints'] if not i['fixed']] == ['LINT-023'], s",
    );
    let text = fs::read_to_string(file.path()).unwrap();
    assert!(
        text.contains("if b { n } else { 0 }")
            && text.contains("{\n  x += f(2)\n  x += y\n  if y == y { x += 1 }\n}"),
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
            result.out.replace("\\-", "-").contains("LINT-027"),
            "{args:?}"
        );
    }
    let help = recant(&["lint", "--help"]);
    for word in [
        "empty-with",
        "identity-op",
        "redundant-bool-cmp",
        "self-comparison",
    ] {
        assert!(help.out.contains(word), "help: missing {word}");
    }
    for shell in ["bash", "zsh", "fish"] {
        let result = recant(&["completions", shell]);
        assert_eq!(result.code, Exit::Ok, "{result:?}");
        for word in [
            "empty-with",
            "identity-op",
            "redundant-bool-cmp",
            "self-comparison",
            "LINT-020",
            "LINT-021",
            "LINT-022",
            "LINT-023",
        ] {
            assert!(result.out.contains(word), "{shell}: missing {word}");
        }
    }
    for flag in ["--rule", "--exclude"] {
        assert_eq!(lint(file.path(), &[flag, "LINT-028"]).code, Exit::Usage);
    }
}

#[test]
fn lint_v5_examples_stay_clean() {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../spec/lang/examples");
    let result = recant(&[
        "lint",
        root,
        "--rule",
        "LINT-020,LINT-021,LINT-022,LINT-023",
        "--json",
    ]);
    json(&result, "assert s['lints'] == [], s['lints']");
    let galois = format!("{root}/scoped/galois.rc");
    assert_eq!(lint(Path::new(&galois), &[]).code, Exit::Ok);
    assert_eq!(test(Path::new(&galois)).code, Exit::Ok);
}
