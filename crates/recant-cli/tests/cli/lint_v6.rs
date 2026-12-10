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
    let file = Temp::with("lint-v6.json", &result.out);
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
    let file = Temp::with("lint-v6.rc", source);
    assert_eq!(test(file.path()).code, Exit::Ok, "{source}");
    let detected = lint(file.path(), &["--rule", rule, "--json"]);
    assert_eq!(detected.code, Exit::Diagnostics, "{source}\n{detected:?}");
    json(
        &detected,
        &format!("assert len(s['lints']) == {count} and all(i['fixable'] for i in s['lints']), s"),
    );
    let result = lint(file.path(), &["--rule", rule, "--fix", "--json"]);
    assert_eq!(result.code, Exit::Ok, "{source}\n{result:?}");
    let text = fs::read_to_string(file.path()).unwrap();
    assert_eq!(test(file.path()).code, Exit::Ok, "{text}");
    let again = lint(file.path(), &["--rule", rule, "--fix", "--json"]);
    assert_eq!(again.code, Exit::Ok, "{text}\n{again:?}");
    json(&again, "assert s['lints'] == [] and s['fixed_count'] == 0");
    assert_eq!(fs::read_to_string(file.path()).unwrap(), text);
    text
}

fn unchanged(source: &str, assertions: &str) {
    let file = Temp::with("lint-v6-kept.rc", source);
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

const STRUCT: &str =
    "edition \"2027\"\nstruct P { a: u32, b: u32 }\np: P\nv: [u32; 4]\ni: u32\nx: u32\ny: u32\n";

#[test]
fn lint_v6_idempotent_op_removes_the_repeated_operand() {
    for (body, x, count, kept) in [
        ("x += y & y", 3, 1, "x += y\n"),
        ("x += y | y", 3, 1, "x += y\n"),
        ("x += (y) & y", 3, 1, "x += (y)\n"),
        ("x += y | (y)", 3, 1, "x += y\n"),
        ("x += 5 & y & y", 1, 1, "x += 5 & y\n"),
        ("x += y | y | 4", 7, 1, "x += y | 4\n"),
        ("x += y & y & y", 3, 2, "x += y\n"),
    ] {
        let text = fixed(
            &program(true, body, &format!("[0, 3] -> [{x}, 3]")),
            "idempotent-op",
            count,
        );
        assert!(text.contains(kept), "{body}: {text}");
    }
    let text = fixed(
        &program(false, "x += y | y", "[0, 3] -> [3, 3]"),
        "LINT-024",
        1,
    );
    assert!(text.contains("x += y\n"), "{text}");
    let text = fixed(
        &format!("{STRUCT}fn main() {{\n  x += p.a & p.a\n}}\n"),
        "idempotent-op",
        1,
    );
    assert!(text.contains("x += p.a\n"), "{text}");
    let text = fixed(
        &constant(
            "const K: u32 = 6\nconst fn f(n: u32) -> u32 { (n & n) + (K | K) }",
            8,
        ),
        "LINT-024",
        2,
    );
    assert!(text.contains("{ (n) + (K) }"), "{text}");
    for body in [
        "x += v[i] & v[i]",
        "x += p.a | p.b",
        "x += y & (y + 1)",
        "x += (y * 2) | y",
        "x += y & i",
    ] {
        unchanged(&format!("{STRUCT}fn main() {{\n  {body}\n}}\n"), CLEAN);
    }
    unchanged(
        &program(true, "x += y & // keep\n    y", "[0, 3] -> [3, 3]"),
        &advisory("LINT-024"),
    );
}

#[test]
fn lint_v6_self_cancel_reports_the_leftmost_pair() {
    for (body, message) in [
        (
            "x += y - y",
            "Subtracting a value from itself is always zero",
        ),
        (
            "x += (y) - y",
            "Subtracting a value from itself is always zero",
        ),
        (
            "x += y - y + i",
            "Subtracting a value from itself is always zero",
        ),
        (
            "x += p.a - p.a",
            "Subtracting a value from itself is always zero",
        ),
        ("x += y ^ y", "XORing a value with itself is always zero"),
        (
            "x += p.a ^ p.a",
            "XORing a value with itself is always zero",
        ),
        (
            "x += y ^ y ^ i",
            "XORing a value with itself is always zero",
        ),
    ] {
        unchanged(
            &format!("{STRUCT}fn main() {{\n  {body}\n}}\n"),
            &format!(
                "l=s['lints']\nassert [(i['code'], i['name'], i['law'], i['fixable'], i['line'], i['col']) for i in l] == [('LINT-025', 'self-cancel', 'L1', False, 9, 8)] and l[0]['message'] == '{message}' and l[0]['suggestion'] == 'Use two different values or replace with zero', l"
            ),
        );
    }
    for body in [
        "x += i - y - y",
        "x += i + y - y",
        "x += i ^ y ^ y",
        "x += v[i] - v[i]",
        "x += v[i] ^ v[i]",
        "x += p.a - p.b",
        "x += (y + 1) - (y + 1)",
    ] {
        unchanged(&format!("{STRUCT}fn main() {{\n  {body}\n}}\n"), CLEAN);
    }
    unchanged(
        &program(false, "x += y - y;\n  x += y ^ y", "[0, 3] -> [0, 3]"),
        "assert [(i['code'], i['message'].split()[0]) for i in s['lints']] == [('LINT-025', 'Subtracting'), ('LINT-025', 'XORing')], s",
    );
    unchanged(
        &constant("const fn f(n: u32) -> u32 { (n - n) + (n ^ n) + n }", 2),
        "assert [i['code'] for i in s['lints']] == ['LINT-025', 'LINT-025'], s",
    );
}

#[test]
fn lint_v6_redundant_bool_logic_keeps_boolean_coercion() {
    for (body, count, kept) in [
        ("if (y < 10) && 1 { x += 1 }", 1, "if (y < 10) { x += 1 }"),
        ("if 0 || (y == 3) { x += 1 }", 1, "if (y == 3) { x += 1 }"),
        (
            "if (y == 3) && (0x1) { x += 1 }",
            1,
            "if (y == 3) { x += 1 }",
        ),
        (
            "if y > 1 && 1 && y < 9 { x += 1 }",
            1,
            "if y > 1 && y < 9 {",
        ),
        (
            "if 0 || y > 1 || 0 || y < 9 { x += 1 }",
            2,
            "if y > 1 || y < 9 {",
        ),
    ] {
        let text = fixed(
            &program(true, body, "[0, 3] -> [1, 3]"),
            "redundant-bool-logic",
            count,
        );
        assert!(text.contains(kept), "{body}: {text}");
    }
    let text = fixed(
        &program(
            false,
            "if (y < 2) && 1 then x += 1 fi x == 1",
            "[0, 1] -> [1, 1]",
        ),
        "LINT-026",
        1,
    );
    assert!(text.contains("if (y < 2) then"), "{text}");
    let text = fixed(
        &constant(
            "const fn f(n: u32) -> u32 { let a = n > 1; let b = n < 9; let c = true && true; let d = false || false; let e = false || (!a); if a && true && b && (n < 10) && true && c && !d && e { 1 } else { 0 } }",
            0,
        ),
        "redundant-bool-logic",
        5,
    );
    assert!(
        text.contains("let c = true; let d = false; let e = (!a); if a && b && (n < 10) && c"),
        "{text}"
    );
    for source in [
        program(false, "if y && 1 then x += 1 fi x == 1", "[0, 1] -> [1, 1]"),
        program(false, "if 1 && 1 then x += 1 fi x == 1", "[0, 1] -> [1, 1]"),
        program(false, "if 0 || 0 then x += 1 fi x == 1", "[0, 1] -> [0, 1]"),
        constant(
            "const fn f(n: u32) -> u32 { let a = n > 1; if a && true { 1 } else { 0 } }",
            1,
        ),
        constant(
            "const fn f(n: u32) -> u32 { let a = n > 1; if a && 1 { 1 } else { 0 } }",
            1,
        ),
        "true false x y\nprocedure main\n  if (x == 1) && true then y += 1 fi (x == 1) && true;\n  if false || (x == 1) then y += 1 fi false || (x == 1)\n".to_owned(),
    ] {
        let file = Temp::with("lint-v6-logic.rc", &source);
        json(
            &lint(file.path(), &["--rule", "redundant-bool-logic", "--json"]),
            CLEAN,
        );
    }
    unchanged(
        &program(
            true,
            "if (y < 10) && // keep\n    1 { x += 1 }",
            "[0, 3] -> [1, 3]",
        ),
        &advisory("LINT-026"),
    );
}

#[test]
fn lint_v6_noop_const_assign_removes_the_statement() {
    let body = "let mut a = n; a += 0; a -= (0); a ^= 0; a |= 0; a <<= 0; a >>= 0; a rotl= 0; a rotr= 0; a *= 1; a /= 1; a = a; a &= a; a |= a; a += 1; a";
    let source = constant(&format!("const fn f(n: u32) -> u32 {{ {body} }}"), 3);
    let text = fixed(&source, "noop-const-assign", 13);
    assert!(text.contains("{ let mut a = n; a += 1; a }"), "{text}");
    let source = constant(
        "const fn f(n: u32) -> u32 {\n  let mut a = n\n  a += 0\n  a = a\n  a += 1\n  a\n}",
        3,
    );
    let text = fixed(&source, "LINT-027", 2);
    assert!(
        text.contains("{\n  let mut a = n\n  a += 1\n  a\n}"),
        "{text}"
    );
    let source = constant(
        "const fn f(n: u32) -> u32 { let mut a = n; if n > 1 { a += 0 } else { a += 1 }; a }",
        2,
    );
    let text = fixed(&source, "noop-const-assign", 1);
    assert!(text.contains("if n > 1 { } else { a += 1 }"), "{text}");
    let source = constant(
        "const fn f(n: u32) -> u32 {\n  let mut a = n\n  a += 0 // keep\n  a += 1\n  a\n}",
        3,
    );
    let text = fixed(&source, "noop-const-assign", 1);
    assert!(text.contains("\n  // keep\n  a += 1\n"), "{text}");
    let source = "edition \"2027\"\nstruct Point { x: u32, y: u32 }\nx: u32\nimpl Point {\n  const fn new(x: u32, y: u32) -> Self { return Self { x: x, y: y } }\n  const fn sum(mut self) -> u32 {\n    self.x = self.x\n    self.y &= self.y\n    self = self\n    self.x += 1\n    return self.x + self.y\n  }\n}\nfn main() { x += Point::new(1, 2).sum() }\n// run: [0] -> [4]\n";
    let text = fixed(source, "noop-const-assign", 3);
    assert!(
        text.contains("const fn sum(mut self) -> u32 {\n    self.x += 1\n"),
        "{text}"
    );
    let source = constant(
        "const fn f(n: u32) -> u32 {\n  let mut a = n\n  a += 0\n  a\n}",
        2,
    );
    let file = Temp::with("lint-v6-two-pass.rc", &source);
    let result = lint(file.path(), &["--fix", "--json"]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
    json(
        &result,
        "assert sorted(i['code'] for i in s['lints'] if i['fixed']) == ['LINT-009', 'LINT-027'] and s['fixed_count'] == 2, s",
    );
    let text = fs::read_to_string(file.path()).unwrap();
    assert!(text.contains("{\n  let a = n\n  a\n}"), "{text}");
    assert_eq!(test(file.path()).code, Exit::Ok, "{text}");
    for statement in [
        "b[i] += 0",
        "b[i] = b[i]",
        "a += 0 as u32",
        "a %= 1",
        "a *= 0",
        "a &= 0",
        "a ^= a",
        "a = n",
        "a += 1",
    ] {
        let source = constant(
            &format!(
                "const fn f(n: u32) -> u32 {{ let i = 0; let mut b = [n, 0]; let mut a = n; {statement}; a + b[i] }}"
            ),
            2,
        );
        let file = Temp::with("lint-v6-assign.rc", &source);
        json(
            &lint(file.path(), &["--rule", "noop-const-assign", "--json"]),
            CLEAN,
        );
    }
    unchanged(
        &constant(
            "const fn f(n: u32) -> u32 { let mut a = n; a += // keep\n  0; a += 1; a }",
            3,
        ),
        &advisory("LINT-027"),
    );
    let file = Temp::with(
        "lint-v6-runtime.rc",
        &program(true, "x += 0", "[0, 3] -> [0, 3]"),
    );
    json(
        &lint(file.path(), &["--json"]),
        "assert [i['code'] for i in s['lints']] == ['LINT-007'], s",
    );
}

#[test]
fn lint_v6_contract_and_loop_clauses_are_skipped() {
    unchanged(
        "n acc\nprocedure main\n  requires (n & n) == n && 1 && n - n == 0\n  ensures (acc | acc) == acc || 0\n  local i = 0 do\n    from i == 0\n      invariant (i ^ i) == 0 && 1\n      decreases n - i\n    do\n      skip\n    loop\n      i += 1;\n      acc += i\n    until i == n\n  delocal i = n\n",
        CLEAN,
    );
    unchanged(
        "edition \"2027\"\nx: u32\ny: u32\nfn main()\n  requires (x & x) == x\n  requires y - y == 0\n{\n  x += y\n}\n",
        CLEAN,
    );
}

#[test]
fn lint_v6_rules_select_exclude_and_report() {
    let source = "edition \"2027\"\nconst fn f(n: u32) -> u32 { let mut a = n; a += 0; a }\nx: u32\ny: u32\nfn main() {\n  x += y & y\n  x += y - y\n  if (y < 9) && 1 { x += f(2) }\n}\n";
    let file = Temp::with("lint-v6-select.rc", source);
    let all = lint(file.path(), &["--json"]);
    assert_eq!(all.code, Exit::Diagnostics, "{all:?}");
    json(
        &all,
        "assert sorted((i['code'], i['name'], i['law'], i['fixable']) for i in s['lints']) == [('LINT-024', 'idempotent-op', 'L1', True), ('LINT-025', 'self-cancel', 'L1', False), ('LINT-026', 'redundant-bool-logic', 'L1', True), ('LINT-027', 'noop-const-assign', 'L1', True)], s",
    );
    for (flags, codes) in [
        (vec!["--rule", "idempotent-op"], "['LINT-024']"),
        (
            vec!["--rule", "LINT-025,noop-const-assign"],
            "['LINT-025', 'LINT-027']",
        ),
        (
            vec!["--exclude", "LINT-024", "--exclude", "redundant-bool-logic"],
            "['LINT-025', 'LINT-027']",
        ),
        (
            vec!["--rule", "self-cancel,LINT-026", "--exclude", "LINT-025"],
            "['LINT-026']",
        ),
    ] {
        let mut args = flags.clone();
        args.push("--json");
        json(
            &lint(file.path(), &args),
            &format!("assert sorted(i['code'] for i in s['lints']) == {codes}, s"),
        );
    }
    let sarif = lint(file.path(), &["--format", "sarif"]);
    assert_eq!(sarif.code, Exit::Diagnostics, "{sarif:?}");
    json(
        &sarif,
        "r=s['runs'][0]\nrules={x['id']: (x['name'], x['properties']['law']) for x in r['tool']['driver']['rules']}\nassert rules == {'LINT-024': ('idempotent-op', 'L1'), 'LINT-025': ('self-cancel', 'L1'), 'LINT-026': ('redundant-bool-logic', 'L1'), 'LINT-027': ('noop-const-assign', 'L1')}, rules\nfix=sorted((i['ruleId'], i['properties']['fixable']) for i in r['results'])\nassert fix == [('LINT-024', True), ('LINT-025', False), ('LINT-026', True), ('LINT-027', True)], fix",
    );
    let human = lint(file.path(), &[]);
    assert!(
        human.out.contains(
            "LINT-025 self-cancel [L1] (advisory): Subtracting a value from itself is always zero"
        ) && human.out.contains("LINT-024 idempotent-op [L1] (fixable)")
            && human
                .out
                .contains("LINT-026 redundant-bool-logic [L1] (fixable)")
            && human
                .out
                .contains("LINT-027 noop-const-assign [L1] (fixable)"),
        "{human:?}"
    );
    let kept = lint(file.path(), &["--exclude", "LINT-024", "--fix", "--json"]);
    json(
        &kept,
        "assert s['fixed_count'] == 3 and sorted(i['code'] for i in s['lints'] if i['fixed']) == ['LINT-009', 'LINT-026', 'LINT-027'] and [i['code'] for i in s['lints'] if not i['fixed']] == ['LINT-025'], s",
    );
    assert!(
        fs::read_to_string(file.path())
            .unwrap()
            .contains("x += y & y"),
        "{kept:?}"
    );
    let result = lint(file.path(), &["--fix", "--json"]);
    assert_eq!(result.code, Exit::Diagnostics, "{result:?}");
    json(
        &result,
        "assert s['fixed_count'] == 1 and [i['code'] for i in s['lints'] if not i['fixed']] == ['LINT-025'], s",
    );
    let text = fs::read_to_string(file.path()).unwrap();
    assert!(
        text.contains("{ let a = n; a }")
            && text.contains("  x += y\n  x += y - y\n  if (y < 9) { x += f(2) }\n"),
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
    let words = [
        "idempotent-op",
        "self-cancel",
        "redundant-bool-logic",
        "noop-const-assign",
    ];
    for word in words {
        assert!(help.out.contains(word), "help: missing {word}");
    }
    for shell in ["bash", "zsh", "fish"] {
        let result = recant(&["completions", shell]);
        assert_eq!(result.code, Exit::Ok, "{result:?}");
        for word in words
            .into_iter()
            .chain(["LINT-024", "LINT-025", "LINT-026", "LINT-027"])
        {
            assert!(result.out.contains(word), "{shell}: missing {word}");
        }
    }
    for flag in ["--rule", "--exclude"] {
        assert_eq!(lint(file.path(), &[flag, "LINT-028"]).code, Exit::Usage);
    }
}

#[test]
fn lint_v6_examples_stay_clean() {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../spec/lang");
    let result = recant(&[
        "lint",
        &format!("{root}/examples"),
        &format!("{root}/ed2027"),
        "--rule",
        "LINT-024,LINT-025,LINT-026,LINT-027",
        "--json",
    ]);
    json(
        &result,
        "assert [(i['file'].rsplit('/', 1)[1], i['code'], i['line']) for i in s['lints']] == [('expressions.rc', 'LINT-025', 27), ('expressions.rc', 'LINT-025', 29)], s['lints']",
    );
    let records = format!("{root}/ed2027/const_fn_records.rc");
    assert_eq!(lint(Path::new(&records), &[]).code, Exit::Ok);
    assert_eq!(test(Path::new(&records)).code, Exit::Ok);
}
