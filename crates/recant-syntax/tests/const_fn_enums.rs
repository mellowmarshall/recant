#![doc = "Constant enum values, payload matching, and enum impl const fn through the source compiler."]
use recant_ast::diag::Code;
use recant_syntax::parse_checked;

const TYPES: &str = "edition \"2027\"\nenum Color { Red, Green }\nenum Option { None, Some(u32) }\nenum Op { Nop, Add { a: u32, b: u32 }, Both(u32, u32) }\nenum Sec { A { v: secret u32 } }\n";

fn rejected(declaration: &str, message: &str) {
    let source = format!("{TYPES}{declaration}\nx: u32\nfn main() {{ x += 1 }}\n");
    let errors = parse_checked(&source).expect_err(declaration);
    assert!(
        errors
            .iter()
            .any(|e| e.code == Code::InvalidConst && e.message.contains(message)),
        "{declaration}\n{errors:?}"
    );
}

#[test]
fn showcase() {
    parse_checked(include_str!("../../../spec/lang/ed2027/const_fn_enums.rc")).unwrap();
}

#[test]
fn payload_layouts_generics_and_mutable_locals() {
    parse_checked(
        r#"edition "2027"
enum Color { Red, Green, Blue }
enum Option { None, Some(u32) }
struct In { a: u8, b: i64 }
struct Out { k: bool, inner: In }
enum Wide { Zero, Big(u64), Neg(i8), Flag(bool), Rec { o: Out, n: u16 }, Two(i64, u64) }
const B: Wide = Wide::Big(0xFFFF_FFFF_0000_0001)
const NG: Wide = Wide::Neg(-3)
const FL: Wide = Wide::Flag(true)
const RC: Wide = Wide::Rec { o: Out { k: true, inner: In { a: 7, b: -9 } }, n: 513 }
const TW: Wide = Wide::Two(-1, 5)
const fn big(w: Wide) -> u64 { match w { Wide::Big(v) => v, Wide::Two(_, v) => v, _ => 0 } }
const fn neg(w: Wide) -> i64 { match w { Wide::Neg(v) => v as i64, Wide::Two(v, _) => v, Wide::Rec { o, .. } => o.inner.b, _ => 0 } }
const fn flag(w: Wide) -> bool { match w { Wide::Flag(f) => f, Wide::Rec { o, n } => o.k && n == 513 && o.inner.a == 7, _ => false } }
const assert big(B) == 0xFFFF_FFFF_0000_0001 && big(TW) == 5 && big(FL) == 0
const assert neg(NG) == -3 && neg(TW) == -1 && neg(RC) == -9
const assert flag(FL) && flag(RC) && !flag(B)
const assert B == Wide::Big(0xFFFF_FFFF_0000_0001) && B != Wide::Big(1) && RC != Wide::Zero && Wide::Zero == Wide::Zero
const fn find(t: [Option; 3], want: u32) -> Option {
  let mut found = Option::None
  for i in 0..3 {
    match t[i] {
      Option::Some(v) => { if v == want { found = Option::Some(i) } },
      Option::None => {},
    }
  }
  found
}
const fn first<const N: u32>(t: [Option; N]) -> Option { t[0] }
const fn set(t: [Option; 3]) -> [Option; 3] { let mut u = t; u[1] = Option::None; u[2] = Option::Some(9); u }
const fn is_red(c: Color) -> bool { c == Color::Red }
const fn via_tag() -> bool { let c = Color::Red; c.is_red() && is_red(c) }
const T3: [Option; 3] = [Option::Some(5), Option::Some(6), Option::None]
const assert find(T3, 6) == Option::Some(1) && find(T3, 7) == Option::None
const assert first(T3) == Option::Some(5) && first::<3>(set(T3)) == T3[0]
const assert set(T3)[1] == Option::None && set(T3)[2] == Option::Some(9)
const assert via_tag()
x: u32
impl Color { const fn is_red(self) -> bool { self == Self::Red } }
fn main() {
  local w: Wide = RC {
    if let Wide::Rec { o, n } = w { x += n as u32 }
  } delocal w = Wide::Rec { o: Out { k: true, inner: In { a: 7, b: -9 } }, n: 513 }
  local b: Wide = Wide::Big(0x1_0000_0002) {
    if let Wide::Big(v) = b { x += (v >> 32) as u32 }
  } delocal b = Wide::Big(0x1_0000_0002)
}
"#,
    )
    .unwrap();
}

#[test]
fn unit_tags_stay_scalar_words() {
    parse_checked(
        r#"edition "2027"
enum Color { Red, Green, Blue }
enum Option { None, Some(u32) }
const T: u32 = Color::Green
const U: u32 = Option::Some
const Q = (Color::Blue, 3)
const Z = if T == 1 { Color::Blue } else { Color::Red }
const A: [u32; 2] = [Color::Blue, Color::Green]
const fn pick(tag: u32) -> u32 { match tag { Color::Red => 5, Color::Green => 6, _ => 7 } }
const fn next() -> u32 { let t = Color::Green; t + 1 }
const fn bump() -> u32 { let mut t = Color::Red; t = 5; t += Color::Blue; t }
const fn flip(c: Color) -> Color { let d = Color::Green; if c == d { Color::Red } else { d } }
const W: Color = flip(Color::Green)
const P: (Color, u32) = (Color::Green, 3)
const assert T == 1 && U == 1 && Q.0 == 2 && Z == 2 && A[0] == 2
const assert pick(Color::Green) == 6 && next() == 2 && bump() == 7
const assert W == Color::Red && Color::Green != W && P.0 == Color::Green
x: u32
c: Color
fn main() {
  x += pick(T) + next() + Z
  if c.tag == Color::Red { x += Color::Blue }
}
"#,
    )
    .unwrap();
}

#[test]
fn imported_enums_and_impl_functions() {
    let source = "edition \"2027\"\nimport \"lib.rc\" as lib\nconst A: lib::Option = lib::Option::Some(4 + 1)\nconst B: lib::Option = lib::Option::None\nconst C: lib::Op = lib::Op::Add { a: 3, b: 4 }\nconst fn sum(op: lib::Op) -> u32 { match op { lib::Op::Add { a, b } => a + b, lib::Op::Nop => 0 } }\nconst assert sum(C) + lib::Option::some(5).unwrap_or(0) + lib::make(9).unwrap_or(1) + A.unwrap_or(0) + B.unwrap_or(2) == 28\nconst assert A != B && lib::make(5) == A\nx: u32\nfn main() {\n  local o: lib::Option = lib::make(3) {\n    if let lib::Option::Some(v) = o { x += v }\n  } delocal o = lib::Option::Some(3)\n}";
    let read = |path: &std::path::Path| -> std::io::Result<String> {
        if path.file_name().is_some_and(|n| n == "lib.rc") {
            Ok("edition \"2027\"\nenum Option { None, Some(u32) }\nenum Op { Nop, Add { a: u32, b: u32 } }\nconst fn make(n: u32) -> Option { if n == 0 { Option::None } else { Option::Some(n) } }\nimpl Option {\n const fn some(v: u32) -> Self { Self::Some(v) }\n const fn unwrap_or(self, d: u32) -> u32 { match self { Self::Some(v) => v, Self::None => d } }\n}\n".into())
        } else {
            Err(std::io::ErrorKind::NotFound.into())
        }
    };
    recant_syntax::contracts::parse_file_with(std::path::Path::new("main.rc"), source, &read)
        .unwrap();
}

#[test]
fn invalid_variant_values() {
    for (declaration, message) in [
        (
            "const A: Option = Option::Nope(1)",
            "unknown variant `Nope`",
        ),
        ("const A: Option = Option::None(1)", "takes no payload"),
        ("const A: Option = Option::Some", "requires its payload"),
        (
            "const A: Option = Option::Some(1, 2)",
            "expects 1 payload values",
        ),
        (
            "const A: Option = Option::Some::<3>(1)",
            "no const arguments",
        ),
        ("const A: Op = Op::Add(1, 2)", "requires named fields"),
        ("const A: Op = Op::Both { a: 1, b: 2 }", "in parentheses"),
        ("const A: Op = Op::Nop {}", "takes no fields"),
        (
            "const A: Op = Op::Add { a: 1 }",
            "missing variant field `b`",
        ),
        (
            "const A: Op = Op::Add { a: 1, b: 2, c: 3 }",
            "unknown variant field",
        ),
        (
            "const A: Op = Op::Add { a: 1, a: 2, b: 3 }",
            "duplicate or unknown",
        ),
        (
            "const B: Op = Op::Add { a: 1, b: 2 }\nconst A: Op = Op::Add { a: 3, ..B }",
            "..base",
        ),
        ("const A: Option = Option::Some(true)", "type mismatch"),
        ("const A: Option = Color::Red", "mismatched enum types"),
        ("const A: Option = 1", "expected a value of enum `Option`"),
        ("const A: Sec = Sec::A { v: 1 }", "secret constant fields"),
        (
            "const A: Option = Option { tag: 1, p0: 3 }",
            "is not a struct",
        ),
        (
            "const A: Option = Option::Some(1)\nconst B: u32 = A.p0",
            "has no fields",
        ),
        (
            "const A: Option = Option::Some(1)\nconst B: bool = A == 1",
            "non-enum value",
        ),
        (
            "const A: Option = Option::Some(1)\nconst B: bool = A == Color::Red",
            "cannot compare enum `Option` with enum `Color`",
        ),
        (
            "const A: Color = Color::Red\nconst B: bool = A == 0",
            "non-enum value",
        ),
        (
            "const A: Color = Color::Red\nconst B: bool = A < Color::Green",
            "only `==` and `!=`",
        ),
        (
            "const fn f(c: Color) -> Option { c }",
            "mismatched enum types",
        ),
        (
            "const fn f(c: Color) -> u32 { c + 1 }",
            "only `==` and `!=`",
        ),
        (
            "const fn f(n: u32) -> Option { n }",
            "expected a value of enum `Option`",
        ),
        (
            "const fn f(o: Option) -> Option { let mut p = o; p.tag = 0; p }",
            "has no fields",
        ),
        (
            "const fn f(o: Option) -> u32 { let Option { tag, p0 } = o; tag }",
            "is not a struct",
        ),
        (
            "const fn f() -> u32 { let mut o = Option::None; o = Option::Some(1); o + 1 }",
            "only `==` and `!=`",
        ),
    ] {
        rejected(declaration, message);
    }
}

#[test]
fn invalid_payload_patterns() {
    for (declaration, message) in [
        (
            "const fn f(o: Option) -> u32 { match o { Option::Some(v) => v } }",
            "missing variants None",
        ),
        (
            "const fn f(o: Option) -> u32 { match o { Option::Some(v) => v, Option::Some(w) => w, Option::None => 0 } }",
            "already matched",
        ),
        (
            "const fn f(o: Option) -> u32 { match o { Option::None | Option::None => 1, _ => 0 } }",
            "already matched",
        ),
        (
            "const fn f(o: Option) -> u32 { match o { Color::Red => 1, _ => 0 } }",
            "not a variant of the matched enum",
        ),
        (
            "const fn f(o: Option) -> u32 { match o { Option::Nope => 1, _ => 0 } }",
            "unknown variant `Nope`",
        ),
        (
            "const fn f(o: Option) -> u32 { match o { Option::Some(a, b) => a, _ => 0 } }",
            "the pattern has 2",
        ),
        (
            "const fn f(o: Option) -> u32 { match o { Option::Some => 1, _ => 0 } }",
            "has a payload",
        ),
        (
            "const fn f(o: Option) -> u32 { match o { Option::None(v) => 1, _ => 0 } }",
            "has no payload",
        ),
        (
            "const fn f(o: Option) -> u32 { match o { Option::Some { v } => 1, _ => 0 } }",
            "requires a `( )` pattern",
        ),
        (
            "const fn f(o: Op) -> u32 { match o { Op::Add(a, b) => a, _ => 0 } }",
            "requires a `{ }` pattern",
        ),
        (
            "const fn f(o: Op) -> u32 { match o { Op::Add { a, z } => a, _ => 0 } }",
            "unknown variant field `z`",
        ),
        (
            "const fn f(o: Op) -> u32 { match o { Op::Add { a } => a, _ => 0 } }",
            "use `..` to discard",
        ),
        (
            "const fn f(o: Op) -> u32 { match o { Op::Add { a, a } => a, _ => 0 } }",
            "duplicate or unknown variant field `a`",
        ),
        (
            "const fn f(o: Op) -> u32 { match o { Op::Both(a, a) => a, _ => 0 } }",
            "duplicate payload binding `a`",
        ),
        (
            "const fn f(o: Op, a: u32) -> u32 { match o { Op::Add { a, b } => a, _ => 0 } }",
            "shadow",
        ),
        (
            "const fn f(o: Option) -> u32 { match o { Option::Some(v) => { let v = 1; v }, _ => 0 } }",
            "shadow",
        ),
        (
            "const fn f(o: Option) -> u32 { match o { Option::Some(v) => { v = 2; v }, _ => 0 } }",
            "mutable",
        ),
        (
            "const fn f(o: Option) -> u32 { match o { Option::Some(v) | Option::None => 1 } }",
            "OR-pattern cannot bind",
        ),
        (
            "const fn f(o: Option) -> u32 { match o { _ => 1, Option::None => 2 } }",
            "unreachable",
        ),
        (
            "const fn f(o: Option) -> u32 { match o { 1 => 1, _ => 0 } }",
            "requires variant patterns",
        ),
        (
            "const fn f(n: u32) -> u32 { match n { Option::Some(v) => 1, _ => 0 } }",
            "requires an enum scrutinee",
        ),
        (
            "const fn f(o: Option) -> u32 { match o { Option::Some(v) => 1, Option::None => v } }",
            "not a constant or local",
        ),
        (
            "const fn f(o: Option) -> u32 { let n = match o { Option::Some(v) => v }; n }",
            "missing variants None",
        ),
    ] {
        rejected(declaration, message);
    }
}

#[test]
fn runtime_enum_locals_take_constants_and_matching_places() {
    for (local, code) in [
        (
            "local q: Option = c { x += 1 } delocal q = c",
            Code::TypeMismatch,
        ),
        (
            "local q: Color = o { x += 1 } delocal q = o",
            Code::TypeMismatch,
        ),
        (
            "local q: Option = Color::Red { x += 1 } delocal q = Option::None",
            Code::InvalidConst,
        ),
        (
            "local q: Option = Option::Some { x += 1 } delocal q = Option::None",
            Code::InvalidConst,
        ),
        (
            "local q: Option = 1 { x += 1 } delocal q = Option::None",
            Code::TypeMismatch,
        ),
    ] {
        let source = format!("{TYPES}x: u32\no: Option\nc: Color\nfn main() {{ {local} }}\n");
        let errors = parse_checked(&source).expect_err(local);
        assert!(errors.iter().any(|e| e.code == code), "{local}\n{errors:?}");
    }
    parse_checked(&format!(
        "{TYPES}x: u32\no: Option\nc: Color\nfn main() {{\n  local q: Option = o {{ if let Option::Some(v) = q {{ x += v }} }} delocal q = o\n  local d: Color = c {{ x += 1 }} delocal d = c\n}}\n"
    ))
    .unwrap();
    parse_checked(&format!(
        "{TYPES}const X: Option = Option::Some(7)\nconst fn none() -> Option {{ Option::None }}\nx: u32\nfn main() {{\n  local a: Option = X {{ if let Option::Some(v) = a {{ x += v }} }} delocal a = Option::Some(7)\n  local b: Option = none() {{ x += 1 }} delocal b = Option::None\n  local d: Color = Color::Green {{ x += 1 }} delocal d = Color::Green\n}}\n"
    ))
    .unwrap();
}

const METHODS: &str = "impl Option {\n const fn unwrap_or(self, d: u32) -> u32 { match self { Self::Some(v) => v, Self::None => d } }\n const fn or_else(self, d: u32) -> Self { match self { Self::None => Self::Some(d), _ => self } }\n const fn fallback() -> u32 { Self::None.unwrap_or(3) }\n}\nimpl Color { const fn code(self) -> u32 { match self { Self::Red => 1, Self::Green => 2 } } }\n";

fn accepted(declaration: &str) {
    let source = format!("{TYPES}{declaration}\nx: u32\n{METHODS}fn main() {{ x += 1 }}\n");
    if let Err(errors) = parse_checked(&source) {
        panic!("{declaration}\n{errors:?}");
    }
}

#[test]
fn cross_enum_unit_tags_are_refused() {
    for (declaration, message) in [
        (
            "const assert Color::Red == Option::None",
            "cannot compare enum `Color` with enum `Option`",
        ),
        (
            "const assert Color::Red != Option::None",
            "cannot compare enum `Color` with enum `Option`",
        ),
        (
            "const fn f() -> bool { let c = Color::Green; c == Option::None }",
            "cannot compare enum `Color` with enum `Option`",
        ),
        (
            "const fn f() -> bool { let c = Color::Green; c != Option::None }",
            "cannot compare enum `Color` with enum `Option`",
        ),
        (
            "const fn f() -> bool { let c = Color::Green; c < Option::None }",
            "cannot compare enum `Color` with enum `Option`",
        ),
        (
            "const fn f() -> u32 { let c = Color::Green; match c { Option::None => 1, _ => 2 } }",
            "pattern `Option::None` is not a variant of the matched enum `Color`",
        ),
        (
            "const A: u32 = match Color::Green { Option::None => 1, _ => 2 }",
            "pattern `Option::None` is not a variant of the matched enum `Color`",
        ),
        (
            "const fn f() -> u32 { let c = Color::Green; match c { Color::Red | Option::None => 1, _ => 2 } }",
            "pattern `Option::None` is not a variant of the matched enum `Color`",
        ),
    ] {
        rejected(declaration, message);
    }
}

#[test]
fn same_enum_and_scalar_unit_tags_stay_valid() {
    for declaration in [
        "const assert Color::Red == Color::Red && Color::Red != Color::Green",
        "const assert Color::Red < Color::Green",
        "const T: u32 = Color::Red\nconst assert T == 0 && Color::Red == 0 && 1 == Color::Green",
        "const fn f(t: u32) -> u32 { match t { Color::Red => 1, _ => 2 } }\nconst assert f(0) == 1 && f(1) == 2",
        "const fn f() -> u32 { let c = Color::Green; match c { Color::Red => 1, _ => 2 } }\nconst assert f() == 2",
        "const fn f() -> bool { let c = Color::Green; c == Color::Green && c != Color::Red && c == 1 }\nconst assert f()",
        "const fn f(c: bool) -> u32 { if c { Color::Green } else { Option::None } }\nconst assert f(true) == 1",
    ] {
        accepted(declaration);
    }
}

#[test]
fn unit_variants_take_const_methods() {
    for declaration in [
        "const A: u32 = Option::None.unwrap_or(3)\nconst assert A == 3",
        "const A: u32 = Color::Green.code()\nconst assert A == 2",
        "const assert Option::None.or_else(5).unwrap_or(0) == 5",
        "const assert Option::None.or_else(5) == Option::Some(5)",
        "const assert Option::fallback() == 3",
        "const fn g() -> u32 { Option::None.unwrap_or(3) + Color::Red.code() }\nconst assert g() == 4",
        "const fn g() -> u32 { let a = Option::None.or_else(5).unwrap_or(0); a }\nconst assert g() == 5",
        "const assert Option::Some(2).unwrap_or(3) == 2",
    ] {
        accepted(declaration);
    }
    for (declaration, message) in [
        (
            "const assert Color::Green.nope() == 3",
            "unknown const receiver method `Color::nope`",
        ),
        (
            "const assert Option::Nope.unwrap_or(1) == 3",
            "`Option::Nope` is not a constant or local",
        ),
        (
            "const assert Option::Some.unwrap_or(1) == 3",
            "`Option::Some` is not a constant or local",
        ),
    ] {
        let source = format!("{TYPES}{declaration}\nx: u32\n{METHODS}fn main() {{ x += 1 }}\n");
        let errors = parse_checked(&source).expect_err(declaration);
        assert!(
            errors
                .iter()
                .any(|e| e.code == Code::InvalidConst && e.message.contains(message)),
            "{declaration}\n{errors:?}"
        );
    }
}

#[test]
fn imported_unit_variants_take_const_methods() {
    let lib = "edition \"2027\"\nenum Color { Red, Green }\nenum Option { None, Some(u32) }\nimpl Option {\n const fn unwrap_or(self, d: u32) -> u32 { match self { Self::Some(v) => v, Self::None => d } }\n const fn or_else(self, d: u32) -> Self { match self { Self::None => Self::Some(d), _ => self } }\n}\nimpl Color { const fn code(self) -> u32 { match self { Self::Red => 1, Self::Green => 2 } } }\n";
    let read = |path: &std::path::Path| -> std::io::Result<String> {
        if path.file_name().is_some_and(|n| n == "lib.rc") {
            Ok(lib.into())
        } else {
            Err(std::io::ErrorKind::NotFound.into())
        }
    };
    let check = |body: &str| {
        let source = format!(
            "edition \"2027\"\nimport \"lib.rc\" as lib\nenum Local {{ A, B }}\n{body}\nx: u32\nfn main() {{ x += 1 }}\n"
        );
        recant_syntax::contracts::parse_file_with(std::path::Path::new("main.rc"), &source, &read)
    };
    check("const A: u32 = lib::Option::None.unwrap_or(3)\nconst assert A == 3 && lib::Color::Green.code() == 2\nconst assert lib::Option::None.or_else(5).unwrap_or(0) == 5\nconst fn g() -> u32 { lib::Option::None.unwrap_or(7) + lib::Color::Green.code() }\nconst assert g() == 9").unwrap();
    for (body, message) in [
        (
            "const assert lib::Color::Red == Local::A",
            "cannot compare enum `lib::Color` with enum `Local`",
        ),
        (
            "const fn f() -> u32 { let c = Local::B; match c { lib::Color::Red => 1, _ => 2 } }",
            "is not a variant of the matched enum `Local`",
        ),
    ] {
        let errors = check(body).expect_err(body);
        assert!(
            errors.iter().any(|e| e.message.contains(message)),
            "{body}\n{errors:?}"
        );
    }
}
