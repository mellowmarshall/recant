#![doc = "Array and match const function source validation."]
use recant_ast::diag::Code;
use recant_syntax::parse_checked;

fn check(decls: &str, body: &str) {
    let source = format!(
        "edition \"2027\"\nstruct Point {{ x: u32, y: u32 }}\n{decls}\nx: u32\nfn main() {{ {body} }}"
    );
    parse_checked(&source).unwrap_or_else(|e| panic!("{source}\n{e:?}"));
}

#[test]
fn arrays_and_mutation() {
    check(
        "const fn table(a: [u32; 4]) -> [u32; 4] { let mut b = a; b[0] += 1; b[1] -= 1; b[2] ^= 3; b[3] = 9; b }\nconst A: [u32; 4] = table([1, 2, 3, 4])",
        "x += A[0] + table([1; 4])[3] + len(table([1; 4]))",
    );
}

#[test]
fn matrices_and_records() {
    check(
        "const fn mat(a: [[u32; 2]; 2]) -> [[u32; 2]; 2] { let mut b = a; b[0][1] += 5; b }\nconst fn pts() -> [Point; 2] { let mut p = [Point { x: 1, y: 2 }; 2]; p[0].x += 1; p[1] = Point { x: 4, y: 5 }; p }\nconst fn pairs() -> [(u32, u8); 2] { let mut p: [(u32, u8); 2] = [(1, 2); 2]; p[1].1 ^= 3; p }",
        "x += mat([[1, 2], [3, 4]])[0][1] + pts()[1].x + (pairs()[1].1 as u32)",
    );
}

#[test]
fn comprehensions_and_assignment() {
    check(
        "type Table = [u32; 4]\nconst fn tab() -> Table { let mut a: Table = [i for i in (0..8).step_by(2).rev()]; a = [0; 4]; a = [i * i for i in 0..4]; a }\nconst fn mat() -> [[u32; 2]; 2] { [[r + c for c in 0..2] for r in 0..2] }\nconst fn pts() -> [Point; 2] { [Point { x: i, y: i + 1 } for i in 0..2] }",
        "x += tab()[3] + mat()[1][1] + pts()[1].x",
    );
}

#[test]
fn matches_and_return_paths() {
    check(
        "const K: u32 = 3\nconst fn f(x: u32) -> u32 { match x { 0 => { return 10 }, 1 | 2 => { return 11 }, K..=7 => { return 12 }, 8..12 => { return 13 }, _ => { return 14 } } }\nconst fn b(x: bool) -> u32 { match x { true => { return 1 }, false => { return 0 } } }\nconst fn s(x: i8) -> u32 { match x { -128..=-1 => { return 1 }, 0..=127 => { return 2 } } }",
        "x += f(2) + b(true) + s(255 as i8)",
    );
}

#[test]
fn unused_and_untaken_rejections() {
    for decl in [
        "const fn f(a: [u32; 2]) -> [u32; 2] { a[0] = 1; a }",
        "const fn f() -> u32 { let a = [0; 2]; a[0] += 1; 0 }",
        "const fn f() -> u32 { let mut a = [0; 2]; if false { a[2] = 1 }; 0 }",
        "const fn f(a: [u32; 2]) -> u32 { a[-1] }",
        "const fn f(a: [u32; 2]) -> u32 { a[2] }",
        "const fn f() -> [u32; 2] { [1, 2, 3] }",
        "const fn f() -> [u32; 2] { [1, true] }",
        "const fn f() -> [u32; 0] { [0; 0] }",
        "const fn f(a: [[u32; 32]; 33]) -> u32 { 0 }",
        "const fn f() -> u32 { let a = [[0; 1024]; 1024]; 0 }",
        "const fn f(a: secret [u32; 2]) -> u32 { 0 }",
        "const fn f(x: u32) -> u32 { match x { 1..=3 => { return 1 }, 3 => { return 2 }, _ => { return 0 } } }",
        "const fn f(x: u32) -> u32 { match x { 1..1 => { return 1 }, _ => { return 0 } } }",
        "const fn f(x: u32) -> u32 { match x { 0 => { return 0 } } }",
        "const fn f(x: u32) -> u32 { match x { true => { return 0 }, _ => { return 1 } } }",
        "const fn f(x: [u32; 2]) -> u32 { match x { _ => { return 1 } } }",
        "const fn f(x: bool) -> u32 { match x { true => { return 1 }, false => { let a = 0 } } }",
    ] {
        let source = format!("edition \"2027\"\n{decl}\nx: u32\nfn main() {{}}");
        let errors = parse_checked(&source).expect_err(&source);
        assert!(
            errors.iter().any(|e| e.code == Code::InvalidConst),
            "{source}\n{errors:?}"
        );
    }
}

#[test]
fn bounds_types_and_resource_limits() {
    for (decl, body, message) in [
        (
            "const fn f() -> [u32; 2] { f() }\nconst A: [u32; 2] = f()",
            "",
            "MAX_CONST_CALL_DEPTH",
        ),
        (
            "const fn f() -> u32 { let mut n: u32 = 0; for i in 0..100001 { match i { _ => { n += 1 } } }; n }\nconst N = f()",
            "",
            "MAX_CONST_STEPS",
        ),
        (
            "const fn f(i: u32) -> u32 { let a = [0; 2]; a[i] }\nconst N = f(2)",
            "",
            "bounds",
        ),
        (
            "const fn f(i: i32) -> u32 { let a = [0; 2]; a[i] }\nconst N = f(-1)",
            "",
            "bounds",
        ),
        (
            "const fn f(a: [u32; 2]) -> u32 { a[0] }",
            "x += f([x, 0])",
            "constant",
        ),
        (
            "const fn f(a: [u32; 2]) -> u32 { a[0] }\nconst N = f([true, false])",
            "",
            "mismatch",
        ),
        (
            "const fn f() -> [u32; 2] { let mut a = [0; 2]; a = [0; 3]; a }",
            "",
            "length",
        ),
        (
            "const fn f() -> [Point; 513] { [Point { x: 0, y: 0 }; 513] }",
            "",
            "1024",
        ),
        ("const fn f(a: [u32; 4294967295]) -> u32 { 0 }", "", "1024"),
        (
            "const fn f() -> u32 { if false { match 0 { 0 => { return 0 }, 0 => { return 1 }, _ => { return 2 } } }; 0 }",
            "",
            "overlap",
        ),
    ] {
        let source = format!(
            "edition \"2027\"\nstruct Point {{ x: u32, y: u32 }}\n{decl}\nx: u32\nfn main() {{ {body} }}"
        );
        let errors = parse_checked(&source).expect_err(&source);
        assert!(
            errors
                .iter()
                .any(|e| e.code == Code::InvalidConst && e.message.contains(message)),
            "{source}\n{errors:?}"
        );
    }
    let source = "const fn f() -> [u32; 2] { [0; 2] }\nprocedure main skip";
    assert!(
        parse_checked(source)
            .unwrap_err()
            .iter()
            .any(|e| e.code == Code::InvalidConst)
    );
}

#[test]
fn array_parameter_length_and_match_constants() {
    let source = "edition \"2027\"\nstruct Point { x: u32, y: u32 }\nconst K: u32 = 2\nconst fn f(a: [u32; 2]) -> u32 { match len(a) { K => { return a[0] }, Point::LIMIT => { return 3 }, _ => { return 0 } } }\nx: u32\nimpl Point { const LIMIT: u32 = 3 }\nfn main() { x += f([1, 2]) }";
    parse_checked(source).unwrap_or_else(|e| panic!("{e:?}"));
}

#[test]
fn immutable_local_index_bounds_checked_without_calls() {
    for body in [
        "let a = [0; 2]; let i = -1; a[i]",
        "let a = [0; 2]; let i = 2; a[i]",
        "let mut a = [0; 2]; let i = 2; if false { a[i] = 9 }; 0",
    ] {
        let source = format!("edition \"2027\"\nconst fn f() -> u32 {{ {body} }}\nfn main() {{}}");
        let errors = parse_checked(&source).expect_err(&source);
        assert!(
            errors
                .iter()
                .any(|e| e.code == Code::InvalidConst && e.message.contains("bounds")),
            "{source}\n{errors:?}"
        );
    }
}

#[test]
fn inferred_array_element_types_and_index_types() {
    for body in [
        "let mut a = [0; 2]; a[0] = true; 0",
        "let a = [0, true]; 0",
        "let a = [0; 2]; a[true]",
    ] {
        let source = format!("edition \"2027\"\nconst fn f() -> u32 {{ {body} }}\nfn main() {{}}");
        assert!(
            parse_checked(&source)
                .unwrap_err()
                .iter()
                .any(|e| e.code == Code::InvalidConst)
        );
    }
    check(
        "const fn f() -> u32 { match -1 { -1 => { return 7 }, _ => { return 8 } } }",
        "x += f()",
    );
}

#[test]
fn comprehensions_use_parameter_axis_lengths_and_local_repeat_counts() {
    check(
        "const fn f(a: [u32; 2]) -> [u32; 2] { [a[i] + 1 for i in 0..len(a)] }\nconst fn g() -> [u32; 2] { let n = 2; [0; n] }",
        "x += f([1, 2])[1] + g()[0]",
    );
}

#[test]
fn known_indices_preserve_scalar_cast_types() {
    check(
        "const fn f() -> u32 { let a: u8 = 255; let i = (a + 1) as u32; let b = [7; 2]; b[i] }",
        "x += f()",
    );
    let source =
        "edition \"2027\"\nconst fn f() -> u32 { let a: [u8; 2] = [300, 0]; 0 }\nfn main() {}";
    assert!(
        parse_checked(source)
            .unwrap_err()
            .iter()
            .any(|e| e.code == Code::InvalidConst)
    );
}
