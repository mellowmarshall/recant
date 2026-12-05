#![doc = "Constant expressions in compile-time word positions."]

use recant_ast::diag::Code;

use recant_syntax::parse_checked;

fn check(body: &str) {
    parse_checked(&format!("edition \"2027\"\n{body}")).unwrap();
}

#[test]
fn const_exprs_all_positions_and_precedence() {
    check(
        r#"
const K = 2
const M = 4
struct Point { x: u32 }
enum Mode { Idle, Add(u32) }
type Doubles = [Point; M * 2]
type Words = [u32; (1 << K) - 1]
struct Scene { pts: Doubles, words: Words, modes: [Mode; M + 1] }
scene: Scene
a: [u32; M]
double: [u32; M * 2]
points: Doubles
out: u32
fn half<const H: u32>(x: &mut u32) { x += H }
#[budget(data <= N * 16)]
fn f<const N: u32>(buf: &[u32; N], b: &mut [u32; N * 2], pts: &mut [Point; N * 2], x: &mut u32) {
  for i in 0..N - 1 { x += N }
  for i in 0..(N - 1) { b[i] += N }
  cant half::<N / 2>(x)
  recant half::<(N >> 1)>(x)
  pts[0].x += N
}
fn main() { cant f(&a, &mut double, &mut points, &mut out) }
"#,
    );
    for expr in [
        "1 + 2 * 3",
        "(1 << K) - 1",
        "~0 & 7",
        "-1 & 7",
        "7 ^ 2 | 1",
        "9 / 2 + 9 % 2",
        "(K < 4)",
        "(K == 2)",
        "(1 << 32) + 1",
    ] {
        check(&format!("const K = 2\na: [u32; {expr}]\nfn main() {{}}"));
    }
    parse_checked("const N = 4\narray a[N * 2]\nprocedure main\nfor i = 0 to N - 1 do skip rof")
        .unwrap();
}

#[test]
fn const_exprs_generic_array_constraints() {
    for (element, definition) in [("u32", ""), ("Point", "struct Point { x: u32 }")] {
        check(&format!(
            "{definition}\na: [{element}; 8]\nfn f<const N: u32>(buf: &mut [{element}; N * 2]) {{}}\nfn main() {{ cant f::<4>(&mut a) }}"
        ));
        for (call, code) in [("f", Code::InvalidConst), ("f::<3>", Code::ArraySize)] {
            let src = format!(
                "edition \"2027\"\n{definition}\na: [{element}; 8]\nfn f<const N: u32>(buf: &mut [{element}; N * 2]) {{}}\nfn main() {{ cant {call}(&mut a) }}"
            );
            let errors = parse_checked(&src).unwrap_err();
            assert!(errors.iter().any(|d| d.code == code), "{src}: {errors:?}");
        }
    }
}

#[test]
fn const_exprs_invalid_words_have_source_spans() {
    for (setup, expr, spelling) in [
        ("const N = 4", "N / 0", "/"),
        ("const N = 4", "N % 0", "%"),
        ("x: u32", "x + 1", "x"),
        ("", "UNKNOWN * 2", "UNKNOWN"),
        ("const BIG = 4294967296", "BIG + 1", "BIG"),
        ("const BYTES = b\"abc\"", "BYTES", "BYTES"),
        ("", "(m[0])", "m[0]"),
        ("a: [u32; 2]", "(a[0])", "a[0]"),
        ("x: u32", "(old(x))", "old(x)"),
        ("x: u32", "(declassify(x))", "declassify(x)"),
        ("struct P { x: u32 }\np: P", "(p.x)", "p.x"),
    ] {
        let src = format!("edition \"2027\"\n{setup}\nb: [u32; {expr}]\nfn main() {{}}");
        let errors = parse_checked(&src).unwrap_err();
        let d = errors
            .iter()
            .find(|d| d.code == Code::InvalidConst)
            .unwrap_or_else(|| panic!("{src}: {errors:?}"));
        assert_eq!(&src[d.span.start..d.span.end], spelling, "{errors:?}");
    }
    for element in ["u32", "Point"] {
        let src = format!(
            "edition \"2027\"\nstruct Point {{ x: u32 }}\na: [{element}; 2 - 2]\nfn main() {{}}"
        );
        assert!(
            parse_checked(&src)
                .unwrap_err()
                .iter()
                .any(|d| d.code == Code::ArraySize)
        );
    }
}

#[test]
fn const_exprs_share_declaration_word_semantics() {
    for (expr, expected) in [
        ("1 + 2 * 3", 7),
        ("9 / 2 + 9 % 2", 5),
        ("~0 & 7", 7),
        ("-1 & 7", 7),
        ("7 ^ 2 | 8", 13),
        ("(1 << 3) - 1", 7),
        ("(16 >> 2)", 4),
        ("(3 < 4)", 1),
        ("(3 == 3)", 1),
        ("(1 << 32) + 1", 1),
        ("(0xffffffff >> 32) + 1", 1),
        ("0xffffffff + 2", 1),
    ] {
        let src = format!(
            "edition \"2027\"\nconst EXPECT = {expr}\na: [u32; {expr}]\nb: [u32; EXPECT]\nfn main() {{}}"
        );
        let layout = recant_syntax::host_layout::read(&src).unwrap();
        assert_eq!(layout.arrays.len(), 2);
        assert!(
            layout.arrays.iter().all(|(_, _, n)| *n == expected),
            "{src}: {:?}",
            layout.arrays
        );
    }
    for source in [
        "a: [u32; 1]\nfn f<const N: u32>(buf: &[u32; N]) {}\nfn main() { cant f::<2 - 2>(&a) }",
        "struct Point { x: u32 }\na: [Point; 1]\nfn f<const N: u32>(buf: &[Point; N + 0]) {}\nfn main() { cant f::<2 - 2>(&a) }",
    ] {
        assert!(
            parse_checked(&format!("edition \"2027\"\n{source}"))
                .unwrap_err()
                .iter()
                .any(|d| d.code == Code::ArraySize)
        );
    }
}

#[test]
fn const_exprs_aliases_preserve_disallowed_form_spans() {
    for expr in ["old(x)", "declassify(x)", "m[0]", "p.x"] {
        let src = format!("edition \"2027\"\ntype Bad = [u32; ({expr})]\na: Bad\nfn main() {{}}");
        let errors = parse_checked(&src).unwrap_err();
        let d = errors
            .iter()
            .find(|d| d.code == Code::InvalidConst)
            .unwrap();
        assert_eq!(&src[d.span.start..d.span.end], expr, "{errors:?}");
    }
}

#[test]
fn const_exprs_unused_root_aliases_and_duplicate_record_spans() {
    for (body, code, spelling) in [
        (
            "const N = 4\ntype Bad = [u32; N / 0]\nfn main() {}",
            Code::InvalidConst,
            "/",
        ),
        (
            "type Bad = [u32; UNKNOWN + 1]\nfn main() {}",
            Code::InvalidConst,
            "UNKNOWN",
        ),
        (
            "type Zero = [u32; 2 - 2]\nfn main() {}",
            Code::ArraySize,
            "2 - 2",
        ),
        (
            "struct P { x: u32 }\ntype Zero = [P; 2 - 2]\nfn main() {}",
            Code::ArraySize,
            "2 - 2",
        ),
    ] {
        let src = format!("edition \"2027\"\n{body}");
        let errors = parse_checked(&src).unwrap_err();
        let d = errors
            .iter()
            .find(|d| d.code == code)
            .unwrap_or_else(|| panic!("{src}: {errors:?}"));
        assert_eq!(&src[d.span.start..d.span.end], spelling, "{errors:?}");
    }
    let dup = "edition \"2027\"\nconst N = 4\nstruct Point { x: u32 }\na: [Point; N / 0]\nb: [Point; N / 0]\nfn main() {}";
    let errors = parse_checked(dup).unwrap_err();
    let first_slash = dup.find('/').unwrap();
    let d = errors
        .iter()
        .find(|d| d.code == Code::InvalidConst)
        .unwrap();
    assert_eq!(d.span.start, first_slash, "{errors:?}");
}
