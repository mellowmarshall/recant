#![doc = "Const generic compile-time function integration."]
use recant_syntax::parse_checked;

fn check(decls: &str) {
    let source = format!("edition \"2027\"\n{decls}\nout: u32\nfn main() {{}}");
    parse_checked(&source).unwrap_or_else(|e| panic!("{source}\n{e:?}"));
}

#[test]
fn inferred_arrays_and_explicit_return_arrays() {
    check(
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
    check(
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
    check(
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
    check(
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
    check(
        "const fn f<const N: u32>(x: u32) -> u32 { if x == 0 { return 0 }; let n = f::<N>(x - 1); n + x }\nconst assert f::<4>(4) == 10",
    );
}
