use crate::lint_cli_and_gates::lint;
use crate::lint_json::parse_json;
use crate::lint_rules_matrix::{assert_advisory, assert_clean_all, fix_run, prog};
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;
use std::fs;
use std::path::Path;

const STRUCT_HDR: &str =
    "edition \"2027\"\nstruct P { a: u32, b: u32 }\np: P\nv: [u32; 4]\ni: u32\nx: u32\ny: u32\n";

fn constant(items: &str, x: u32) -> String {
    format!("edition \"2027\"\n{items}\nx: u32\nfn main() {{ x += f(2) }}\n// run: [0] -> [{x}]\n")
}

#[test]
fn lint_double_negation_and_zero_shift() {
    for (body, x, count, kept) in [
        ("x += ~~y", 1, 1, "x += y\n"),
        ("x += 2 * ~~(y + 1)", 4, 1, "x += 2 * (y + 1)\n"),
        ("x += ~~~y", 4294967294u32, 1, "x += ~y\n"),
        (
            "if !!(y == 1) && !!(y < 2) { x += 1 }",
            1,
            2,
            "if (y == 1) && (y < 2) {",
        ),
    ] {
        let src = prog(true, body, &format!("[0, 1] -> [{x}, 1]"));
        assert!(fix_run(&src, "double-negation", count).contains(kept));
    }
    let cneg = "edition \"2027\"\nconst fn f(n: u32) -> u32 { let ok = !!true || !!(n > 1); if ok { ~~n } else { 0 } }\nx: u32\nfn main() { x += f(2) }\n// run: [0] -> [2]\n";
    let text = fix_run(cneg, "LINT-018", 3);
    assert!(text.contains("let ok = true || (n > 1); if ok { n }"));
    let src = prog(false, "x ^= ~~!!y", "[0, 5] -> [1, 5]");
    assert!(fix_run(&src, "double-negation", 1).contains("x ^= !!y\n"));
    for (body, x, count, kept) in [
        ("x += y << 0", 3, 1, "x += y\n"),
        ("x += y >> 0", 3, 1, "x += y\n"),
        ("x += y << 0 << 0", 3, 2, "x += y\n"),
        ("x += (y + 1) >> 0 & 7", 4, 1, "x += (y + 1) & 7\n"),
    ] {
        let src = prog(true, body, &format!("[0, 3] -> [{x}, 3]"));
        assert!(fix_run(&src, "zero-shift", count).contains(kept));
    }
    let signed = "edition \"2027\"\ni: i32\nx: i32\nfn main() { x += i >>$ 0 }\n// run: [0xFFFFFFF8, 0] -> [0xFFFFFFF8, 0xFFFFFFF8]\n";
    assert!(fix_run(signed, "LINT-019", 1).contains("x += i }"));
    let leg = prog(false, "x += y << 0", "[0, 3] -> [3, 3]");
    assert!(fix_run(&leg, "LINT-019", 1).contains("x += y\n"));
    let clean_v4 = [
        prog(false, "x += !!y", "[0, 5] -> [1, 5]"),
        "edition \"2027\"\nb: bool\nx: u32\nfn main() { if !!b { x += 1 } }\n".to_owned(),
        prog(true, "x += y << 1", "[0, 0] -> [0, 0]"),
        prog(true, "x += 0 << y", "[0, 0] -> [0, 0]"),
        prog(true, "x += y << (1 + 1)", "[0, 0] -> [0, 0]"),
    ];
    assert_clean_all("clean-v4", &["--fix", "--json"], &clean_v4);
    let cmt = prog(true, "x += y << // keep\n    0", "[0, 3] -> [3, 3]");
    assert_advisory(&cmt, &["LINT-019"]);
}

#[test]
fn lint_empty_with_and_identity_op() {
    for (body, run, kept) in [
        (
            "with {} do { x += 1 }",
            "[0, 3] -> [1, 3]",
            "{\n  x += 1\n}",
        ),
        (
            "x += 1; with {} do { x += 2; x += 3; }; x += 4",
            "[0, 3] -> [10, 3]",
            "x += 1; x += 2; x += 3; x += 4\n",
        ),
        (
            "x += 1\n  with {} do {}\n  x += 2",
            "[0, 3] -> [3, 3]",
            "{\n  x += 1\n  x += 2\n}",
        ),
    ] {
        let text = fix_run(&prog(true, body, run), "empty-with", 1);
        assert!(
            text.contains(kept) && !text.contains("with"),
            "{body}: {text}"
        );
    }
    let cmt_w = prog(true, "with { // why\n  } do { x += 1 }", "[0, 3] -> [1, 3]");
    assert_advisory(&cmt_w, &["LINT-020"]);
    for (body, x, count, kept) in [
        ("x += y + 0", 3, 1, "x += y\n"),
        ("x += 0 + y", 3, 1, "x += y\n"),
        ("x += y - 0", 3, 1, "x += y\n"),
        ("x += y | 0", 3, 1, "x += y\n"),
        ("x += 0 ^ y", 3, 1, "x += y\n"),
        ("x += 1 * y * 1", 3, 2, "x += y\n"),
        ("x += y / 1 * y", 9, 1, "x += y * y\n"),
    ] {
        let src = prog(true, body, &format!("[0, 3] -> [{x}, 3]"));
        assert!(fix_run(&src, "identity-op", count).contains(kept));
    }
    let leg = prog(false, "x += 1 * y", "[0, 3] -> [3, 3]");
    assert!(fix_run(&leg, "identity-op", 1).contains("x += y\n"));
    let cid = constant(
        "const K: u32 = 3 + 0\nconst fn f(n: u32) -> u32 { (n * 1) + (0 ^ K) }",
        5,
    );
    let text = fix_run(&cid, "LINT-021", 3);
    assert!(text.contains("const K: u32 = 3\nconst fn f(n: u32) -> u32 { (n) + (K) }"));
    let clean_id = [
        prog(false, "with x += 1 do y += x end", "[0, 0] -> [0, 1]"),
        prog(true, "x += 0 - y", "[0, 0] -> [0, 0]"),
        prog(true, "x += y * 0", "[0, 0] -> [0, 0]"),
        prog(true, "x += y % 1", "[0, 0] -> [0, 0]"),
        prog(true, "x += y + (0 as u32)", "[0, 0] -> [0, 0]"),
    ];
    assert_clean_all("clean-id", &["--fix", "--json"], &clean_id);
    let cmt_id = prog(true, "x += y + // keep\n    0", "[0, 3] -> [3, 3]");
    assert_advisory(&cmt_id, &["LINT-021"]);
}

#[test]
fn lint_redundant_bool_cmp_and_self_comparison() {
    let bc = constant(
        "const K: u32 = 3\nconst assert (K == 3) == true\nconst fn f(n: u32) -> u32 { let b = n > 1; let c = (n > 5) == false; let d = false == (b && c); if b == true && d != true && false != b { if true != c { 7 } else { 1 } } else { 0 } }",
        1,
    );
    let text = fix_run(&bc, "redundant-bool-cmp", 7);
    assert!(text.contains("const assert (K == 3)\n") && text.contains("if b && !d && b"));
    let cmt_bc = constant(
        "const fn f(n: u32) -> u32 { let b = n > 1; if b == // keep\n  true { 1 } else { 0 } }",
        1,
    );
    assert_advisory(&cmt_bc, &["LINT-022"]);
    let lit_bc = constant(
        "const fn f(n: u32) -> u32 { let t = true == true; if t && n > 1 { 1 } else { 0 } }",
        1,
    );
    let sc_hdr = "edition \"2027\"\nstruct Inner { y: u32 }\nstruct S { inner: Inner, a: u32 }\ns: S\np: (u32, u32)\na: [u32; 4]\ni: u32\nx: u32\nz: u32\n";
    for (cond, always) in [
        ("i == i", "true"),
        ("i != i", "false"),
        ("s.inner.y <= s.inner.y", "true"),
        ("p.0 > p.0", "false"),
    ] {
        let src = format!("{sc_hdr}fn main() {{\n  if {cond} {{ z += 1 }}\n}}\n");
        let f = Temp::with("self-cmp.rc", &src);
        let r = lint(f.path(), &["--fix", "--json"]);
        let parsed = parse_json(&r.out);
        let item = &parsed.field("lints").as_arr()[0];
        assert_eq!(
            (
                item.field("code").as_str(),
                item.field("line").as_i64(),
                item.field("col").as_i64(),
            ),
            ("LINT-023", 11, 6)
        );
        let want = format!("Comparing a value with itself is always {always}");
        assert_eq!(item.field("message").as_str(), want);
    }
    let clean_cmp = [
        lit_bc,
        "true x y\nprocedure main\n  if x == true then y += 1 fi\n".to_owned(),
        format!("{sc_hdr}fn main() {{\n  if a[i] == a[i] {{ z += 1 }}\n}}\n"),
        format!("{sc_hdr}fn main() {{\n  if i == x {{ z += 1 }}\n}}\n"),
        format!("{sc_hdr}fn main() {{\n  if p.0 == p.1 {{ z += 1 }}\n}}\n"),
        format!("{sc_hdr}fn main() {{\n  if i + 1 == i + 1 {{ z += 1 }}\n}}\n"),
    ];
    assert_clean_all("clean-cmp", &["--fix", "--json"], &clean_cmp);
    let leg_sc = prog(false, "if x == x then y += 1 fi y != y", "[0, 0] -> [0, 1]");
    assert_advisory(&leg_sc, &["LINT-023", "LINT-023"]);
}

#[test]
fn lint_idempotent_op_self_cancel_bool_logic_and_noop_const_assign() {
    for (body, count, kept) in [
        ("x += y & y", 1, "x += y\n"),
        ("x += y | y | 4", 1, "x += y | 4\n"),
        ("x += y & y & y", 2, "x += y\n"),
    ] {
        let x = if body.contains('4') { 7 } else { 3 };
        let src = prog(true, body, &format!("[0, 3] -> [{x}, 3]"));
        assert!(fix_run(&src, "idempotent-op", count).contains(kept));
    }
    let leg = prog(false, "x += y | y", "[0, 3] -> [3, 3]");
    assert!(fix_run(&leg, "LINT-024", 1).contains("x += y\n"));
    let cmt_i = prog(true, "x += y & // keep\n    y", "[0, 3] -> [3, 3]");
    assert_advisory(&cmt_i, &["LINT-024"]);

    for (body, msg) in [
        (
            "x += y - y",
            "Subtracting a value from itself is always zero",
        ),
        (
            "x += p.a ^ p.a",
            "XORing a value with itself is always zero",
        ),
    ] {
        let src = format!("{STRUCT_HDR}fn main() {{\n  {body}\n}}\n");
        let f = Temp::with("self-cancel.rc", &src);
        let r = lint(f.path(), &["--fix", "--json"]);
        let parsed = parse_json(&r.out);
        let item = &parsed.field("lints").as_arr()[0];
        assert_eq!(
            (
                item.field("code").as_str(),
                item.field("line").as_i64(),
                item.field("col").as_i64(),
            ),
            ("LINT-025", 9, 8)
        );
        assert_eq!(item.field("message").as_str(), msg);
    }

    for (body, count, kept) in [
        ("if (y < 10) && 1 { x += 1 }", 1, "if (y < 10) { x += 1 }"),
        (
            "if 0 || y > 1 || 0 || y < 9 { x += 1 }",
            2,
            "if y > 1 || y < 9 {",
        ),
    ] {
        let src = prog(true, body, "[0, 3] -> [1, 3]");
        assert!(fix_run(&src, "redundant-bool-logic", count).contains(kept));
    }
    let leg_bl = prog(
        false,
        "if (y < 2) && 1 then x += 1 fi x == 1",
        "[0, 1] -> [1, 1]",
    );
    assert!(fix_run(&leg_bl, "LINT-026", 1).contains("if (y < 2) then"));
    let clean_v6 = [
        format!("{STRUCT_HDR}fn main() {{\n  x += v[i] & v[i]\n}}\n"),
        format!("{STRUCT_HDR}fn main() {{\n  x += i - y - y\n}}\n"),
        format!("{STRUCT_HDR}fn main() {{\n  x += v[i] - v[i]\n}}\n"),
        format!("{STRUCT_HDR}fn main() {{\n  x += p.a - p.b\n}}\n"),
        prog(false, "if y && 1 then x += 1 fi x == 1", "[0, 1] -> [1, 1]"),
    ];
    assert_clean_all("clean-v6", &["--fix", "--json"], &clean_v6);
    let cmt_bl = prog(
        true,
        "if (y < 10) && // keep\n    1 { x += 1 }",
        "[0, 3] -> [1, 3]",
    );
    assert_advisory(&cmt_bl, &["LINT-026"]);

    let all_noops = "let mut a = n; a += 0; a -= (0); a ^= 0; a |= 0; a <<= 0; a >>= 0; a rotl= 0; a rotr= 0; a *= 1; a /= 1; a = a; a &= a; a |= a; a += 1; a";
    let noop_src = constant(&format!("const fn f(n: u32) -> u32 {{ {all_noops} }}"), 3);
    let text = fix_run(&noop_src, "noop-const-assign", 13);
    assert!(text.contains("{ let mut a = n; a += 1; a }"));
    let two_src = constant(
        "const fn f(n: u32) -> u32 {\n  let mut a = n\n  a += 0\n  a\n}",
        2,
    );
    let two_pass = Temp::with("two-pass.rc", &two_src);
    let r = lint(two_pass.path(), &["--fix", "--json"]);
    assert_eq!(r.code, Exit::Ok);
    let s = parse_json(&r.out);
    let mut fixed_codes: Vec<&str> = s
        .field("lints")
        .as_arr()
        .iter()
        .filter(|i| i.field("fixed").as_bool())
        .map(|i| i.field("code").as_str())
        .collect();
    fixed_codes.sort();
    assert_eq!(fixed_codes, ["LINT-009", "LINT-027"]);
    let stmts = ["b[i] += 0", "a += 0 as u32", "a %= 1", "a *= 0", "a ^= a"];
    let clean_noop = stmts.map(|stmt| {
        let body = format!(
            "const fn f(n: u32) -> u32 {{ let i = 0; let mut b = [n, 0]; let mut a = n; {stmt}; a + b[i] }}"
        );
        constant(&body, 2)
    });
    assert_clean_all(
        "clean-noop",
        &["--rule", "noop-const-assign", "--json"],
        &clean_noop,
    );
    let cmt_na = constant(
        "const fn f(n: u32) -> u32 { let mut a = n; a += // keep\n  0; a += 1; a }",
        3,
    );
    assert_advisory(&cmt_na, &["LINT-027"]);
}

#[test]
fn lint_v2_to_v6_contracts_sarif_selection_and_examples_sweep() {
    let leg_c = "n acc\nprocedure main\n  requires (n & n) == n && 1 && n - n == 0 && n + 0 == n\n  ensures (acc | acc) == acc || 0 && acc * 1 == acc\n  local i = 0 do\n    from i == 0\n      invariant (i ^ i) == 0 && 1 && i <= n && i == i\n      decreases n - 0 - i\n    do\n      skip\n    loop\n      i += 1;\n      acc += i\n    until i == n\n  delocal i = n\n";
    let mod_c = "edition \"2027\"\nx: u32\ny: u32\nfn main()\n  requires (x & x) == x && y + 0 == y\n{\n  x += y\n}\n";
    let clean_ctr = [leg_c.to_owned(), mod_c.to_owned()];
    assert_clean_all("clean-ctr", &["--fix", "--json"], &clean_ctr);
    let multi = "edition \"2027\"\nconst fn f(n: u32) -> u32 { let mut a = n; a += 0; a }\nx: u32\ny: u32\nfn main() {\n  with {} do { x += f(2) }\n  x += y & y\n  x += y - y\n  if (y < 9) && 1 { x += y + 0 }\n}\n";
    let f = Temp::with("lint-matrix-select.rc", multi);
    let sarif = lint(f.path(), &["--format", "sarif"]);
    assert_eq!(sarif.code, Exit::Diagnostics);
    let s = parse_json(&sarif.out);
    let mut ids: Vec<&str> = s.field("runs").as_arr()[0]
        .field("results")
        .as_arr()
        .iter()
        .map(|i| i.field("ruleId").as_str())
        .collect();
    ids.sort();
    let want = [
        "LINT-020", "LINT-021", "LINT-024", "LINT-025", "LINT-026", "LINT-027",
    ];
    assert_eq!(ids, want);
    let fixed = lint(f.path(), &["--exclude", "LINT-024", "--fix", "--json"]);
    assert_eq!(fixed.code, Exit::Diagnostics);
    assert!(fs::read_to_string(f.path()).unwrap().contains("x += y & y"));
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../spec/lang");
    let sweep = recant(&[
        "lint",
        &format!("{root}/examples"),
        &format!("{root}/ed2027"),
        "--rule",
        "LINT-020,LINT-021,LINT-022,LINT-023,LINT-024,LINT-025,LINT-026,LINT-027",
        "--json",
    ]);
    let parsed = parse_json(&sweep.out);
    let found: Vec<(&str, &str, i64)> = parsed
        .field("lints")
        .as_arr()
        .iter()
        .filter_map(|i| {
            let file = i.field("file").as_str();
            let code = i.field("code").as_str();
            if code <= "LINT-023" && file.contains("/ed2027/") {
                return None;
            }
            let name = file.rsplit('/').next().unwrap();
            Some((name, code, i.field("line").as_i64()))
        })
        .collect();
    assert_eq!(
        found,
        [
            ("expressions.rc", "LINT-025", 27),
            ("expressions.rc", "LINT-025", 29),
        ]
    );
    for sample in [
        format!("{root}/examples/scoped/galois.rc"),
        format!("{root}/ed2027/const_fn_records.rc"),
    ] {
        assert_eq!(lint(Path::new(&sample), &[]).code, Exit::Ok, "{sample}");
        let t = recant(&["test", &sample, "--engine", "both", "--opt"]);
        assert_eq!(t.code, Exit::Ok, "{sample}: {t:?}");
    }
}
