use crate::lint_cli_and_gates::lint;
use crate::lint_json::parse_json;
use crate::lint_uncompute::TempDir;
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;
use std::fs;

const HEAD: &str = "edition \"2027\"\nstruct Point { x: u32, y: u32 }\n";
const LOOP_TABLES: &str = "const XS: [u32; 3] = [1, 2, 3]\nconst PAIRS: [(u32, u32); 2] = [(1, 2), (3, 4)]\nconst PTS: [Point; 2] = [Point { x: 1, y: 2 }, Point { x: 3, y: 4 }]\n";

pub(crate) fn prog(modern: bool, body: &str, run: &str) -> String {
    if modern {
        format!("edition \"2027\"\nx: u32\ny: u32\nfn main() {{\n  {body}\n}}\n// run: {run}\n")
    } else {
        format!("x y\nprocedure main\n  {body}\n// run: {run}\n")
    }
}

pub(crate) fn fix_run(source: &str, rule: &str, count: usize) -> String {
    let f = Temp::with("lint-mat.rc", source);
    let p = f.path().to_str().unwrap();
    let has_vec = source.contains("// run:");
    if has_vec {
        let t = recant(&["test", p, "--engine", "both", "--opt"]);
        assert_eq!(t.code, Exit::Ok, "{source}\n{t:?}");
    } else {
        let c = recant(&["check", p]);
        assert_eq!(c.code, Exit::Ok, "{source}\n{c:?}");
    }
    let det = lint(f.path(), &["--rule", rule, "--json"]);
    assert_eq!(det.code, Exit::Diagnostics, "{source}\n{det:?}");
    let s = parse_json(&det.out);
    let ls = s.field("lints").as_arr();
    assert_eq!(ls.len(), count, "{source}\n{det:?}");
    assert!(ls.iter().all(|i| i.field("fixable").as_bool()), "{det:?}");
    let res = lint(f.path(), &["--rule", rule, "--fix", "--json"]);
    assert_eq!(res.code, Exit::Ok, "{source}\n{res:?}");
    let s = parse_json(&res.out);
    assert!(s.field("ok").as_bool() && s.field("fixed_count").as_i64() == count as i64);
    let text = fs::read_to_string(f.path()).unwrap();
    if has_vec {
        let t = recant(&["test", p, "--engine", "both", "--opt"]);
        assert_eq!(t.code, Exit::Ok, "{text}\n{t:?}");
    } else {
        let c = recant(&["check", p]);
        assert_eq!(c.code, Exit::Ok, "{text}\n{c:?}");
    }
    let again = lint(f.path(), &["--rule", rule, "--fix", "--json"]);
    assert_eq!(again.code, Exit::Ok, "{again:?}");
    assert_eq!(parse_json(&again.out).field("fixed_count").as_i64(), 0);
    assert_eq!(fs::read_to_string(f.path()).unwrap(), text);
    text
}

pub(crate) fn assert_clean_all(tag: &str, flags: &[&str], sources: &[String]) {
    let dir = TempDir::new(tag);
    for (idx, src) in sources.iter().enumerate() {
        fs::write(dir.path().join(format!("c{idx:02}.rc")), src).unwrap();
    }
    let r = lint(dir.path(), flags);
    assert_eq!(r.code, Exit::Ok, "{tag}: {r:?}");
    let s = parse_json(&r.out);
    assert!(
        s.field("ok").as_bool()
            && s.field("files").as_i64() == sources.len() as i64
            && s.field("lints").as_arr().is_empty()
            && s.field("fixed_count").as_i64() == 0,
        "{tag}: {r:?}"
    );
    for (idx, src) in sources.iter().enumerate() {
        let got = fs::read_to_string(dir.path().join(format!("c{idx:02}.rc"))).unwrap();
        assert_eq!(got, *src, "{tag} case {idx}");
    }
}

pub(crate) fn assert_advisory(source: &str, want: &[&str]) {
    let f = Temp::with("lint-mat-adv.rc", source);
    let r = lint(f.path(), &["--fix", "--json"]);
    let s = parse_json(&r.out);
    let ls = s.field("lints").as_arr();
    let got: Vec<&str> = ls.iter().map(|i| i.field("code").as_str()).collect();
    assert_eq!(got, want, "{source}\n{r:?}");
    let unfix = ls.iter().all(|i| !i.field("fixable").as_bool());
    assert!(unfix && s.field("fixed_count").as_i64() == 0, "{r:?}");
    assert_eq!(fs::read_to_string(f.path()).unwrap(), source);
}

fn codes(source: &str) -> Vec<String> {
    let f = Temp::with("lint-mat-codes.rc", source);
    let r = lint(f.path(), &["--json"]);
    let mut out: Vec<String> = parse_json(&r.out)
        .field("lints")
        .as_arr()
        .iter()
        .map(|i| i.field("code").as_str().to_owned())
        .collect();
    out.sort();
    out
}

#[test]
fn lint_unused_const_mut_and_unused_const_let() {
    let cfn = |body: &str| {
        format!(
            "{HEAD}const fn f(n: u32) -> u32 {{ {body} }}\nconst K: u32 = f(2)\nv: u32\nfn main() {{ v += K }}\n"
        )
    };
    for (body, want) in [
        ("let mut a = n; a", "let a = n; a"),
        (
            "let (mut a, b) = (n, n); a + b",
            "let (a, b) = (n, n); a + b",
        ),
        (
            "let Point { mut x, y } = Point { x: n, y: n }; x + y",
            "let Point { x, y }",
        ),
        (
            "let Point { x: mut a, .. } = Point { x: n, y: n }; a",
            "let Point { x: a, .. }",
        ),
        (
            "let mut a = n; let mut b = n; b += a; b",
            "let a = n; let mut b = n;",
        ),
    ] {
        assert!(fix_run(&cfn(body), "LINT-009", 1).contains(want), "{body}");
    }
    let recvs = format!(
        "{HEAD}enum E {{ A, B }}\nv: u32\nimpl Point {{ const fn get(mut self) -> u32 {{ self.x }} }}\nimpl E {{ const fn one(mut self) -> u32 {{ 1 }} }}\nfn main() {{ v += 1 }}\n"
    );
    let text = fix_run(&recvs, "unused-const-mut", 2);
    assert!(text.contains("const fn get(self)") && text.contains("const fn one(self)"));
    let cloop = |b: &str| {
        format!(
            "{HEAD}{LOOP_TABLES}const fn f() -> u32 {{ let mut t = 0; {b}; t }}\nconst K: u32 = f()\nv: u32\nfn main() {{ v += K }}\n"
        )
    };
    let loop_both = "for mut x in XS { t += x }; for (mut a, b) in PAIRS { t += a + b }";
    let text = fix_run(&cloop(loop_both), "unused-const-mut", 2);
    assert!(text.contains("for x in XS") && text.contains("for (a, b) in PAIRS"));
    let clean_mut = [
        cfn("let mut a = n; a += 1; a"),
        cfn("let mut a = n; while a < 9 { a += 1 }; a"),
        cfn("let mut p = Point { x: n, y: n }; p.x = 1; p.x"),
        cfn("let mut r = [n; 2]; r[0] = 1; r[0]"),
        cloop("for mut x in XS { x += 1; t += x }"),
        cloop("for Point { x: mut px, y } in PTS { px = y; t += px }"),
    ];
    assert_clean_all("clean-mut", &["--fix", "--json"], &clean_mut);
    let let_src = "edition \"2027\"\nstruct P { x: u32, y: u32 }\nenum E { A, B }\nconst fn plain(n: u32) -> u32 { let k = n; let (a, b) = (n, 2); let [c, d] = [n, 3]; let P { x, y: w } = P { x: a, y: d }; let _t = 1; let _ = 2; w }\nconst fn label(n: u32) -> u32 { let x = 5; let y = n; let r = P { x: 1, y }; r.x }\nconst fn field(n: u32) -> u32 { let x = 1; let p = P { x: n, y: 3 }; p.x }\nconst fn reads(n: u32) -> u32 { let g = 2; let base = 1; let bits = n; let mut acc = 0; acc += 1; let v = [base + i for i in 0..2]; match n { 4 if n > g => { bits.count_ones() }, _ => { v[0] } } }\nconst fn tail(n: u32) -> u32 { let e = E::A; let t = n; let s = 1; assert s > 0; if let E::A = e { t } else { 0 } }\nconst A: u32 = plain(3) + label(1) + field(2) + reads(4) + tail(1);\nx: u32\nfn main() { x += A }\n";
    let f = Temp::with("lint-let.rc", let_src);
    let r = lint(f.path(), &["--fix", "--json", "--rule", "unused-const-let"]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    let parsed = parse_json(&r.out);
    let got: Vec<(i64, &str)> = parsed
        .field("lints")
        .as_arr()
        .iter()
        .map(|i| {
            assert!(!i.field("fixable").as_bool() && !i.field("fixed").as_bool());
            let msg = i.field("message").as_str();
            let word = msg.split_whitespace().last().unwrap();
            (i.field("line").as_i64(), word)
        })
        .collect();
    assert_eq!(
        got,
        [(4, "k"), (4, "b"), (4, "c"), (4, "x"), (5, "x"), (6, "x")]
    );
    assert_eq!(fs::read_to_string(f.path()).unwrap(), let_src);
}

#[test]
fn lint_redundant_rotate_and_width_guards() {
    let rt = |decls: &str, body: &str| {
        format!("edition \"2027\"\n{decls}\nfn main() {{\n  x += 3\n  {body}\n}}\n")
    };
    for body in [
        "x rotl= 32 as u32",
        "w rotl= 64",
        "w rotr= 128",
        "h rotl= 64",
    ] {
        let src = rt("x: u32\nw: u64\nh: i64", body);
        assert!(!fix_run(&src, "redundant-rotate", 1).contains("rot"));
    }
    let recs = "edition \"2027\"\nstruct S { f: u64, g: u32 }\ntype W = u64\nx: u32\ns: S\nw: W\nfn main() {\n  x += 3\n  s.f rotl= 64\n  s.g rotr= 32 as u32\n  w rotl= 128\n}\n";
    fix_run(recs, "LINT-010", 3);
    let sole = "x\nprocedure main\n  x rotl= 32\n";
    assert_eq!(fix_run(sole, "LINT-010", 1), "x\nprocedure main\n  skip\n");
    let rots = ["w rotl= 32", "w rotr= 32 as u32", "w rotl= 96", "x rotl= 1"];
    let clean_rot = rots.map(|body| rt("x: u32\nw: u64", body));
    assert_clean_all("clean-rot", &["--fix", "--json"], &clean_rot);
    assert_eq!(
        codes(&rt("x: u32\nw: u64", "x rotl= 0 as u32")),
        ["LINT-007"]
    );
    let scoped = "edition \"2027\"\nenum Phase { Idle, Active(u64), Rec { v: u64 } }\nx: u32\np: Phase\nfn a() { local v: u32 = 0 { v += 1; x ^= v; v -= 1 } delocal v = 0 }\nfn f(u: &mut u32) { u rotl= 32 as u32 }\nfn g(u: &mut u64) { u rotl= 32 }\nfn main() {\n  match p {\n    Phase::Active(v) => { v rotl= 32 },\n    Phase::Rec { v } => { v rotl= 32 },\n    Phase::Idle => { x rotl= 32 as u32 },\n  }\n}\n";
    let f = Temp::with("scoped-rot.rc", scoped);
    let det = lint(f.path(), &["--rule", "LINT-010", "--json"]);
    let lines: Vec<i64> = parse_json(&det.out)
        .field("lints")
        .as_arr()
        .iter()
        .map(|i| i.field("line").as_i64())
        .collect();
    assert_eq!(lines, [6, 12]);
    let text = fix_run(scoped, "LINT-010", 2);
    assert!(text.contains("fn g(u: &mut u64) { u rotl= 32 }"));
    assert!(text.contains("Phase::Active(v) => { v rotl= 32 }"));
}

#[test]
fn lint_unused_local_unwrap_and_guards() {
    let with_vec = "edition \"2027\"\nx: u32\nfn main() {\n  local t: u32 = 0 { x += 1 } delocal t = 0\n}\n// run: [4, 0] -> [5, 0]\n";
    assert_advisory(with_vec, &["LINT-011"]);
    for (body, count) in [
        ("local t: u32 = 0 { x += 1 } delocal t = 0", 1),
        ("local secret t: u32 = 0 { y += 1 } delocal t = 0", 1),
        ("local p: Point { x += 1 } delocal p", 1),
        (
            "local t: u32 = 0 { local u: u32 = 1 { x += 1 } delocal u = 1 } delocal t = 0",
            2,
        ),
        ("local t: u32 = 0 { } delocal t = 0", 1),
    ] {
        let src = format!(
            "edition \"2027\"\nstruct Point {{ x: u32, y: u32 }}\nx: u32\nsecret y: u32\nfn main() {{\n  x += 3\n  {body}\n}}\n"
        );
        assert!(!fix_run(&src, "unused-local", count).contains("local"));
    }
    let leg = "x\nprocedure main\n  local t = 0 do x += 1 delocal t = 0\n";
    assert_eq!(fix_run(leg, "LINT-011", 1), "x\nprocedure main\n  x += 1\n");
    let clean_loc = [
        "local t: u32 = 1 { x += 1 } delocal t = 2",
        "local t: u32 = 0 { x += t } delocal t = 0",
        "local t: u32 = a[i] { x += 1 } delocal t = a[i]",
        "local t: u32 = y / 2 { x += 1 } delocal t = y / 2",
        "local b: [u32; 2] { x += 1 } delocal b",
    ]
    .map(|body| {
        format!(
            "edition \"2027\"\nx: u32\ny: u32\ni: u32\na: [u32; 4]\nfn main() {{\n  x += 3\n  {body}\n}}\n"
        )
    });
    assert_clean_all("clean-loc", &["--rule", "LINT-011", "--json"], &clean_loc);
}

#[test]
fn lint_double_swap_self_swap_and_empty_else() {
    for modern in [false, true] {
        for body in ["x <=> y; x <=> y", "x <=> y; y <=> x"] {
            let src = prog(modern, body, "[7, 3] -> [7, 3]");
            assert!(!fix_run(&src, "double-swap", 1).contains("<=>"));
        }
        let noted = "x <=> // operand\n  y; // between\n  y <=> x // after";
        let text = fix_run(&prog(modern, noted, "[7, 3] -> [7, 3]"), "LINT-013", 1);
        for c in ["// operand", "// between", "// after"] {
            assert_eq!(text.matches(c).count(), 1, "{text}");
        }
    }
    let arrs = "edition \"2027\"\na: [u32; 4]\nx: u32\ni: u32\nfn main() {\n";
    for (body, code) in [
        ("  a[0] <=> a[0]\n", "LINT-012"),
        ("  a[i] <=> a[i]\n", "LINT-012"),
        ("  x <=> a[i]\n  a[i] <=> x\n", "LINT-013"),
        ("  a[0] <=> a[1]\n  a[1] <=> a[0]\n", "LINT-013"),
    ] {
        assert_advisory(&format!("{arrs}{body}}}\n"), &[code]);
    }
    let raw = prog(true, "x <=> m[y]; x <=> m[y]", "[0, 0] -> [0, 0]").replace(": u32", "");
    assert_advisory(&raw, &["LINT-013"]);
    let dep_src = format!("{arrs}  i <=> a[i]\n  a[i] <=> i\n}}\n");
    let dep = Temp::with("lint-dep.rc", &dep_src);
    let r = lint(dep.path(), &["--json"]);
    assert_eq!(r.code, Exit::Diagnostics);
    assert!(r.err.contains("R-WF-004") && !r.out.contains("LINT-013"));
    let else_src = "edition \"2027\"\nenum E { A, B }\nconst fn f(n: u32) -> u32 { let mut k = n; if n > 1 { k += 1 } else {}; k }\nx: u32\ny: u32\ne: E\nfn main() {\n  if y != 0 { x += f(2) } else {}\n  if let E::A = e { x += 1 } else if y == 2 { x += 2 } else {}\n}\n// run: [0, 1, 0] -> [4, 1, 0]\n// run: [0, 2, 1] -> [5, 2, 1]\n";
    assert!(!fix_run(else_src, "empty-else", 3).contains("else {}"));
    let clean_sw = [
        prog(false, "x <=> y; x += 1; y <=> x", "[7, 3] -> [8, 3]"),
        prog(true, "x <=> y; x += 1; y <=> x", "[7, 3] -> [8, 3]"),
        prog(
            true,
            "if y != 0 { x += 1 } else { // keep\n  }",
            "[0, 1] -> [1, 1]",
        ),
        prog(
            true,
            "if y != 0 { x += 1 } else { x += 2 }",
            "[0, 1] -> [1, 1]",
        ),
        prog(
            false,
            "if y == 0 then x += 1 else skip fi",
            "[0, 0] -> [1, 0]",
        ),
    ];
    assert_clean_all("clean-sw", &["--fix", "--json"], &clean_sw);
}

#[test]
fn lint_redundant_match_guard_and_redundant_assert() {
    for guard in ["if 1", "if (1)", "if 0x1"] {
        let body = format!("match y {{ 1 {guard} => {{ x += 1 }}, _ => {{ x += 2 }} }}");
        let src = prog(true, &body, "[0, 1] -> [1, 1]");
        assert!(fix_run(&src, "LINT-016", 1).contains("1 => { x += 1 }"));
    }
    let cguard = "edition \"2027\"\nconst fn f(n: u32) -> u32 { match n { 1 if true => { n }, 2 if (true) => { 3 }, _ => { 0 } } }\nconst fn g(n: u32) -> u32 { match n { 1 if true => n, _ => 0 } }\nx: u32\nfn main() { x += f(1) + f(2) + g(1) }\n// run: [0] -> [5]\n";
    assert!(!fix_run(cguard, "redundant-match-guard", 3).contains(" if "));
    let false_g = prog(
        true,
        "match y { 1 if 0 => { x += 1 }, _ => { x += 2 } }",
        "[0, 1] -> [2, 1]",
    );
    assert_advisory(&false_g, &["LINT-016"]);
    let cmt_g = prog(
        true,
        "match y { 1 if // keep\n    1 => { x += 1 }, _ => { x += 2 } }",
        "[0, 1] -> [1, 1]",
    );
    assert_advisory(&cmt_g, &["LINT-016"]);
    for modern in [false, true] {
        let src = prog(modern, "x += 1; assert 1; x += 2", "[0, 0] -> [3, 0]");
        assert!(!fix_run(&src, "redundant-assert", 1).contains("assert"));
    }
    let sole_a = prog(false, "assert 1", "[0, 0] -> [0, 0]");
    assert!(fix_run(&sole_a, "LINT-017", 1).contains("skip"));
    let noted_body = "x += 1\n  assert 1 // note\n  x += 2";
    let noted_src = prog(true, noted_body, "[0, 0] -> [3, 0]");
    let noted = fix_run(&noted_src, "LINT-017", 1);
    assert_eq!(noted.matches("// note").count(), 1);
    let clean_ga = [
        prog(
            true,
            "match y { 1 if y == 1 => { x += 1 }, _ => { x += 2 } }",
            "[0, 1] -> [1, 1]",
        ),
        prog(true, "assert x == 0; x += 1", "[0, 0] -> [1, 0]"),
        "edition \"2027\"\nconst assert true\nconst fn f(n: u32) -> u32 { assert true; n }\nx: u32\nfn main() { x += f(1) }\n"
            .to_owned(),
        "true x\nprocedure main\n  assert true;\n  x += 1\n".to_owned(),
    ];
    assert_clean_all("clean-ga", &["--fix", "--json"], &clean_ga);
}
