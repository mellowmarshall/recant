#![doc = "Constant struct construction and compound assignment source checks."]
use recant_syntax::parse_checked;

fn check(head: &str) {
    let src = format!("edition \"2027\"\n{head}\nfn main() {{}}");
    parse_checked(&src).unwrap_or_else(|e| panic!("{src}\n{e:?}"));
}

#[test]
fn shorthand_updates_dependencies_and_self() {
    check(
        r#"
struct Point { x: u32, y: u32 }
struct Wrap { x: u32 }
struct Line { a: Point, b: [Point; 2], t: (Point, u32) }
const P: Point = Point { x: 9, ..BASE }
const BASE: Point = Point { x, y }
const x: u32 = 1
const y: u32 = 2
const W: Wrap = Wrap { x }
const L: Line = Line { a: Point { x, ..P }, b: [Point { ..P }, BASE], t: (Point { y, ..P }, 3) }

const fn mixed(x: u32) -> Point { Point { x, ..Point::origin() } }
const fn one(x: u32) -> Wrap { Wrap { x, } }
const assert P.x == 9 && P.y == 2
const assert L.a.x == 1 && L.b[0].x == 9 && L.t.0.y == 2
const assert P.shifted(4).copied().x == 13
const assert mixed(5).x == 5 && one(7).x == 7
impl Point {
    const fn origin() -> Self { Self { x, y } }
    const fn shifted(self, dx: u32) -> Self { Self { x: self.x + dx, ..self } }
    const fn copied(self) -> Self { Self { ..self } }
}
"#,
    );
}

#[test]
fn generic_self_update_and_specialization() {
    check(
        r#"
struct Vec<const N: u32> { data: [u32; N] }

const V: Vec<2> = Vec::<2>::zero().copy().fill([3, 4])
const assert V.data[1] == 4
impl<const N: u32> Vec<N> {
    const fn zero() -> Self { Self { data: [0; N] } }
    const fn copy(self) -> Self { Self { ..self } }
    const fn fill(self, data: [u32; N]) -> Self { Self { data, ..self } }
}
"#,
    );
}

#[test]
fn blocks_are_not_shorthand_records() {
    check(
        r#"
const fn choose(flag: bool, x: u32, y: u32) -> u32 {
    let z = if flag { x } else { y }
    let mut active = flag
    while active { active = false }
    match x { 0 => { y }, _ => { z } }
}
const assert choose(true, 1, 2) == 1
const assert choose(false, 0, 2) == 2
"#,
    );
}

#[test]
fn all_compounds_on_scalar_and_composite_places() {
    for ty in ["u32", "u64", "word"] {
        check(&format!(
            r#"
struct Cell {{ x: {ty} }}
const fn calc(n: {ty}) -> {ty} {{
    let mut a = n
    a *= 6; a /= 3; a %= 7; a |= 8; a &= 15
    a <<= 2; a >>= 1; a rotl= 5; a rotr= 5
    a
}}
const fn places() -> {ty} {{
    let mut matrix: [[{ty}; 2]; 2] = [[1, 2], [3, 4]]
    let mut pts: [Cell; 2] = [Cell {{ x: 2 }}; 2]
    let mut tuple: ({ty}, {ty}) = (4, 8)
    let i: u32 = 1; let r: u32 = 1; let c: u32 = 0
    matrix[r][c] *= 3; matrix[0][i] <<= 2
    pts[i].x rotl= 5; pts[i].x rotr= 4
    tuple.0 /= 2; tuple.1 %= 3
    tuple.0 |= 8; tuple.0 &= 15; tuple.0 >>= 1
    matrix[r][c] + matrix[0][i] + pts[i].x + tuple.0 + tuple.1
}}

const assert calc(3) == 28
const assert places() == 28
const assert Cell::scale(Cell {{ x: 4 }}).x == 12
impl Cell {{ const fn scale(mut self) -> Self {{ self.x *= 3; self }} }}
"#
        ));
    }
    for ty in ["i32", "i64"] {
        check(&format!(
            r#"
const fn f(n: {ty}) -> {ty} {{ let mut a = n; a *= 3; a &= 15; a |= 16; a <<= 1; a rotl= 3; a rotr= 3; a }}
const assert f(2) == 44
"#
        ));
    }
}

#[test]
fn invalid_struct_updates_and_compounds() {
    for head in [
        "const P: Point = Point { x, x: 1 }",
        "const P: Point = Point { x, x }",
        "const P: Point = Point { x, z: 1, ..B }",
        "const P: Point = Point { x, }",
        "const P: Point = Point { ..1 }",
        "const P: Point = Point { x: 1, y: 2, ..1 }",
        "const P: Point = Point { ..B, }",
        "const P: Point = Point { ..Other { x: 1, y: 2 } }",
        "const P: Point = Point { x: true, ..B }",
        "const fn bad(x: u64) -> Point { Point { x, ..B } }",
        "const fn bad(p: Other) -> Point { Point { ..p } }",
        "const fn bad() -> Point { Point { x: 1, y: 2, ..missing } }",
        "const fn bad() -> Point { Point { x: 1, y: 2, ..bad() } }\nconst P = bad()",
        "const fn bad(a: u32) -> u32 { a *= 2; a }",
        "const fn bad() -> u32 { let a: u32 = 1; a |= 2; a }",
        "const fn bad() -> u32 { let mut a: u32 = 1; a /= 0; a }\nconst N = bad()",
        "const fn bad() -> u64 { let mut a: u64 = 1; a %= 0; a }\nconst N = bad()",
        "const fn bad() -> u32 { let mut a: u32 = 1; a <<= 32; a }\nconst N = bad()",
        "const fn bad() -> u64 { let mut a: u64 = 1; a >>= 64; a }\nconst N = bad()",
        "const fn bad() -> u32 { let mut a: u32 = 1; a <<= -1; a }\nconst N = bad()",
        "const fn bad() -> bool { let mut a = true; a *= false; a }",
        "const fn bad() -> u32 { let mut a: u32 = 1; a <<= true; a }",
        "const fn bad() -> u32 { let mut a: u32 = 1; a rotl= 32; a }\nconst N = bad()",
        "const fn bad() -> u32 { let mut a: u32 = 1; a rotr= -1; a }\nconst N = bad()",
        "const fn bad() -> i32 { let mut a: i32 = -2147483648; a /= -1; a }\nconst N = bad()",
        "const fn bad() -> i64 { let mut a: i64 = -9223372036854775808; a %= -1; a }\nconst N = bad()",
    ] {
        let src = format!(
            "edition \"2027\"\nstruct Point {{ x: u32, y: u32 }}\nstruct Other {{ x: u32, y: u32 }}\nconst x: u32 = 1\nconst B: Point = Point {{ x: 2, y: 3 }}\n{head}\nfn main() {{}}"
        );
        assert!(parse_checked(&src).is_err(), "accepted {src}");
    }
}

#[test]
fn runtime_rejects_irreversible_assignments() {
    for op in ["*=", "/=", "%=", "&=", "|=", "<<=", ">>="] {
        let src = format!("edition \"2027\"\nx: u32\nfn main() {{ x {op} 2 }}");
        assert!(parse_checked(&src).is_err(), "{src}");
    }
}

#[test]
fn local_constant_initializers_and_single_shorthand() {
    parse_checked(
        r#"edition "2027"
struct Point { x: u32, y: u32 }
struct Wrap { x: u32 }
const x: u32 = 1
const y: u32 = 2
const BASE: Point = Point { x, y }
fn main() {
    local p: Point = Point { x: 9, ..BASE } {} delocal p = Point { x: 9, ..BASE }
    local w: Wrap = Wrap { x } {} delocal w = Wrap { x }
}
"#,
    )
    .unwrap();
}

#[test]
fn imported_shorthand_and_update_references() {
    let library = "edition \"2027\"\nstruct Point { x: u32, y: u32 }\nconst x: u32 = 3\nconst y: u32 = 4\nconst BASE: Point = Point { x, y }\nconst fn make(x: u32, y: u32) -> Point { Point { x, y } }\nconst fn copy(p: Point) -> Point { Point { ..p } }\n";
    let source = "edition \"2027\"\nimport \"points.rc\" as lib\nconst x: u32 = 7\nconst y: u32 = 8\nconst P: lib::Point = lib::Point { x, y }\nconst Q: lib::Point = lib::Point { x: 9, ..lib::BASE }\nconst assert P.x == 7 && Q.y == 4 && lib::copy(lib::make(1, 2)).x == 1\nfn main() {}";
    recant_syntax::contracts::parse_file_with(std::path::Path::new("main.rc"), source, &|_| {
        Ok(library.into())
    })
    .unwrap_or_else(|e| panic!("{e:?}"));
}

#[test]
fn generic_update_rejects_different_specializations() {
    let source = r#"edition "2027"
struct Vec<const N: u32> { data: [u32; N] }
const A: Vec<2> = Vec::<2>::zero()
const B: Vec<3> = Vec::<3>::bad(A)
impl<const N: u32> Vec<N> {
    const fn zero() -> Self { Self { data: [0; N] } }
    const fn bad(base: Vec<2>) -> Self { Self { data: [0; N], ..base } }
}
fn main() {}
"#;
    assert!(parse_checked(source).is_err());
}

#[test]
fn compound_steps_boolean_rules_and_rotation_widths() {
    check(
        r#"
const fn rotate() -> u64 { let mut a: u64 = 1; a rotl= 63; a }
const fn word_rotate() -> word { let mut a: word = 1; a rotl= 33; a }
const fn bits() -> bool { let mut a: bool = true; a &= false; a |= true; a }
const assert rotate() == 9223372036854775808
const assert word_rotate() == 2
const assert bits()
"#,
    );
    for body in [
        "let mut a: u32 = 1; for i in 0..100001 { a *= 1 }; a",
        "let mut a: u64 = 1; a rotl= 64; a",
        "let mut a: u32 = 1; a rotr= true; a",
        "let mut a: u8 = 1; a rotl= 1; a",
        "let a = Point { x: 1 }; a.x *= 2; a.x",
        "let mut a: u32 = 1; a |= (2 as u64); a",
    ] {
        let source = format!(
            "edition \"2027\"\nstruct Point {{ x: u32 }}\nconst fn bad() -> u32 {{ {body} }}\nconst N = bad()\nfn main() {{}}"
        );
        assert!(parse_checked(&source).is_err(), "{source}");
    }
}

#[test]
fn longest_tokens_and_legacy_editions() {
    let source =
        "edition \"2027\"\n<<= >>= *= /= %= &= |= << >> <= >= * / % & | &mut && || // ignored\n";
    let tokens = recant_syntax::lexer::lex(source);
    assert!(tokens.errors.is_empty());
    assert_eq!(
        tokens.tokens[2..]
            .iter()
            .map(|t| t.text.as_str())
            .collect::<Vec<_>>(),
        [
            "<<=", ">>=", "*=", "/=", "%=", "&=", "|=", "<<", ">>", "<=", ">=", "*", "/", "%", "&",
            "|", "&", "mut", "&&", "||"
        ]
    );
    for edition in ["", "edition \"2026\"\n"] {
        let source = format!(
            "{edition}struct Wrap {{ var x }} const x = 1 const W = Wrap {{ x }} proc main skip end"
        );
        assert!(parse_checked(&source).is_err());
        assert_eq!(
            recant_syntax::lexer::lex(&format!("{edition}x <<= 1"))
                .tokens
                .iter()
                .rev()
                .nth(1)
                .unwrap()
                .text,
            "="
        );
    }
}

#[test]
fn forward_and_cyclic_const_struct_updates_without_const_fn() {
    let source = r#"
edition "2027"
struct Point { x: u32, y: u32 }
const Q: Point = Point { x: 9, ..P }
const P: Point = Point { x: 1, y: 2 }
const R: Point = Point { x, y: 4 }
const x: u32 = 7
const assert Q.x == 9 && Q.y == 2
const assert R.x == 7 && R.y == 4
fn main() {}
"#;
    assert!(parse_checked(source).is_ok(), "{source}");

    let cyclic = r#"
edition "2027"
struct Point { x: u32, y: u32 }
const Q: Point = Point { x: 9, ..P }
const P: Point = Point { y: 2, ..Q }
fn main() {}
"#;
    assert!(parse_checked(cyclic).is_err(), "{cyclic}");
}
