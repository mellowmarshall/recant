#![doc = "Associated constant functions through the source compiler."]
use recant_syntax::parse_checked;

#[test]
fn showcase() {
    parse_checked(include_str!(
        "../../../spec/lang/ed2027/const_impl_fn_showcase.rc"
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
