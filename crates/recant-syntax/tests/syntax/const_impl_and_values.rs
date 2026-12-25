#![doc = "Associated constant functions and compile-time value expressions through the source compiler."]

use crate::check_harness::check_ok;
use recant_syntax::parse_checked;

fn check(decls: &str) {
    let source =
        format!("edition \"2027\"\nstruct Point {{ x: u32, y: u32 }}\n{decls}\nfn main() {{}}");
    check_ok(&source);
}

#[test]
fn showcase() {
    parse_checked(include_str!(
        "../../../../spec/lang/ed2027/const_impl_fn_showcase.rc"
    ))
    .unwrap();
}

#[test]
fn generic_impl() {
    parse_checked(
        r#"edition "2027"
struct Vec<const N: u32> { data: [u32; N] }
const V: Vec<4> = Vec::<4>::zeros()
const assert V.sum() == 0
const assert Vec::<4>::sum(V) == 0
impl<const N: u32> Vec<N> {
    const fn zeros() -> Self { Self { data: [0; N] } }
    const fn sum(self) -> u32 { let mut sum: u32 = 0; for i in 0..N { sum += self.data[i] }; sum }
}
fn main() {}
"#,
    )
    .unwrap();
}

#[test]
fn invalid_receivers_and_methods() {
    for decl in [
        "const fn bad(self) -> u32 { 0 }",
        "const fn bad(self: Point) -> u32 { 0 }",
        "const fn bad() -> u32 { let self = 0; self }",
        "impl Point { const fn bad(&self) -> u32 { 0 } }",
        "impl Point { const fn bad(&mut self) -> u32 { 0 } }",
        "impl Point { const fn bad(x: u32, self) -> u32 { 0 } }",
        "impl Point { const fn bad(self) -> u32 { self.x += 1; self.x } }",
        "impl Point { const fn bad(self) -> u32 { if false { self.x += 1 }; 0 } }",
        "impl Point { const fn bad(self) -> u32 { match 0 { 0 => { 0 }, _ => { self.x += 1; 0 } } } }",
        "impl Point { const fn bad() -> u32 { 0 } const fn bad() -> u32 { 1 } }",
        "impl Missing { const fn bad() -> u32 { 0 } }",
        "impl Point { const fn bad() -> u32 { missing } }",
    ] {
        let src = format!("edition \"2027\"\nstruct Point {{ x: u32 }}\n{decl}\nfn main() {{}}");
        assert!(parse_checked(&src).is_err(), "accepted {src}");
    }
    for expr in ["P.origin()", "P.missing()", "n.missing()", "t.missing()"] {
        for use_site in [
            format!("const X: u32 = {expr}"),
            format!("const fn bad() -> u32 {{ {expr} }}"),
            format!("const fn bad() -> u32 {{ if false {{ return {expr} }}; 0 }}"),
            format!("const X: u32 = if false {{ {expr} }} else {{ 0 }}"),
        ] {
            let src = format!(
                "edition \"2027\"\nstruct Point {{ x: u32 }}\nconst P: Point = Point {{ x: 1 }}\nconst n: u32 = 1\nconst t: (u32, u32) = (1, 2)\n{use_site}\nimpl Point {{ const fn origin() -> u32 {{ 0 }} }}\nfn main() {{}}"
            );
            assert!(parse_checked(&src).is_err(), "accepted {src}");
        }
    }
}

#[test]
fn imported_impl_functions() {
    let source = "edition \"2027\"\nimport \"lib.rc\" as lib\nconst N: u32 = lib::Point::new(1, 2).norm2()\nconst assert N == 5\nfn main() {}";
    let read = |path: &std::path::Path| -> std::io::Result<String> {
        if path.file_name().is_some_and(|n| n == "lib.rc") {
            Ok("edition \"2027\"\nstruct Point { x: u32, y: u32 }\nimpl Point { const fn new(x: u32, y: u32) -> Self { Self { x: x, y: y } } const fn norm2(self) -> u32 { self.x * self.x + self.y * self.y } }".into())
        } else {
            Err(std::io::ErrorKind::NotFound.into())
        }
    };
    recant_syntax::contracts::parse_file_with(std::path::Path::new("main.rc"), source, &read)
        .unwrap();
}

#[test]
fn unused_generic_impl_static_checks() {
    for body in [
        "self.data[0] += 1; 0",
        "self.unknown()",
        "if false { return self.unknown() }; 0",
        "unknown",
        "match 0 { 0 => { 0 }, _ => { self.missing() } }",
    ] {
        let source = format!(
            "edition \"2027\"\nstruct Vec<const N: u32> {{ data: [u32; N] }}\nimpl<const N: u32> Vec<N> {{ const fn bad(self) -> u32 {{ {body} }} }}\nfn main() {{}}"
        );
        let errors = parse_checked(&source).unwrap_err();
        assert!(
            errors
                .iter()
                .any(|e| e.code == recant_ast::diag::Code::InvalidConst),
            "{errors:?}"
        );
    }
}

#[test]
fn generic_owner_bindings_and_associated_helpers() {
    let source = r#"edition "2027"
struct Vec<const N: u32> { data: [u32; N] }
const V: Vec<4> = Vec::<4>::zeros()
const assert V.total() == 4
impl<const M: u32> Vec<M> {
    const COUNT: u32 = M
    const fn zeros() -> Self { Self::helper() }
    const fn helper() -> Self { Self { data: [0; M] } }
    const fn total(self) -> u32 { Self::COUNT }
}
fn main() {}
"#;
    parse_checked(source).unwrap();
}

#[test]
fn imported_impls_use_their_module_receivers() {
    let source = "edition \"2027\"\nimport \"lib.rc\" as lib\nconst assert lib::N == 5\nconst assert lib::value() == 5\nfn main() {}";
    let read = |path: &std::path::Path| -> std::io::Result<String> {
        if path.file_name().is_some_and(|n| n == "lib.rc") {
            Ok("edition \"2027\"\nstruct Point { x: u32, y: u32 }\nconst P: Point = Point::new(1, 2)\nconst N: u32 = P.norm2()\nconst fn value() -> u32 { P.norm2() }\nimpl Point { const fn new(x: u32, y: u32) -> Self { Self { x: x, y: y } } const fn norm2(self) -> u32 { self.x * self.x + self.y * self.y } }".into())
        } else {
            Err(std::io::ErrorKind::NotFound.into())
        }
    };
    recant_syntax::contracts::parse_file_with(std::path::Path::new("main.rc"), source, &read)
        .unwrap();
}

#[test]
fn scalar_sites_and_lazy_branches() {
    check(
        r#"
const WIDE: bool = true
const MASK: u32 = if WIDE { 65535 } else { 255 }
const MODE: u8 = 2
const K: u32 = if false { 0 } else if MODE == 2 { 7 } else { 9 }
const M: u32 = match MODE { 0..2 => 10, 2 | 3 => { let n = 5; n + 2 }, _ => 12 }
const T: [u32; 8] = [if i % 2 == 0 { i } else { 0 } for i in 0..8]
const fn id(n: u32) -> u32 { n }
const fn calc(c: bool) -> u32 {
    let mut n = if c { 2 } else { 3 }
    n = match n { 2 => 4, _ => 5 }
    assert if c { n == 4 } else { n == 5 }
    return 1 + id(if c { n } else { match n { 5 => 8, _ => 0 } })
}
const fn guard(n: u32, d: u32) -> u32 { let x = if d != 0 { n / d } else { 0 }; x }
const A: [u32; 2] = [4, 5]
const Z: u32 = if false { A[99] } else { match 0 { 0 => 0, _ => 1 / 0 } }
const assert MASK == 65535
const assert K == 7 && M == 7 && T[6] == 6 && T[7] == 0
const assert calc(true) == 5 && calc(false) == 9
const assert guard(7, 0) == 0 && guard(8, 2) == 4 && Z == 0
const assert if true { true } else { false }
"#,
    );
}

#[test]
fn aggregate_results_and_tail_branches() {
    check(
        r#"
const P: Point = match 0 { 0 => Point { x: 1, y: 2 }, _ => Point { x: 3, y: 4 } }
const Q: (u32, u8) = if true { (1, 2) } else { (3 as u32, 4 as u8) }
const A: [u32; 2] = if false { [1, 2] } else { [3, 4] }
const fn point(c: bool) -> Point { let p = if c { Point { x: 8, y: 9 } } else { P }; p }
const fn tuple(c: bool) -> (u32, u8) { return match c { true => (5, 6), false => (7, 8) } }
const fn table(c: bool) -> [u32; 2] { if c { [9, 10] } else { [11, 12] } }
const fn tail(c: bool) -> u32 { match c { true => { let a = 7; a }, false => 8 } }
const fn nested(c: bool) -> u32 { let n = if c { if c { 4 } else { 5 } } else { match c { true => 6, false => 7 } }; n }
const assert P.x == 1 && Q.1 == 2 && A[1] == 4
const assert point(true).x == 8 && tuple(false).1 == 8 && table(true)[1] == 10
const assert tail(true) == 7 && nested(false) == 7
"#,
    );
}

#[test]
fn rejects_all_contexts() {
    for value in [
        "if true { 1 }",
        "if true { let x = 1; } else { 2 }",
        "if false { 1 } else { 2; }",
        "if true { 1 as u32 } else { 2 as i32 }",
        "if true { 1 as u32 } else { false }",
        "if true { (1, 2) } else { (1, 2, 3) }",
        "if true { [1, 2] } else { [1, 2, 3] }",
        "if true { Point { x: 1, y: 2 } } else { (1, 2) }",
        "if (1 as u32) { 1 } else { 2 }",
        "match 0 { 0 => 1 }",
        "match 0 { 0..=2 => 1, 2 => 2, _ => 0 }",
        "match 0 { 2..2 => 1, _ => 0 }",
        "match 0 { 3..1 => 1, _ => 0 }",
        "match 0 { _ => 1, 1 => 2 }",
        "match (0 as u8) { 256 => 1, _ => 0 }",
        "match (0 as u32) { true => 1, _ => 0 }",
        "match 0 { 0 => { let x = 1; }, _ => 0 }",
        "match 0 { 0 => 1 as u32, _ => false }",
        "if true { 1 } else { absent }",
        "if true { let n = 1; if true { let n = 2; }; n } else { 0 }",
        "if true { let n = 1; n = 2; n } else { 0 }",
        "if true { let (n, n) = (1, 2); n } else { 0 }",
    ] {
        for decl in [
            format!("const V = {value}"),
            format!("const fn f() -> u32 {{ let v = {value}; 0 }}\nconst V = f()"),
            format!("const fn f() -> u32 {{ let v = {value}; 0 }}"),
            format!("const fn f() -> u32 {{ if false {{ let v = {value} }}; 0 }}"),
        ] {
            let source = format!(
                "edition \"2027\"\nstruct Point {{ x: u32, y: u32 }}\n{decl}\nfn main() {{}}"
            );
            assert!(parse_checked(&source).is_err(), "accepted: {source}");
        }
    }
}

#[test]
fn scope_and_runtime_boundary() {
    for body in [
        "let v = if true { let inner = 1; inner } else { 0 }; inner",
        "let n = 1; let v = if true { let n = 2; n } else { 0 }; v",
        "let n = 1; let v = if false { n = 2; n } else { 0 }; v",
    ] {
        let source = format!("edition \"2027\"\nconst fn f() -> u32 {{ {body} }}\nfn main() {{}}");
        assert!(parse_checked(&source).is_err(), "{source}");
    }
    for value in ["if true { 2 } else { 3 }", "match 0 { _ => 2 }"] {
        for prefix in ["", "const fn id(n: u32) -> u32 { n }\n"] {
            let source =
                format!("edition \"2027\"\n{prefix}x: u32\nfn main() {{ x += 1 + {value} }}");
            assert!(parse_checked(&source).is_err(), "{source}");
        }
        assert!(parse_checked(&format!("const X = {value}\nprocedure main skip")).is_err());
    }
}

#[test]
fn imported_constants_and_functions() {
    let source = "edition \"2027\"\nimport \"lib.rc\" as lib\nconst V: u32 = if lib::FLAG { lib::choose(0) } else { lib::VALUE }\nconst assert V == 7\nfn main() {}";
    let read = |path: &std::path::Path| -> std::io::Result<String> {
        if path.file_name().unwrap() == "lib.rc" {
            Ok("edition \"2027\"\nconst FLAG: bool = true\nconst VALUE: u32 = if FLAG { 8 } else { 9 }\nconst fn choose(n: u32) -> u32 { return match n { 0 => { let value = 7; value }, _ => VALUE } }".into())
        } else {
            Err(std::io::ErrorKind::NotFound.into())
        }
    };
    recant_syntax::contracts::parse_file_with(std::path::Path::new("main.rc"), source, &read)
        .unwrap();
}

#[test]
fn exhaustive_domains_and_outer_mutation() {
    check(
        r#"
const fn all(n: u8) -> u32 { return match n { 0..=127 => 1, 128..=255 => 2 } }
const fn signed(n: i8) -> u32 { return match n { -128..=-1 => 1, 0..=127 => 2 } }
const fn change() -> u32 { let mut n: u32 = 1; let v = if true { n += 2; n } else { n += 9; n }; v + n }
const assert all(255) == 2 && signed(-1) == 1 && change() == 6
"#,
    );
}

#[test]
fn recursive_value_blocks_are_bounded_and_lazy() {
    check(
        r#"
const fn f(n: u32) -> u32 { return if n == 0 { 0 } else { let previous = f(n - 1); previous + 1 } }
const fn safe() -> u32 { return if true { 7 } else { let unused = safe(); unused } }
const assert f(5) == 5 && safe() == 7
"#,
    );
    let source = "edition \"2027\"\nconst fn forever() -> u32 { return if true { let next = forever(); next } else { 0 } }\nconst N = forever()\nfn main() {}";
    let errors = parse_checked(source).unwrap_err();
    assert!(
        errors
            .iter()
            .any(|e| e.message.contains("MAX_CONST_CALL_DEPTH")),
        "{errors:?}"
    );
}

#[test]
fn inferred_branch_types_preserve_scalar_types() {
    check(
        r#"
const N = if true { 255 } else { 0 as u8 }
const M = match 0 { 0 => 255, _ => 0 as u8 }
const T = if true { (255, 1) } else { (0 as u8, 2 as u32) }
const A: [u32; 2] = [if true { 1 } else { 2 }, match false { true => 3, false => 4 }]
const assert N == 255 && M == 255 && T.0 == 255 && A[1] == 4
"#,
    );
    for value in [
        "if true { 1 } else { 2 as u8 }",
        "match 0 { 0 => 1, _ => 2 as u8 }",
    ] {
        let source = format!(
            "edition \"2027\"\nconst N = {value}\nconst fn wrong() -> u32 {{ N }}\nfn main() {{}}"
        );
        assert!(parse_checked(&source).is_err(), "{source}");
    }
    for value in ["if true { 1 } else { 2 }", "match 0 { _ => 1 }"] {
        let source = format!(
            "edition \"2027\"\nconst fn id(n: u32) -> u32 {{ n }}\nx: u32\nfn main() {{ x += id({value}) }}"
        );
        assert!(parse_checked(&source).is_err(), "{source}");
    }
}

#[test]
fn value_blocks_keep_computed_array_lengths() {
    check(
        r#"
const fn length() -> u32 { 2 }
const fn table(c: bool) -> [u32; 2] {
    return if c { let n = length(); [7; n] } else { let n = if true { 2 } else { 3 }; [8; n] }
}
const assert table(true)[1] == 7 && table(false)[1] == 8
"#,
    );
}
