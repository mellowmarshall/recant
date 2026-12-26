#![doc = "Const function array, match, destructuring, and pattern parameter checks."]

use crate::check_harness::check_ok;
use recant_ast::diag::Code;
use recant_syntax::parse_checked;

fn check(decls: &str, body: &str) {
    let source = format!(
        "edition \"2027\"\nstruct Point {{ x: u32, y: u32 }}\n{decls}\nx: u32\nfn main() {{ {body} }}"
    );
    check_ok(&source);
}

fn destructure_source(body: &str, tail: &str) -> String {
    format!(
        "edition \"2027\"\nstruct Point {{ x: u32, y: u32 }}\nstruct Other {{ x: u32, y: u32 }}\nstruct Data {{ point: Point, pair: (u32, u32), arr: [u32; 2] }}\ntype P = Point\nconst fn divmod(n: u32, d: u32) -> (u32, u32) {{ (n / d, n % d) }}\nconst fn f(p: Point) -> u32 {{ {body} }}\n{tail}\nfn main() {{}}"
    )
}

fn pattern_source(items: &str) -> String {
    format!(
        "edition \"2027\"\nstruct Point {{ x: u32, y: u32 }}\nconst A: [u32; 3] = [1, 2, 3]\nconst P: Point = Point {{ x: 1, y: 2 }}\n{items}\nfn main() {{}}"
    )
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

#[test]
fn tuples_structs_annotations_mutability_and_value_copies() {
    for body in [
        "let (mut q, r): (u32, u32) = divmod(17, 5); q += 1; assert q == 4; assert r == 2; 1",
        "let _ = p; let (_, (_, b,)) = (9, (2, 3)); assert b == 3; 1",
        "let Point { x, mut y } = p; y += 1; assert x == 1; assert y == 3; 1",
        "let P { x: a, y: mut b, } : P = p; b += 2; assert a == 1; assert b == 4; 1",
        "let Point { x, .. } = p; let Point { .., } = p; let Point { y: _, .. } = p; assert x == 1; 1",
        "let d = Data { point: p, pair: (3, 4), arr: [5, 6] }; let Data { point: Point { x: a, .. }, pair: (mut b, _), arr: mut copied } = d; b += 1; copied[0] = 99; assert d.arr[0] == 5; assert copied[0] == 99; assert a + b == 5; 1",
        "let (mut copied, _) = (p, 0); copied.x = 99; assert p.x == 1; assert copied.x == 99; 1",
        "let mut total = 0; for i in 0..2 { let (a, b) = (i, i + 1); total += a + b }; while total < 5 { let Point { x, .. } = p; total += x }; if true { let (_, y) = (0, 3); total += y }; match 0 { 0 => { let Point { x: n, .. } = p; total += n }, _ => { let _ = p } }; assert total == 9; 1",
    ] {
        let source = destructure_source(
            body,
            "const RESULT = f(Point { x: 1, y: 2 })\nconst assert RESULT == 1",
        );
        parse_checked(&source).unwrap_or_else(|e| panic!("{source}\n{e:?}"));
    }
}

#[test]
fn invalid_patterns_in_live_unused_and_untaken_contexts() {
    for (body, diagnostic) in [
        ("let mut _ = p", "wildcard"),
        ("let (a, b, c) = (1, 2)", "arity"),
        ("let (a, b) = 1", "destructuring"),
        ("let (a, b) = [1, 2]", "tuple"),
        ("let (a, b) = p", "tuple"),
        ("let Other { x, y } = p", "type mismatch"),
        ("let Point { z, .. } = p", "unknown"),
        ("let Point { x: a, x: b, .. } = p", "duplicate"),
        ("let Point { x } = p", "missing"),
        ("let Point { .. } = 1", "destructuring"),
        ("let (a, a) = (1, 2)", "duplicate"),
        ("let Point { x: a, y: a } = p", "duplicate"),
        ("let (p, _) = (1, 2)", "shadowed"),
        ("let a = 1; if true { let (a, b) = (1, 2) }", "shadowed"),
        ("let (a, _) = (1, 2); a += 1", "mutable"),
        ("let Point { x, .. } = p; x = 9", "mutable"),
        ("let (a, b): (bool, u32) = divmod(17, 5)", "type mismatch"),
        ("let Point { x: mut _, .. } = p", "wildcard"),
        (
            "let Data { point: Other { .. }, .. } = Data { point: p, pair: (1, 2), arr: [3, 4] }",
            "type mismatch",
        ),
    ] {
        for context in 0..4 {
            let body = match context {
                2 => format!("if false {{ {body} }}; 1"),
                3 => format!("match 0 {{ 1 => {{ {body} }}, _ => {{}} }}; 1"),
                _ => format!("{body}; 1"),
            };
            let source = destructure_source(
                &body,
                if context == 1 {
                    ""
                } else {
                    "const RESULT = f(Point { x: 1, y: 2 })"
                },
            );
            let errors = parse_checked(&source)
                .err()
                .unwrap_or_else(|| panic!("accepted: {source}"));
            assert!(
                errors
                    .iter()
                    .any(|e| e.code == Code::InvalidConst && e.message.contains(diagnostic)),
                "context {context}: {source}\n{errors:?}"
            );
        }
    }
}

#[test]
fn imported_patterns_aliases_and_imported_function_scopes() {
    let source = "edition \"2027\"\nimport \"lib.rc\" as lib\nconst fn f() -> u32 { let lib::Alias { x: a, y: b } = lib::Point { x: 3, y: 4 }; a + b }\nconst RESULT = f() + lib::read()\nconst assert RESULT == 10\nfn main() {}";
    let library = "edition \"2027\"\nstruct Point { x: u32, y: u32 }\ntype Alias = Point\nconst x = 99\nconst fn read() -> u32 { let Alias { x, y } = Point { x: 1, y: 2 }; x + y }";
    recant_syntax::contracts::parse_file_with(std::path::Path::new("main.rc"), source, &|_| {
        Ok(library.into())
    })
    .unwrap_or_else(|e| panic!("{e:?}"));
}

#[test]
fn destructuring_evaluates_rhs_once_and_discard_still_executes() {
    let source = "edition \"2027\"\nconst fn pair() -> (u32, u32) { let mut n = 0; for i in 0..30000 { n += 1 }; (n, n) }\nconst fn f() -> u32 { let (a, b) = pair(); a + b }\nconst RESULT = f()\nconst assert RESULT == 60000\nfn main() {}";
    parse_checked(source).unwrap();
    let source = "edition \"2027\"\nconst fn fail() -> u32 { assert false; 1 }\nconst fn f() -> u32 { let _ = fail(); 1 }\nconst RESULT = f()\nfn main() {}";
    assert!(
        parse_checked(source)
            .unwrap_err()
            .iter()
            .any(|e| e.message.contains("const fn assert failed"))
    );
}

#[test]
fn array_patterns_and_pattern_parameters_bind_copies() {
    for items in [
        "const fn f() -> u32 { let [a, mut b, _,] = A; b += a; b }\nconst assert f() == 3 && A[1] == 2",
        "const fn f() -> u32 { let [[a, b], [c, d]] = [[1, 2], [3, 4]]; let [(e, _), (_, Point { y, .. })] = [(P.x, P), (5, P)]; a + b + c + d + e + y }\nconst assert f() == 13",
        "const fn f() -> u32 { let mut t: u32 = 0; for [mut a, b] in [[1, 2], [3, 4]] { a += b; t += a }; t }\nconst assert f() == 10",
        "const V: [u32; 2] = [a + b for [a, b] in [[1, 2], [3, 4]]]\nconst assert V[0] == 3 && V[1] == 7",
        "const fn f(mut x: u32, _: u32, (a, mut b): (u32, u32), Point { x: px, .. }: Point, [c, mut d, _]: [u32; 3]) -> u32 { x += 1; b += a; d += c; x + b + px + d }\nconst assert f(A[0], 9, (1, 2), P, A) == 2 + 3 + 1 + 3 && A[1] == 2",
        "const fn g<const N: u32>(arr: [u32; N], [a, b]: [u32; N]) -> u32 { let [c, d] = arr; a + b + c + d }\nconst assert g([1, 2], [3, 4]) == 10 && g::<2>([1, 1], [1, 1]) == 4",
        "const assert P.plain() == 3 && P.add([1, 2], 3) == 9 && P.x == 1\nimpl Point { const fn plain(self) -> u32 { self.x + self.y } const fn add(mut self, [a, b]: [u32; 2], mut k: u32) -> u32 { k += a + b; self.x += k; self.x + self.y } }",
    ] {
        let source = pattern_source(items);
        parse_checked(&source).unwrap_or_else(|e| panic!("{source}\n{e:?}"));
    }
}

#[test]
fn invalid_array_patterns_and_parameters_are_invalid_const() {
    for (items, diagnostic) in [
        (
            "const fn f() -> u32 { let [a, b] = A; a }",
            "binds 2 elements but the array has 3",
        ),
        (
            "const fn f() -> u32 { let [a] = P; a }",
            "array pattern requires an array",
        ),
        (
            "const fn f() -> u32 { let [a] = 1; a }",
            "array pattern requires an array",
        ),
        ("const fn f() -> u32 { let [a, a, _] = A; a }", "duplicate"),
        (
            "const fn f() -> u32 { let [mut _, a, _] = A; a }",
            "wildcard",
        ),
        (
            "const V: [u32; 1] = [a for [mut a, _, _] in [A]]",
            "cannot be mut",
        ),
        (
            "const fn g<const N: u32>(arr: [u32; N]) -> u32 { let [a, b] = arr; a + b }\nconst V: u32 = g(A)",
            "binds 2 elements but the array has 3",
        ),
        (
            "const fn f(self: u32) -> u32 { 1 }",
            "self is only valid as an impl receiver",
        ),
        (
            "const fn f(mut self: u32) -> u32 { 1 }",
            "self is only valid as an impl receiver",
        ),
        (
            "const fn f((self, x): (u32, u32)) -> u32 { x }",
            "self is only valid as an impl receiver",
        ),
        (
            "const fn f(Point { self }: Point) -> u32 { 1 }",
            "self is only valid as an impl receiver",
        ),
        (
            "const fn f(self) -> u32 { 1 }",
            "self is only valid in impl const fn",
        ),
        (
            "const fn f((a, b): (u32, u32), a: u32) -> u32 { a }",
            "duplicate",
        ),
        (
            "const fn f([a, b]: [u32; 2]) -> u32 { let a = 1; a }",
            "shadowed",
        ),
        ("const fn f(x: u32) -> u32 { x += 1; x }", "mutable"),
        (
            "const fn f([a, b]: [u32; 2]) -> u32 { a += 1; a }",
            "mutable",
        ),
        ("const fn f(mut _: u32) -> u32 { 1 }", "wildcard"),
        (
            "const fn f([a, b]: [u32; 3]) -> u32 { a }",
            "binds 2 elements but the array has 3",
        ),
        (
            "const fn f([a, b]: u32) -> u32 { a }",
            "array pattern requires an array",
        ),
    ] {
        let source = pattern_source(items);
        let errors = parse_checked(&source).expect_err(&source);
        assert!(
            errors
                .iter()
                .any(|e| e.code == Code::InvalidConst && e.message.contains(diagnostic)),
            "{source}\n{errors:?}"
        );
    }
}
