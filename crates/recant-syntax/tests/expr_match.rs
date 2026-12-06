#![doc = "Expression match parsing and static reversibility checks."]
use recant_ast::diag::Code;
use recant_syntax::parse_checked;

fn program(decls: &str, target: &str, arms: &str) -> String {
    format!("edition \"2027\"\nout: u32\n{decls}\nfn main() {{ match {target} {{ {arms} }} }}")
}

fn accepts(source: &str) {
    parse_checked(source).unwrap_or_else(|errors| panic!("{source}\n{errors:?}"));
}

fn refuses(source: &str, code: Code) {
    let errors = parse_checked(source).expect_err(source);
    assert!(
        errors.iter().any(|e| e.code == code),
        "{source}\n{errors:?}"
    );
}

#[test]
fn expressions_types_and_patterns() {
    for (decls, expr, arms) in [
        ("x: u32", "x & 3", "0 | 1 => { out += 1 }, _ => {}"),
        ("x: u32", "(x >> 2) & 3", "0..=2 => {}, _ => {}"),
        ("a: u32\nb: u32", "a + b", "0 => {}, _ => {}"),
        ("x: u8", "x as u32", "0..=255 => {}, _ => {}"),
        ("x: bool", "!x", "0 => {}, 1 => {}"),
        ("x: u32\ny: u32", "x == y", "0 => {}, 1 => {}"),
        ("x: i32", "x + 1", "i32::MIN..=-1 => {}, 0..=i32::MAX => {}"),
        ("x: u64", "x & 7", "0..=7 => {}, _ => {}"),
        ("x: i64", "x + 1", "i64::MIN..=-1 => {}, 0..=i64::MAX => {}"),
        ("arr: [u32; 2]\ni: u32", "arr[i] & 1", "0 => {}, _ => {}"),
        (
            "arr: [u32; 2]\ni: u32\nj: u32",
            "arr[i] + arr[j]",
            "0 => {}, _ => {}",
        ),
        (
            "grid: [[u32; 2]; 2]\nr: u32\nc: u32",
            "grid[r][c] & 3",
            "0 => {}, _ => {}",
        ),
        (
            "struct P { x: u32 }\np: P\nq: P",
            "p.x ^ q.x",
            "0 => {}, _ => {}",
        ),
        ("p: (u32, u32)", "p.0 ^ p.1", "0 => {}, _ => {}"),
        (
            "const fn twice(x: u32) -> u32 { return x + x }\nx: u32",
            "twice(2) + x",
            "4 => {}, _ => {}",
        ),
        (
            "const K: u32 = 1\nstruct P { x: u32 }\nx: u32\nimpl P { const L: u32 = 2 }",
            "x & 3",
            "K | P::L => {}, _ => {}",
        ),
        (
            "x: u32",
            "x & 3",
            "0 => { match x >> 2 { 0 => {}, _ => {} } }, _ => {}",
        ),
        ("", "2 + 3", "5 => {}, _ => {}"),
    ] {
        accepts(&program(decls, expr, arms));
    }
    for ty in ["word", "u8", "i8", "u16", "i16", "u32", "i32", "u64", "i64"] {
        accepts(&program(&format!("x: {ty}"), "x ^ 1", "_ => {}"));
    }
    accepts(&program(
        "enum E { A(u32), B { x: u32 } }\ne: E",
        "e",
        "E::A(v) => { v += 1 }, E::B { x } => { x += 1 }",
    ));
    accepts(&program(
        "enum E { A, B }\ne: E",
        "e",
        "E::A => {}, E::B => {}",
    ));
    accepts(&program(
        "enum E { A(u32), B }\ne: [E; 2]\ni: u32",
        "e[i]",
        "E::A(v) => { v += 1 }, E::B => {}",
    ));
}

#[test]
fn every_scrutinee_dependency_is_preserved() {
    let decls = "x: u32\ny: u32\narr: [u32; 2]\ni: u32\nj: u32\nfn bump(v: &mut u32) { v += 1 }\nfn write(a: &mut [u32; 2]) { a[0] += 1 }";
    for (expr, write) in [
        ("x & 3", "x += 1"),
        ("x + y", "y += 1"),
        ("x & 3", "cant bump(&mut x)"),
        ("arr[i] & 1", "arr[1] += 1"),
        ("arr[i] & 1", "i += 1"),
        ("arr[i] & 1", "cant bump(&mut i)"),
        ("arr[i] & 1", "cant write(&mut arr)"),
        ("arr[i] + arr[j]", "j += 1"),
    ] {
        for arms in [
            format!("_ => {{ {write} }}"),
            format!("0 => {{ {write} }}, _ => {{}}"),
            format!("0 => {{}}, _ => {{ {write} }}"),
        ] {
            refuses(&program(decls, expr, &arms), Code::IfConditionWrite);
        }
    }
    for (decls, expr, write) in [
        ("x: u64", "x & 7", "x += 1"),
        ("x: u64", "x < 0", "x += 1"),
        ("struct P { x: u32 }\np: P\nq: P", "p.x ^ q.x", "q.x += 1"),
        (
            "grid: [[u32; 2]; 2]\nr: u32\nc: u32",
            "grid[r][c] & 3",
            "c += 1",
        ),
        (
            "grid: [[u32; 2]; 2]\nr: u32\nc: u32",
            "grid[r][c] & 3",
            "grid[0][0] += 1",
        ),
    ] {
        refuses(
            &program(decls, expr, &format!("_ => {{ {write} }}")),
            Code::IfConditionWrite,
        );
    }
}

#[test]
fn invalid_expression_matches_have_static_diagnostics() {
    for (decls, expr) in [
        ("secret x: u32", "x & 3"),
        ("secret x: u64", "x & 7"),
        ("secret arr: [u32; 2]\ni: u32", "arr[i] & 1"),
    ] {
        refuses(&program(decls, expr, "_ => {}"), Code::SecretControl);
    }
    for arms in [
        "0 => {}",
        "0..=2 => {}, 2..=3 => {}, _ => {}",
        "2..2 => {}, _ => {}",
        "3..=1 => {}, _ => {}",
        "_ => {}, 0 => {}",
        "-1 => {}, _ => {}",
        "E::A(v) => {}, _ => {}",
        "E::B { x } => {}, _ => {}",
    ] {
        refuses(
            &program("enum E { A(u32), B { x: u32 } }\nx: u32", "x & 3", arms),
            Code::MatchPattern,
        );
    }
    refuses(
        &program("x: u8", "x ^ 1", "256 => {}, _ => {}"),
        Code::MatchPattern,
    );
    refuses(
        &program("const K: i32 = 1\nx: u32", "x & 3", "K => {}, _ => {}"),
        Code::MatchPattern,
    );
    for (decls, expr) in [
        ("struct P { x: u32 }\np: P", "(p)"),
        ("x: [u32; 2]", "(x)"),
        ("enum E { A }\ne: E", "(e)"),
    ] {
        assert!(parse_checked(&program(decls, expr, "_ => {}")).is_err());
    }
}
