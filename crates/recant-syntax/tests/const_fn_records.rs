#![doc = "Composite compile-time function source validation."]
use recant_ast::diag::Code;
use recant_syntax::parse_checked;

fn check(decls: &str, body: &str) {
    let source = format!(
        "edition \"2027\"\nstruct Point {{ x: u32, y: u32 }}\n{decls}\nx: u32\nfn main() {{ {body} }}"
    );
    parse_checked(&source).unwrap_or_else(|e| panic!("{source}\n{e:?}"));
}

#[test]
fn constructors_projections_and_tables() {
    check(
        "const fn point(x: u32, y: u32) -> Point { Point { y: y, x: x, } }\nconst fn pair(x: u32) -> (u32, u32) { (x, x + 1,) }\nconst P: Point = point(1, 2)\nconst T: [Point; 4] = [point(i, i * i) for i in 0..4]\nconst U: [(u32, u32); 4] = [pair(i) for i in 0..4]\nconst X: u32 = point(3, 4).x",
        "x += point(3, 4).x + pair(9).1 + T[2].y + U[3].0 + X",
    );
}

#[test]
fn nested_aliases_and_mutation() {
    check(
        "type P = Point\ntype Pair = (P, (u32, u32))\nstruct Line { a: Point, pair: (u32, u32), arr: [u32; 2] }\nconst fn update(a: P) -> P { let mut b = a; b.x += 1; b.y -= 1; b.x ^= 3; b.y = 7; return b }\nconst fn nested(a: Pair) -> Pair { let mut b = a; b.0.x += 1; b.1.0 = 9; b.1.1 ^= 2; b.1.0 -= 1; b.1.0 += 1; b }\nconst fn line(a: Point) -> Line { let mut b: Line = Line { a: a, pair: (2, 3), arr: [4, 5] }; b.a.y += b.arr[1]; b.a = update(a); b = Line { a: a, pair: (8, 9), arr: [2, 3] }; b }\nconst A: Point = Point { x: 3, y: 4 }\nconst B: P = update(A)\nconst N: Pair = nested((A, (2, 3)))\nconst L: Line = line(A)",
        "x += A.x + B.x + N.0.x + L.arr[1] + line(A).a.y",
    );
}

#[test]
fn unused_and_untaken_invalid_composites() {
    for declaration in [
        "const fn f() -> Point { Point { x: 1 } }",
        "const fn f() -> Point { Point { x: 1, x: 2 } }",
        "const fn f() -> Point { Point { x: 1, z: 2 } }",
        "const fn f() -> Point { Point { x: true, y: 2 } }",
        "const fn f() -> Point { (1, 2) }",
        "const fn f() -> (u32, u32) { (1, true) }",
        "const fn f() -> (u32, u32) { (1, 2, 3) }",
        "const fn f(p: Point) -> Point { p.x = 1; p }",
        "const fn f(p: Point) -> Point { let b = p; b.y += 1; b }",
        "const fn f(p: (u32, u32)) -> u32 { p.2 }",
        "const fn f(p: Point) -> u32 { p.z }",
        "const fn f(p: Point) -> Point { let mut b = p; b.x = true; b }",
        "const fn f(p: Point) -> Point { let mut b = p; b = (1, 2); b }",
        "const fn f(p: Point) -> Point { if true { return p } }",
        "const fn f(p: Point) -> Point { if false { p.x = 1 }; p }",
        "const fn f(p: Point) -> Point { if false { let b = Point { x: true, y: 2 } }; p }",
        "const fn f(p: Point) -> u32 { x }",
        "const fn f(p: secret Point) -> Point { p }",
        "const fn f(p: Missing) -> Point { Point { x: 1, y: 2 } }",
        "enum E { A, B }\nconst fn f(p: E) -> Point { p }",
        "struct Other { x: u32, y: u32 }\nconst fn f(p: Other) -> Point { p }",
        "const fn p() -> Point { Point { x: 1, y: 2 } }\nconst fn f() -> u32 { p().z }",
    ] {
        let source = format!(
            "edition \"2027\"\nstruct Point {{ x: u32, y: u32 }}\n{declaration}\nx: u32\nfn main() {{}}"
        );
        let errors = parse_checked(&source).unwrap_err();
        assert!(
            errors.iter().any(|e| e.code == Code::InvalidConst),
            "{source}\n{errors:?}"
        );
    }
}

#[test]
fn composite_resource_limits_and_runtime_calls() {
    for (decls, body, message) in [
        (
            "const fn f(p: Point) -> Point { f(p) }\nconst P: Point = f(Point { x: 1, y: 2 })",
            "",
            "MAX_CONST_CALL_DEPTH",
        ),
        (
            "const fn f(p: Point) -> Point { let mut q = p; for i in 0..100001 { q.x += 1 }; q }\nconst P: Point = f(Point { x: 1, y: 2 })",
            "",
            "MAX_CONST_STEPS",
        ),
        (
            "const fn f(n: u32) -> Point { Point { x: n, y: n } }\nconst P: [Point; 513] = [f(i) for i in 0..513]",
            "",
            "1024",
        ),
        (
            "const fn f(n: u32) -> Point { Point { x: n, y: n } }",
            "x ^= f(x).x",
            "constant",
        ),
        (
            "const fn f(n: u32) -> Point { Point { x: n, y: n } }",
            "cant f(x)",
            "const fn",
        ),
        (
            "const fn f(n: u32) -> Point { Point { x: n, y: n } }",
            "recant f(x)",
            "const fn",
        ),
    ] {
        let source = format!(
            "edition \"2027\"\nstruct Point {{ x: u32, y: u32 }}\n{decls}\nx: u32\nfn main() {{ {body} }}"
        );
        let errors = parse_checked(&source).unwrap_err();
        assert!(
            errors
                .iter()
                .any(|e| e.code == Code::InvalidConst && e.message.contains(message)),
            "{source}\n{errors:?}"
        );
    }
}

#[test]
fn field_copies_and_local_tuple_annotations() {
    check(
        "struct Data { arr: [u32; 2], point: Point }\nconst fn copy(d: Data) -> Data { Data { point: d.point, arr: d.arr } }\nconst fn f(p: Point) -> u32 { let mut t: (Point, (u32, u32)) = (p, (1, 2)); t.1.0 += 1; t.0.y = 8; t.0.y + t.1.0 }\nconst A: Data = copy(Data { arr: [1, 2], point: Point { x: 1, y: 2 } })",
        "x += f(A.point) + A.arr[1]",
    );
}

#[test]
fn default_edition_and_inferred_mutation_types() {
    let errors = parse_checked(
        "struct Point { u32 x, u32 y }\nconst fn f(p: Point) -> Point { p }\nprocedure main skip",
    )
    .unwrap_err();
    assert!(errors.iter().any(|e| e.code == Code::InvalidConst));
    for body in [
        "let mut t = (1, 2); t.0 = true; t",
        "let mut t: (u32, u32) = (1, 2); t.0 = 3; t.0 = true; t",
        "let mut t = (1, 2); if true { t.0 = true }; t",
    ] {
        let source =
            format!("edition \"2027\"\nconst fn f() -> (u32, u32) {{ {body} }}\nfn main() {{}}");
        let errors = parse_checked(&source).unwrap_err();
        assert!(
            errors.iter().any(|e| e.code == Code::InvalidConst),
            "{source}\n{errors:?}"
        );
    }
}

#[test]
fn tuple_signatures_resolve_after_prior_constants() {
    let source = "edition \"2027\"\nconst ZERO = 0\nstruct Point { x: u32, y: u32 }\nconst fn wrap(p: Point) -> (Point, u32) { (p, ZERO) }\nconst P: (Point, u32) = wrap(Point { x: 1, y: 2 })\nx: u32\nfn main() { x += P.0.x }";
    parse_checked(source).unwrap_or_else(|e| panic!("{e:?}"));
}

#[test]
fn imported_composite_functions_and_aliases() {
    let source = "edition \"2027\"\nimport \"lib.rc\" as lib\nconst P: lib::Alias = lib::make_point(1, 2)\nconst T: [lib::Pair; 4] = [lib::pair(i) for i in 0..4]\nx: u32\nfn main() { x += lib::make_point(3, 4).x + T[2].1 + P.y }";
    let read = |path: &std::path::Path| -> std::io::Result<String> {
        if path.file_name().unwrap() == "lib.rc" {
            Ok("edition \"2027\"\nstruct Point { x: u32, y: u32 }\ntype Alias = Point\ntype Pair = (u32, u32)\nconst fn make_point(x: u32, y: u32) -> Alias { Point { y: y, x: x } }\nconst fn pair(n: u32) -> Pair { let mut p: Pair = (n, n); p.1 += 1; p }".into())
        } else {
            Err(std::io::ErrorKind::NotFound.into())
        }
    };
    recant_syntax::contracts::parse_file_with(std::path::Path::new("main.rc"), source, &read)
        .unwrap_or_else(|e| panic!("{e:?}"));
}
