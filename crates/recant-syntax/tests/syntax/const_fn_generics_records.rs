#![doc = "Const generic and composite compile-time function source validation."]

use crate::check_harness::check_ok;
use recant_ast::diag::Code;
use recant_syntax::parse_checked;

fn check_generic(decls: &str) {
    let source = format!("edition \"2027\"\n{decls}\nout: u32\nfn main() {{}}");
    check_ok(&source);
}

fn check_record(decls: &str, body: &str) {
    let source = format!(
        "edition \"2027\"\nstruct Point {{ x: u32, y: u32 }}\n{decls}\nx: u32\nfn main() {{ {body} }}"
    );
    check_ok(&source);
}

#[test]
fn inferred_arrays_and_explicit_return_arrays() {
    check_generic(
        r#"
const fn sum<const N: u32>(a: [u32; N]) -> u32 { let mut s: u32 = 0; for i in 0..N { s += a[i] }; s }
const fn dot<const N: u32>(a: [u32; N], b: [u32; N]) -> u32 { let mut s: u32 = 0; for i in 0..N { s += a[i] * b[i] }; s }
const fn reverse<const N: u32>(a: [u32; N]) -> [u32; N] { let mut b: [u32; N] = [0; N]; for i in 0..N { b[i] = a[N - 1 - i] }; b }
const fn iota<const N: u32>() -> [u32; N] { [i for i in 0..N] }
const A: [u32; 3] = [2, 3, 4]
const assert sum(A) == 9
const assert sum([7]) == 7
const assert dot(A, A) == 29
const assert dot::<3>(A, A) == 29
const assert reverse(A)[0] == 4
const assert reverse::<3>(A)[2] == 2
const assert iota::<6>()[5] == 5
"#,
    );
}

#[test]
fn nested_matrix_record_and_tuple_inference() {
    check_generic(
        r#"
struct Point { x: u32, y: u32 }
const fn inner<const N: u32>(a: [u32; N]) -> u32 { a[0] + N }
const fn outer<const N: u32>(a: [u32; N]) -> u32 { inner::<N>(a) + inner(a) }
const fn matrix<const R: u32, const C: u32>(a: [[u32; C]; R]) -> [[u32; C]; R] { a }
const fn point<const N: u32>(a: [Point; N]) -> u32 { a[0].x + N }
const fn tuple<const N: u32>(a: ([u32; N], u32)) -> (u32, [u32; N]) { (a.1, a.0) }
const fn plus<const N: u32>() -> [u32; N + 1] { [0; N + 1] }
const fn more<const N: u32>() -> [u32; N + 1] { plus::<N>() }
const assert outer([5, 6]) == 14
const assert matrix([[1, 2, 3], [4, 5, 6]])[1][2] == 6
const assert point([Point { x: 5, y: 7 }; 2]) == 7
const assert tuple(([1, 2, 3], 9)).0 == 9
const assert tuple(([1, 2, 3], 9)).1[2] == 3
const assert more::<2>()[2] == 0
"#,
    );
}

#[test]
fn bad_calls_in_live_unused_and_untaken_contexts() {
    let functions = r#"
const fn dot<const N: u32>(a: [u32; N], b: [u32; N]) -> u32 { a[0] + b[0] }
const fn iota<const N: u32>() -> [u32; N] { [0; N] }
const fn plain(a: u32) -> u32 { a }
const fn last<const N: u32>(a: [u32; N]) -> u32 { if false { return a[N] }; a[0] }
"#;
    for call in [
        "dot::<2, 3>([1, 2], [1, 2])",
        "dot([1, 2], [1, 2, 3])",
        "iota()[0]",
        "plain::<2>(1)",
        "iota::<0>()[0]",
        "iota::<4294967296>()[0]",
        "iota::<-1>()[0]",
        "iota::<true>()[0]",
        "last([1, 2])",
    ] {
        for context in [
            format!("const X = {call}"),
            format!("const fn unused() -> u32 {{ {call} }}"),
            format!("const fn unused() -> u32 {{ if false {{ return {call} }}; 0 }}"),
            format!(
                "const fn unused() -> u32 {{ match 0 {{ 1 => {{ return {call} }}, _ => {{ return 0 }} }} }}"
            ),
        ] {
            let source =
                format!("edition \"2027\"\n{functions}\n{context}\nout: u32\nfn main() {{}}");
            assert!(parse_checked(&source).is_err(), "accepted {source}");
        }
    }
}

#[test]
fn unused_generic_bodies_are_checked() {
    for declaration in [
        "const fn f<const N: u32>(a: [u32; N]) -> u32 { a[-1] }",
        "const fn f<const N: u32>() -> [u32; N] { [1, 2] }",
        "const fn f<const N: u32, const M: u32>(a: [u32; N]) -> [u32; M] { a }",
        "const fn f<const N: u32, const M: u32>(a: [u32; N], b: [u32; M]) -> [u32; N] { if true { a } else { b } }",
        "const fn f<const N: u32, const N: u32>(a: [u32; N]) -> u32 { 0 }",
        "const fn f<const N: u32>(N: u32) -> u32 { N }",
        "const fn f<const N: u32>() -> u32 { let N = 2; N }",
        "const fn f<const N: u32>(a: [u32; N]) -> u32 { missing }",
        "const fn f<const N: u32>(a: [u32; N]) -> u32 { true }",
        "const fn f<const N: u32>(a: [u32; N]) -> u32 { let x = 2 }",
        "const fn f<const N: u32>(a: [u32; N]) -> u32 { break; 0 }",
        "const fn f<const N: u32>(a: [u32; N]) -> u32 { continue; 0 }",
        "const fn f<const N: u32>(a: [u32; N]) -> u32 { let x = 2; x += 1; x }",
        "const fn f<const N: u32>(a: [u32; N]) -> u32 { let mut x: u32 = true; x }",
        "const fn f<const N: u32>(a: [u32; N]) -> [bool; N] { a }",
    ] {
        let source = format!("edition \"2027\"\n{declaration}\nout: u32\nfn main() {{}}");
        assert!(parse_checked(&source).is_err(), "accepted {source}");
    }
}

#[test]
fn explicit_arguments_are_checked_without_wrapping() {
    for arg in ["4294967295 + 1", "0 - 1", "65536 * 65536", "n"] {
        let source = format!(
            "edition \"2027\"\nconst n: u32 = 2\nconst fn f<const N: u32>() -> u32 {{ N }}\nconst fn caller(n: u32) -> u32 {{ f::<{arg}>() }}\nout: u32\nfn main() {{}}"
        );
        assert!(parse_checked(&source).is_err(), "accepted {source}");
    }
    check_generic(
        "const fn f<const N: u32>() -> u32 { N }\nconst fn outer<const M: u32>() -> u32 { f::<M + 1>() }\nconst assert outer::<4>() == 5",
    );
}

#[test]
fn generic_bounds_in_untaken_value_branches() {
    for body in [
        "if false { a[N] } else { 0 }",
        "match 0 { 1 => a[N], _ => 0 }",
    ] {
        let source = format!(
            "edition \"2027\"\nconst fn f<const N: u32>(a: [u32; N]) -> u32 {{ {body} }}\nconst X = f([1, 2])\nout: u32\nfn main() {{}}"
        );
        assert!(parse_checked(&source).is_err(), "accepted {source}");
    }
}

#[test]
fn imported_generic_functions_keep_their_module_environment() {
    let lib = "edition \"2027\"\nconst OFFSET: u32 = 7\nconst fn helper<const M: u32>(a: [u32; M]) -> u32 { a[0] + M + OFFSET }\nconst fn sum<const N: u32>(a: [u32; N]) -> u32 { helper(a) }\nconst fn iota<const N: u32>() -> [u32; N] { [i + OFFSET for i in 0..N] }\n";
    let source = "edition \"2027\"\nimport \"generic.rc\" as lib\nconst OFFSET: u32 = 100\nconst assert lib::sum([1, 2]) == 10\nconst assert lib::iota::<6>()[5] == 12\nout: u32\nfn main() { out += lib::sum::<2>([1, 2]) }";
    let read = |path: &std::path::Path| -> std::io::Result<String> {
        if path.file_name().unwrap() == "generic.rc" {
            Ok(lib.into())
        } else {
            Err(std::io::ErrorKind::NotFound.into())
        }
    };
    recant_syntax::contracts::parse_file_with(std::path::Path::new("main.rc"), source, &read)
        .unwrap_or_else(|e| panic!("{e:?}"));
}

#[test]
fn callee_globals_do_not_inherit_caller_parameters() {
    check_generic(
        "const N: u32 = 7\nconst fn global() -> u32 { N }\nconst fn f<const N: u32>() -> u32 { global() + N }\nconst assert f::<2>() == 9",
    );
}

#[test]
fn generic_recursion_is_bounded_even_during_constant_inference() {
    for body in [
        "let x = f::<N>(); x",
        "let a: [u32; N] = [f::<N>() for i in 0..N]; a[0]",
    ] {
        let source = format!(
            "edition \"2027\"\nconst fn f<const N: u32>() -> u32 {{ {body} }}\nconst X = f::<1>()\nout: u32\nfn main() {{}}"
        );
        let errors = parse_checked(&source).expect_err(&source);
        assert!(
            errors
                .iter()
                .any(|e| e.message.contains("MAX_CONST_CALL_DEPTH")),
            "{errors:?}"
        );
    }
    check_generic(
        "const fn f<const N: u32>(x: u32) -> u32 { if x == 0 { return 0 }; let n = f::<N>(x - 1); n + x }\nconst assert f::<4>(4) == 10",
    );
}

#[test]
fn constructors_projections_and_tables() {
    check_record(
        "const fn point(x: u32, y: u32) -> Point { Point { y: y, x: x, } }\nconst fn pair(x: u32) -> (u32, u32) { (x, x + 1,) }\nconst P: Point = point(1, 2)\nconst T: [Point; 4] = [point(i, i * i) for i in 0..4]\nconst U: [(u32, u32); 4] = [pair(i) for i in 0..4]\nconst X: u32 = point(3, 4).x",
        "x += point(3, 4).x + pair(9).1 + T[2].y + U[3].0 + X",
    );
}

#[test]
fn nested_aliases_and_mutation() {
    check_record(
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
    check_record(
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
