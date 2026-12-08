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
    let file = Temp::with("lint-v3.json", &result.out);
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

fn program(modern: bool, body: &str) -> String {
    if modern {
        format!("edition \"2027\"\nx: u32\ny: u32\nfn main() {{\n  {body}\n}}\n")
    } else {
        format!("x y\nprocedure main\n  {body}\n")
    }
}

fn fixed(source: &str, rule: &str, count: usize) -> String {
    let file = Temp::with("lint-v3.rc", source);
    assert_eq!(test(file.path()).code, Exit::Ok, "{source}");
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
    assert_eq!(test(file.path()).code, Exit::Ok, "{text}");
    let again = lint(file.path(), &["--json"]);
    assert_eq!(again.code, Exit::Ok, "{text}\n{again:?}");
    json(&again, "assert s['lints'] == [] and s['fixed_count'] == 0");
    assert_eq!(fs::read_to_string(file.path()).unwrap(), text);
    text
}

fn unchanged(source: &str, assertions: &str) {
    let file = Temp::with("lint-v3-kept.rc", source);
    let result = lint(file.path(), &["--fix", "--json"]);
    json(&result, assertions);
    assert_eq!(fs::read_to_string(file.path()).unwrap(), source);
}

#[test]
fn lint_v3_double_swap_fixes_cancelling_pairs() {
    for modern in [false, true] {
        let separators: &[&str] = if modern {
            &["; ", "\n  ", ";\n  "]
        } else {
            &["; ", ";\n  "]
        };
        for (a, b) in [("x <=> y", "x <=> y"), ("x <=> y", "y <=> x")] {
            for separator in separators {
                for (prefix, suffix, end) in [("", "", 3), ("y += 1; ", "; y += 1", 5)] {
                    let body = format!("{prefix}{a}{separator}{b}{suffix}");
                    let source =
                        format!("{}// run: [7, 3] -> [7, {end}]\n", program(modern, &body));
                    let text = fixed(&source, "double-swap", 1);
                    assert!(!text.contains("<=>"), "{text}");
                }
            }
        }
        let body = "x <=> // operand\n  y; // between\n  y <=> x // after";
        let source = format!("{}// run: [7, 3] -> [7, 3]\n", program(modern, body));
        let text = fixed(&source, "LINT-013", 1);
        for note in ["// operand", "// between", "// after"] {
            assert_eq!(text.matches(note).count(), 1, "{text}");
        }
    }
    let source = "edition \"2027\"\nstruct P { x: u32, y: u32 }\np: P\nq: u32\nfn main() {\n  p.x <=> q\n  q <=> p.x\n  q += 1\n}\n// run: [1, 2, 3] -> [1, 2, 4]\n";
    let text = fixed(source, "double-swap", 1);
    assert!(!text.contains("<=>"), "{text}");
}

#[test]
fn lint_v3_indexed_swaps_stay_advisory() {
    let arrays = "edition \"2027\"\na: [u32; 4]\nx: u32\ni: u32\nfn main() {\n";
    for (body, code) in [
        ("  a[0] <=> a[0]\n", "LINT-012"),
        ("  a[i] <=> a[i]\n", "LINT-012"),
        ("  x <=> a[i]\n  a[i] <=> x\n", "LINT-013"),
        ("  a[0] <=> a[1]\n  a[1] <=> a[0]\n", "LINT-013"),
        ("  a[i] <=> x\n  a[i] <=> x\n", "LINT-013"),
    ] {
        let source = format!("{arrays}{body}}}\n");
        unchanged(
            &source,
            &format!(
                "assert [i['code'] for i in s['lints']] == ['{code}'] and not s['lints'][0]['fixable'] and s['fixed_count'] == 0"
            ),
        );
    }
    let source = format!("{arrays}  a[0] <=> a[0]\n  a[0] <=> a[0]\n}}\n");
    unchanged(
        &source,
        "assert [i['code'] for i in s['lints']] == ['LINT-012', 'LINT-012']",
    );
    for modern in [false, true] {
        let source = program(modern, "x <=> m[y]; x <=> m[y]").replace(": u32", "");
        unchanged(
            &source,
            "assert [i['code'] for i in s['lints']] == ['LINT-013'] and not s['lints'][0]['fixable']",
        );
        let source = program(modern, "x <=> y; x += 1; y <=> x");
        unchanged(&source, "assert s['lints'] == []");
    }
    for body in [
        "  i <=> a[i]\n  i <=> a[i]\n",
        "  i <=> a[i]\n  a[i] <=> i\n",
    ] {
        let file = Temp::with("lint-v3-dependent.rc", &format!("{arrays}{body}}}\n"));
        let result = lint(file.path(), &["--json"]);
        assert_eq!(result.code, Exit::Diagnostics, "{result:?}");
        assert!(result.err.contains("R-WF-004"), "{result:?}");
        assert!(!result.out.contains("LINT-013"), "{result:?}");
    }
}

#[test]
fn lint_v3_empty_else_fixes_statement_ifs() {
    let source = "edition \"2027\"\nenum E { A, B }\nconst fn f(n: u32) -> u32 { let mut k = n; if n > 1 { k += 1 } else {}; k }\nx: u32\ny: u32\ne: E\nfn main() {\n  if y != 0 { x += f(2) } else {}\n  if let E::A = e { x += 1 } else if y == 2 { x += 2 } else {}\n}\n// run: [0, 1, 0] -> [4, 1, 0]\n// run: [0, 2, 1] -> [5, 2, 1]\n";
    let text = fixed(source, "empty-else", 3);
    assert!(!text.contains("else {}"), "{text}");
    assert!(text.contains("} else if y == 2 { x += 2 }\n"), "{text}");
    assert!(text.contains("if n > 1 { k += 1 }; k"), "{text}");
    for body in [
        "if y != 0 { x += 1 } else { // keep\n  }",
        "if y != 0 { x += 1 } // keep\n  else {}",
        "if y != 0 { x += 1 } else { x += 2 }",
        "if y != 0 { x += 1 }",
    ] {
        unchanged(&program(true, body), "assert s['lints'] == []");
    }
    unchanged(
        &program(false, "if y = 0 then x += 1 else skip fi y = 0"),
        "assert s['lints'] == []",
    );
}

#[test]
fn lint_v3_unused_const_let_is_advisory_and_precise() {
    let source = "edition \"2027\"
struct P { x: u32, y: u32 }
enum E { A, B }
const fn plain(n: u32) -> u32 { let k = n; let (a, b) = (n, 2); let [c, d] = [n, 3]; let P { x, y: w } = P { x: a, y: d }; let _t = 1; let _ = 2; w }
const fn label(n: u32) -> u32 { let x = 5; let y = n; let r = P { x: 1, y }; r.x }
const fn field(n: u32) -> u32 { let x = 1; let p = P { x: n, y: 3 }; p.x }
const fn reads(n: u32) -> u32 { let g = 2; let base = 1; let bits = n; let mut acc = 0; acc += 1; let v = [base + i for i in 0..2]; match n { 4 if n > g => { bits.count_ones() }, _ => { v[0] } } }
const fn tail(n: u32) -> u32 { let e = E::A; let t = n; let s = 1; assert s > 0; if let E::A = e { t } else { 0 } }
const A: u32 = plain(3) + label(1) + field(2) + reads(4) + tail(1);
x: u32
fn main() { x += A }
";
    let file = Temp::with("lint-v3-let.rc", source);
    assert_eq!(
        recant(&["check", file.path().to_str().unwrap()]).code,
        Exit::Ok
    );
    for flags in [
        &["--json"][..],
        &["--json", "--rule", "LINT-014"][..],
        &["--json", "--fix", "--rule", "unused-const-let"][..],
    ] {
        let result = lint(file.path(), flags);
        assert_eq!(result.code, Exit::Diagnostics, "{result:?}");
        json(
            &result,
            "l=s['lints']\nassert [(i['code'], i['line'], i['message'].split()[-1]) for i in l] == [('LINT-014', 4, 'k'), ('LINT-014', 4, 'b'), ('LINT-014', 4, 'c'), ('LINT-014', 4, 'x'), ('LINT-014', 5, 'x'), ('LINT-014', 6, 'x')], l\nassert not any(i['fixable'] or i['fixed'] for i in l)",
        );
        assert_eq!(fs::read_to_string(file.path()).unwrap(), source);
    }
}

#[test]
fn lint_v3_rules_select_exclude_and_report() {
    let source = "edition \"2027\"\nconst fn f(n: u32) -> u32 { let k = 1; n }\na: [u32; 2]\nx: u32\ny: u32\nfn main() {\n  a[0] <=> a[0]\n  x <=> y\n  y <=> x\n  if y != 0 { x += f(1) } else {}\n}\n";
    let file = Temp::with("lint-v3-select.rc", source);
    let all = lint(file.path(), &["--json"]);
    json(
        &all,
        "assert sorted(i['code'] for i in s['lints']) == ['LINT-012', 'LINT-013', 'LINT-014', 'LINT-015']",
    );
    for (flags, codes) in [
        (vec!["--rule", "self-swap"], "['LINT-012']"),
        (
            vec!["--rule", "LINT-013,empty-else"],
            "['LINT-013', 'LINT-015']",
        ),
        (
            vec!["--exclude", "LINT-012", "--exclude", "double-swap"],
            "['LINT-014', 'LINT-015']",
        ),
        (vec!["--rule", "unused-const-let"], "['LINT-014']"),
    ] {
        let mut args = flags.clone();
        args.push("--json");
        let result = lint(file.path(), &args);
        json(
            &result,
            &format!("assert sorted(i['code'] for i in s['lints']) == {codes}"),
        );
    }
    let sarif = lint(file.path(), &["--format", "sarif"]);
    assert_eq!(sarif.code, Exit::Diagnostics, "{sarif:?}");
    json(
        &sarif,
        "r=s['runs'][0]\nrules={x['id']: (x['name'], x['properties']['law']) for x in r['tool']['driver']['rules']}\nassert rules == {'LINT-012': ('self-swap', 'L1'), 'LINT-013': ('double-swap', 'L1'), 'LINT-014': ('unused-const-let', 'L11'), 'LINT-015': ('empty-else', 'L1')}, rules\nfix={i['ruleId']: i['properties']['fixable'] for i in r['results']}\nassert fix == {'LINT-012': False, 'LINT-013': True, 'LINT-014': False, 'LINT-015': True}, fix",
    );
    let result = lint(file.path(), &["--fix", "--json"]);
    assert_eq!(result.code, Exit::Diagnostics, "{result:?}");
    json(
        &result,
        "assert s['fixed_count'] == 2 and sorted(i['code'] for i in s['lints'] if not i['fixed']) == ['LINT-012', 'LINT-014']",
    );
    let text = fs::read_to_string(file.path()).unwrap();
    assert!(
        !text.contains("x <=> y") && !text.contains("else {}"),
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
            result.out.replace("\\-", "-").contains("LINT-019"),
            "{args:?}"
        );
    }
    for shell in ["bash", "zsh", "fish"] {
        let result = recant(&["completions", shell]);
        assert_eq!(result.code, Exit::Ok, "{result:?}");
        for word in [
            "self-swap",
            "double-swap",
            "unused-const-let",
            "empty-else",
            "LINT-012",
            "LINT-015",
        ] {
            assert!(result.out.contains(word), "{shell}: missing {word}");
        }
    }
    for flag in ["--rule", "--exclude"] {
        assert_eq!(lint(file.path(), &[flag, "LINT-020"]).code, Exit::Usage);
    }
}
