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

fn json(result: &Ran, assertions: &str) {
    let file = Temp::with("lint-v2.json", &result.out);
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

fn codes(source: &str) -> Vec<String> {
    let file = Temp::with("lint-v2.rc", source);
    let result = lint(file.path(), &["--json"]);
    let mut codes: Vec<_> = result
        .out
        .split("\"code\":\"")
        .skip(1)
        .map(|rest| rest[..8].to_owned())
        .collect();
    codes.sort();
    codes
}

fn run(path: &Path) -> Ran {
    recant(&["run", path.to_str().unwrap()])
}

fn fixed(source: &str, rule: &str, count: usize) -> String {
    let file = Temp::with("lint-v2.rc", source);
    assert_eq!(
        recant(&["check", file.path().to_str().unwrap()]).code,
        Exit::Ok
    );
    let before = run(file.path());
    let detected = lint(file.path(), &["--rule", rule, "--json"]);
    assert_eq!(detected.code, Exit::Diagnostics, "{source}\n{detected:?}");
    json(
        &detected,
        &format!("assert len(s['lints']) == {count} and all(i['fixable'] for i in s['lints'])"),
    );
    let result = lint(file.path(), &["--rule", rule, "--fix", "--json"]);
    assert_eq!(result.code, Exit::Ok, "{source}\n{result:?}");
    json(
        &result,
        &format!("assert s['ok'] and s['fixed_count'] == {count}"),
    );
    let text = fs::read_to_string(file.path()).unwrap();
    assert_eq!(
        recant(&["check", file.path().to_str().unwrap()]).code,
        Exit::Ok,
        "{text}"
    );
    let after = run(file.path()).out;
    let globals = after.trim().trim_matches(['[', ']']);
    assert!(
        before
            .out
            .trim()
            .trim_start_matches('[')
            .starts_with(globals),
        "{text}\n{}\n{after}",
        before.out
    );
    let again = lint(file.path(), &["--fix", "--json"]);
    json(&again, "assert s['fixed_count'] == 0");
    assert_eq!(fs::read_to_string(file.path()).unwrap(), text);
    text
}

const HEADER: &str = "edition \"2027\"\nstruct Point { x: u32, y: u32 }\n";

fn const_fn(body: &str) -> String {
    format!(
        "{HEADER}const fn f(n: u32) -> u32 {{ {body} }}\nconst K: u32 = f(2)\nv: u32\nfn main() {{ v += K }}\n"
    )
}

#[test]
fn unused_const_mut_bindings_and_receivers_are_fixed() {
    for (body, want) in [
        ("let mut a = n; a", "let a = n; a"),
        (
            "let (mut a, b) = (n, n); a + b",
            "let (a, b) = (n, n); a + b",
        ),
        (
            "let Point { mut x, y } = Point { x: n, y: n }; x + y",
            "let Point { x, y } = Point { x: n, y: n }; x + y",
        ),
        (
            "let Point { x: mut a, .. } = Point { x: n, y: n }; a",
            "let Point { x: a, .. } = Point { x: n, y: n }; a",
        ),
        (
            "let mut a = n; let mut b = n; b += a; b",
            "let a = n; let mut b = n; b += a; b",
        ),
    ] {
        assert!(
            fixed(&const_fn(body), "LINT-009", 1).contains(want),
            "{body}"
        );
    }
    let source = format!(
        "{HEADER}enum E {{ A, B }}\nv: u32\nimpl Point {{ const fn get(mut self) -> u32 {{ self.x }} }}\nimpl E {{ const fn one(mut self) -> u32 {{ 1 }} }}\nfn main() {{ v += 1 }}\n"
    );
    let text = fixed(&source, "unused-const-mut", 2);
    assert!(text.contains("const fn get(self)") && text.contains("const fn one(self)"));
    let generic = format!(
        "{HEADER}const fn g<const N: u32>(n: u32) -> u32 {{ let mut a = n + N; a }}\nconst K: u32 = g::<3>(2)\nv: u32\nfn main() {{ v += K }}\n"
    );
    assert!(fixed(&generic, "LINT-009", 1).contains("let a = n + N"));
}

#[test]
fn mutated_const_bindings_keep_mut() {
    for body in [
        "let mut a = n; a += 1; a",
        "let mut a = n; a = 3; a",
        "let mut a = n; a *= 3; a",
        "let mut a = n; if n > 1 { a += 2 } else { a = 1 }; a",
        "let mut a = n; while a < 9 { a += 1 }; a",
        "let mut a = n; for i in 0..3 { a += i }; a",
        "let mut a = n; match n { 0 => { a = 1 }, _ => { a ^= 2 } }; a",
        "let mut p = Point { x: n, y: n }; p.x = 1; p.x",
        "let (mut a, b) = (n, n); a += b; a",
        "let mut t = (n, n); t.0 = 1; t.0",
        "let mut r = [n; 2]; r[0] = 1; r[0]",
    ] {
        assert!(codes(&const_fn(body)).is_empty(), "{body}");
    }
    let source = format!(
        "{HEADER}v: u32\nimpl Point {{ const fn bump(mut self) -> u32 {{ self.x += 1; self.x }} }}\nfn main() {{ v += 1 }}\n"
    );
    assert!(codes(&source).is_empty());
}

const LOOP_TABLES: &str = "const XS: [u32; 3] = [1, 2, 3]\nconst PAIRS: [(u32, u32); 2] = [(1, 2), (3, 4)]\nconst PTS: [Point; 2] = [Point { x: 1, y: 2 }, Point { x: 3, y: 4 }]\n";

fn const_loop(body: &str) -> String {
    format!(
        "{HEADER}{LOOP_TABLES}const fn f() -> u32 {{ let mut t = 0; {body}; t }}\nconst K: u32 = f()\nv: u32\nfn main() {{ v += K }}\n"
    )
}

#[test]
fn unused_const_mut_for_pattern_bindings_are_fixed() {
    for (body, want) in [
        ("for mut x in XS { t += x }", "for x in XS { t += x }"),
        (
            "for (mut a, b) in PAIRS { t += a + b }",
            "for (a, b) in PAIRS { t += a + b }",
        ),
        (
            "for Point { x: mut px, y } in PTS { t += px + y }",
            "for Point { x: px, y } in PTS { t += px + y }",
        ),
        (
            "for (mut a, mut b) in PAIRS { b += 1; t += a + b }",
            "for (a, mut b) in PAIRS { b += 1; t += a + b }",
        ),
    ] {
        assert!(
            fixed(&const_loop(body), "LINT-009", 1).contains(want),
            "{body}"
        );
    }
    let both = "for mut x in XS { t += x }; for (mut a, b) in PAIRS { t += a + b }";
    let text = fixed(&const_loop(both), "unused-const-mut", 2);
    assert!(text.contains("for x in XS") && text.contains("for (a, b) in PAIRS"));
}

#[test]
fn mutated_const_for_pattern_bindings_keep_mut() {
    for body in [
        "for mut x in XS { x += 1; t += x }",
        "for (mut a, b) in PAIRS { a ^= b; t += a }",
        "for Point { x: mut px, y } in PTS { px = y; t += px }",
        "for mut x in XS { if x > 1 { x -= 1 }; t += x }",
    ] {
        assert!(codes(&const_loop(body)).is_empty(), "{body}");
    }
}

fn runtime(decls: &str, body: &str) -> String {
    format!("edition \"2027\"\n{decls}\nfn main() {{\n  x += 3\n  {body}\n}}\n")
}

#[test]
fn redundant_rotates_are_removed_by_width() {
    let decls = "x: u32\nw: u64\nh: i64";
    for body in [
        "x rotl= 32 as u32",
        "x rotr= 64 as u32",
        "x rotl= (32 as u32)",
        "w rotl= 64",
        "w rotr= 128",
        "w rotl= 0x40",
        "w rotl= 64 as u64",
        "h rotl= 64",
    ] {
        let text = fixed(&runtime(decls, body), "redundant-rotate", 1);
        assert!(!text.contains("rot"), "{body}: {text}");
    }
    let records = "edition \"2027\"\nstruct S { f: u64, g: u32 }\ntype W = u64\nx: u32\ns: S\nw: W\nfn main() {\n  x += 3\n  s.f rotl= 64\n  s.g rotr= 32 as u32\n  w rotl= 128\n}\n";
    fixed(records, "LINT-010", 3);
    let legacy = "x y\nprocedure main\n  x += 3;\n  x rotl= 32;\n  y rotr= 0x40;\n  x rotl= (64)\n";
    assert_eq!(
        fixed(legacy, "LINT-010", 3),
        "x y\nprocedure main\n  x += 3\n"
    );
    let sole = "x\nprocedure main\n  x rotl= 32\n";
    assert_eq!(fixed(sole, "LINT-010", 1), "x\nprocedure main\n  skip\n");
}

#[test]
fn rotations_that_change_bits_are_kept() {
    let decls = "x: u32\nw: u64";
    for body in [
        "w rotl= 32",
        "w rotr= 32 as u32",
        "w rotl= 96",
        "x rotl= 1",
        "w rotl= 63",
    ] {
        assert!(codes(&runtime(decls, body)).is_empty(), "{body}");
    }
    assert_eq!(codes(&runtime(decls, "x rotl= 0 as u32")), vec!["LINT-007"]);
    assert_eq!(codes(&runtime(decls, "w rotr= 0")), vec!["LINT-007"]);
    assert!(codes("u64 w\nprocedure main\n  w += 1;\n  w rotl= 32\n").is_empty());
    let if_let_payload = concat!(
        "edition \"2027\"\n",
        "enum Phase { Idle, Active(u64) }\n",
        "x: u32\n",
        "p: Phase\n",
        "fn a() { local v: u32 = 0 { v += 1; x ^= v; v -= 1 } delocal v = 0 }\n",
        "fn bump() { if let Phase::Active(v) = p { v rotl= 32 } }\n",
        "fn main() { cant bump() }\n",
    );
    assert!(
        !codes(if_let_payload).contains(&"LINT-010".to_owned()),
        "{:?}",
        codes(if_let_payload)
    );
    let match_and_params = concat!(
        "edition \"2027\"\n",
        "enum Phase { Idle, Active(u64), Rec { v: u64 } }\n",
        "x: u32\n",
        "p: Phase\n",
        "fn a() { local v: u32 = 0 { v += 1; x ^= v; v -= 1 } delocal v = 0 }\n",
        "fn f(u: &mut u32) { u rotl= 32 as u32 }\n",
        "fn g(u: &mut u64) { u rotl= 32 }\n",
        "fn main() {\n",
        "  match p {\n",
        "    Phase::Active(v) => { v rotl= 32 },\n",
        "    Phase::Rec { v } => { v rotl= 32 },\n",
        "    Phase::Idle => { x rotl= 32 as u32 },\n",
        "  }\n",
        "}\n",
    );
    let file = Temp::with("scoped-widths.rc", match_and_params);
    let detected = lint(file.path(), &["--rule", "LINT-010", "--json"]);
    assert_eq!(detected.code, Exit::Diagnostics, "{detected:?}");
    json(
        &detected,
        "assert [i['line'] for i in s['lints']] == [6, 12]",
    );
    let text = fixed(match_and_params, "LINT-010", 2);
    assert!(text.contains("fn g(u: &mut u64) { u rotl= 32 }"), "{text}");
    assert!(
        text.contains("Phase::Active(v) => { v rotl= 32 }"),
        "{text}"
    );
    assert!(
        text.contains("Phase::Rec { v } => { v rotl= 32 }"),
        "{text}"
    );
}

#[test]
fn unused_local_with_run_vectors_is_advisory_and_keeps_tests_green() {
    let source = concat!(
        "edition \"2027\"\n",
        "x: u32\n",
        "fn main() {\n",
        "  local t: u32 = 0 { x += 1 } delocal t = 0\n",
        "}\n",
        "// run: [4, 0] -> [5, 0]\n",
    );
    let file = Temp::with("unused-local-run.rc", source);
    assert_eq!(
        recant(&["test", file.path().to_str().unwrap()]).code,
        Exit::Ok
    );
    let detected = lint(file.path(), &["--rule", "LINT-011", "--json"]);
    assert_eq!(detected.code, Exit::Diagnostics, "{detected:?}");
    json(
        &detected,
        "assert len(s['lints']) == 1 and not s['lints'][0]['fixable']",
    );
    let attempt = lint(file.path(), &["--rule", "LINT-011", "--fix", "--json"]);
    assert_eq!(attempt.code, Exit::Diagnostics, "{attempt:?}");
    json(&attempt, "assert not s['ok'] and s['fixed_count'] == 0");
    assert_eq!(fs::read_to_string(file.path()).unwrap(), source);
    assert_eq!(
        recant(&["test", file.path().to_str().unwrap()]).code,
        Exit::Ok
    );
}

#[test]
fn unused_locals_unwrap_to_their_bodies() {
    for (body, count) in [
        ("local t: u32 = 0 { x += 1 } delocal t = 0", 1),
        ("local t = 5 { x += 1 } delocal t = 5", 1),
        ("local secret t: u32 = 0 { y += 1 } delocal t = 0", 1),
        (
            "local p: Point = Point { x: 1, y: 2 } { x += 1 } delocal p = Point { x: 1, y: 2 }",
            1,
        ),
        ("local p: Point { x += 1 } delocal p", 1),
        (
            "local t: u32 = 0 { local u: u32 = 1 { x += 1 } delocal u = 1 } delocal t = 0",
            2,
        ),
        ("local t: u32 = 0 { } delocal t = 0", 1),
    ] {
        let source = format!(
            "edition \"2027\"\nstruct Point {{ x: u32, y: u32 }}\nx: u32\nsecret y: u32\nfn main() {{\n  x += 3\n  {body}\n}}\n"
        );
        let text = fixed(&source, "unused-local", count);
        assert!(!text.contains("local"), "{body}: {text}");
    }
    let legacy = "x\nprocedure main\n  local t = 0 do x += 1 delocal t = 0\n";
    assert_eq!(
        fixed(legacy, "LINT-011", 1),
        "x\nprocedure main\n  x += 1\n"
    );
    let typed = "x\nprocedure main\n  x += 2;\n  local u32 t = 7 do x += 1; x += 1 delocal t = 7\n";
    assert_eq!(
        fixed(typed, "LINT-011", 1),
        "x\nprocedure main\n  x += 2;\n  x += 1; x += 1\n"
    );
    let modern = codes(
        "edition \"2027\"\nx: u32\nfn main() {\n  local t: u32 = 0 { x += 1 } delocal t = 0\n}\n",
    );
    assert_eq!(modern, vec!["LINT-011"]);
}

#[test]
fn used_unequal_and_impure_locals_are_kept() {
    let decls = "x: u32\ny: u32\ni: u32\na: [u32; 4]\nstruct_word: u32";
    for body in [
        "local t: u32 = 1 { x += 1 } delocal t = 2",
        "local t: u32 = 0 { x += t } delocal t = 0",
        "local t: u32 = 0 { t += 1; t -= 1 } delocal t = 0",
        "local t: u32 = a[i] { x += 1 } delocal t = a[i]",
        "local t: u32 = y / 2 { x += 1 } delocal t = y / 2",
        "local t: u32 = y { x += 1 } delocal t = y",
        "local b: [u32; 2] { x += 1 } delocal b",
    ] {
        let found = codes(&runtime(decls, body));
        assert!(!found.contains(&"LINT-011".to_owned()), "{body}: {found:?}");
    }
    let legacy = "x y\nprocedure main\n  local t = 0 do x += t delocal t = 0;\n  local u = 1 do y += 1 delocal u = 2\n";
    assert!(!codes(legacy).contains(&"LINT-011".to_owned()));
}

fn mixed() -> String {
    format!(
        "{HEADER}const fn f(n: u32) -> u32 {{ let mut a = n; a }}\nconst K: u32 = f(2)\nx: u32\nfn main() {{\n  x += K\n  x rotl= 32 as u32\n  local t: u32 = 0 {{ x += 1 }} delocal t = 0\n}}\n"
    )
}

#[test]
fn lint_v2_rules_filter_and_render_json_and_sarif() {
    let file = Temp::with("lint v2.rc", &mixed());
    let native = lint(file.path(), &["--json"]);
    assert_eq!(native.code, Exit::Diagnostics, "{native:?}");
    json(
        &native,
        "assert [(i['code'],i['name'],i['line']) for i in s['lints']] == [('LINT-009','unused-const-mut',3),('LINT-010','redundant-rotate',8),('LINT-011','unused-local',9)]",
    );
    let human = lint(file.path(), &[]);
    for rule in ["LINT-009", "LINT-010", "LINT-011"] {
        assert!(human.out.contains(rule), "{human:?}");
    }
    for (flags, want) in [
        (vec!["--rule", "LINT-010"], "['LINT-010']"),
        (
            vec!["--rule", "unused-local,unused-const-mut"],
            "['LINT-009','LINT-011']",
        ),
        (
            vec!["--exclude", "redundant-rotate"],
            "['LINT-009','LINT-011']",
        ),
        (
            vec![
                "--rule",
                "LINT-009",
                "--rule",
                "LINT-011",
                "--exclude",
                "LINT-011",
            ],
            "['LINT-009']",
        ),
    ] {
        let mut all = flags.clone();
        all.push("--json");
        json(
            &lint(file.path(), &all),
            &format!("assert [i['code'] for i in s['lints']] == {want}"),
        );
    }
    let sarif = lint(file.path(), &["--format", "sarif"]);
    json(
        &sarif,
        r#"
assert s['version']=='2.1.0' and s['$schema'].endswith('sarif-2.1.0.json')
r, = s['runs']
assert [i['id'] for i in r['tool']['driver']['rules']]==['LINT-009','LINT-010','LINT-011']
assert [i['name'] for i in r['tool']['driver']['rules']]==['unused-const-mut','redundant-rotate','unused-local']
assert [i['ruleId'] for i in r['results']]==['LINT-009','LINT-010','LINT-011']
for i in r['results']:
    assert i['level']=='warning' and i['properties']['fixable'] and not i['properties']['fixed']
    assert '%20' in i['locations'][0]['physicalLocation']['artifactLocation']['uri']
"#,
    );
    let partial = lint(file.path(), &["--fix", "--exclude", "LINT-011", "--json"]);
    assert_eq!(partial.code, Exit::Ok, "{partial:?}");
    json(&partial, "assert s['fixed_count'] == 2");
    assert!(fs::read_to_string(file.path()).unwrap().contains("local t"));
    let rest = lint(file.path(), &["--fix", "--format", "sarif"]);
    assert_eq!(rest.code, Exit::Ok, "{rest:?}");
    json(
        &rest,
        "r=s['runs'][0]; assert [i['ruleId'] for i in r['results']]==['LINT-011'] and r['results'][0]['properties']['fixed']",
    );
    assert_eq!(lint(file.path(), &[]).code, Exit::Ok);
}

#[test]
fn lint_v2_rules_appear_in_help_man_and_completions() {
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
    for shell in ["bash", "zsh", "fish"] {
        let result = recant(&["completions", shell]);
        assert_eq!(result.code, Exit::Ok, "{result:?}");
        for word in [
            "unused-const-mut",
            "redundant-rotate",
            "unused-local",
            "LINT-009",
            "LINT-010",
            "LINT-011",
        ] {
            assert!(result.out.contains(word), "{shell}: missing {word}");
        }
    }
    let file = Temp::with("lint-v2.rc", &mixed());
    for flag in ["--rule", "--exclude"] {
        assert_eq!(lint(file.path(), &[flag, "LINT-028"]).code, Exit::Usage);
    }
}
