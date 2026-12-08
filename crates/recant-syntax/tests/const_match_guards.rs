#![doc = "Constant match arm guards through the source compiler."]
use recant_ast::diag::Code;
use recant_syntax::parse_checked;

const TYPES: &str = "edition \"2027\"\nenum Color { Red, Green, Blue }\nenum Option { None, Some(u32) }\nenum Op { Nop, Add { a: u32, b: u32 }, Both(u32, u32) }\nstruct Point { x: u32, y: u32 }\n";

fn source(declaration: &str) -> String {
    format!("{TYPES}{declaration}\nx: u32\nfn main() {{ x += 1 }}\n")
}

fn rejected(declaration: &str, code: Code, message: &str) {
    let errors = parse_checked(&source(declaration)).expect_err(declaration);
    assert!(
        errors
            .iter()
            .any(|e| e.code == code && e.message.contains(message)),
        "{declaration}\n{errors:?}"
    );
}

#[test]
fn guards_select_arms_in_order_and_fall_through() {
    for declaration in [
        "const fn f(o: Option) -> u32 { match o { Option::Some(v) if v > 10 => 2, Option::Some(v) if v > 0 => 1, Option::Some(v) => v, Option::None => 9 } }\nconst assert f(Option::Some(11)) == 2 && f(Option::Some(4)) == 1 && f(Option::Some(0)) == 0 && f(Option::None) == 9",
        "const fn f(o: Op) -> u32 { match o { Op::Both(a, b) if a == b => a, Op::Add { a, b } if a + b > 5 => a, Op::Add { a, .. } => a + 100, _ => 0 } }\nconst assert f(Op::Both(3, 3)) == 3 && f(Op::Both(3, 4)) == 0 && f(Op::Add { a: 4, b: 2 }) == 4 && f(Op::Add { a: 1, b: 2 }) == 101",
        "const fn f(c: Color, flag: bool) -> u32 { match c { Color::Red | Color::Blue if flag => 1, Color::Red => 2, Color::Blue => 3, Color::Green => 4 } }\nconst assert f(Color::Blue, true) == 1 && f(Color::Blue, false) == 3 && f(Color::Red, false) == 2 && f(Color::Green, true) == 4",
        "const fn f(o: Option, flag: bool) -> u32 { match o { _ if flag => 1, Option::None => 0, Option::Some(_) => 3 } }\nconst assert f(Option::None, false) == 0 && f(Option::None, true) == 1 && f(Option::Some(1), false) == 3",
        "const fn f(x: u32) -> u32 { match x { 0..=255 if x % 2 == 0 => { return 1 }, 0..=255 => { return 2 }, 300 | 302 if x == 300 => { return 3 }, _ if x > 1000 => { return 5 }, _ => { return 4 } } }\nconst assert f(4) == 1 && f(5) == 2 && f(300) == 3 && f(302) == 4 && f(2000) == 5",
        "const fn f<const N: u32>(v: u32) -> u32 { match v { 0..=100 if v < N => v, _ => N } }\nconst assert f::<4>(3) == 3 && f::<4>(9) == 4 && f::<200>(150) == 200",
        "const fn f(n: u32) -> u32 { match n { 0 | 1 => 1, _ if f(n - 1) > 0 => n * f(n - 1), _ => 0 } }\nconst assert f(5) == 120",
        "const fn f(v: u32, p: Point) -> u32 { match v { _ if v.count_ones() == 2 && p == Point { x: 1, y: 2 } => 1, _ => 2 } }\nconst assert f(3, Point { x: 1, y: 2 }) == 1 && f(3, Point { x: 1, y: 3 }) == 2 && f(7, Point { x: 1, y: 2 }) == 2",
        "const fn f(n: u32) -> u32 { let mut i: u32 = 0; let mut hits: u32 = 0; while i < n { match i { _ if i % 2 == 0 => { hits += 1 }, _ => {} }; i += 1 }; hits }\nconst assert f(6) == 3",
        "const fn f(o: Option, k: u32) -> u32 { match o { Option::Some(v) if match k { 2 if v > 4 => true, _ => false } => v + k, _ => 0 } }\nconst assert f(Option::Some(5), 2) == 7 && f(Option::Some(5), 3) == 0 && f(Option::Some(1), 2) == 0",
        "const fn f(o: Option) -> u32 { let mut t: u32 = 0; match o { Option::Some(v) if v > 3 => { t += v }, _ => {} }; match o { Option::Some(v) if v > 1 => { t += v }, _ => {} }; t }\nconst assert f(Option::Some(5)) == 10 && f(Option::Some(2)) == 2 && f(Option::None) == 0",
        "const fn f(o: Option) -> u32 { if let Option::Some(v) = o { match v { 0..=9 if v > 4 => 1, _ => 2 } } else { 0 } }\nconst assert f(Option::Some(5)) == 1 && f(Option::Some(3)) == 2 && f(Option::None) == 0",
        "const FLAG: bool = true\nconst A: u32 = match Option::Some(12) { Option::Some(v) if v > 10 => v + 1, Option::Some(_) => 0, Option::None => 99 }\nconst B: u32 = match 6 { 0..=10 if A % 2 == 0 => 1, 0..=10 => 2, _ if FLAG => 3, _ => 4 }\nconst assert A == 13 && B == 2\nconst assert match Option::Some(3) { Option::Some(v) if v > 5 => false, Option::Some(v) if v == 3 => true, _ => false }",
    ] {
        parse_checked(&source(declaration)).unwrap_or_else(|e| panic!("{declaration}\n{e:?}"));
    }
}

#[test]
fn guarded_arms_do_not_cover_their_patterns() {
    for (declaration, message) in [
        (
            "const fn f(o: Option, flag: bool) -> u32 { match o { Option::Some(v) if v > 0 => v, Option::None if flag => 0 } }",
            "match is missing variants None, Some",
        ),
        (
            "const fn f(o: Option, flag: bool) -> u32 { match o { Option::Some(v) => v, _ if flag => 0 } }",
            "match is missing variants None",
        ),
        (
            "const fn f(o: Option) -> u32 { match o { Option::Some(v) if v > 3 => { return v }, Option::None => { return 1 } } }",
            "match is missing variants Some",
        ),
        (
            "const A: u32 = match Option::Some(3) { Option::Some(v) if v > 5 => v, Option::None => 0 }",
            "match is missing variants Some",
        ),
        (
            "const fn f(c: Color, flag: bool) -> u32 { match c { Color::Red | Color::Blue if flag => 1, Color::Green => 4 } }",
            "match is missing variants Red, Blue",
        ),
        (
            "const fn f(n: u32) -> u32 { match n { 0..=10 if n > 2 => 1, _ if n > 20 => 2 } }",
            "match is not exhaustive",
        ),
        (
            "const fn f(n: bool) -> u32 { match n { true => 1, false if n => 2 } }",
            "match is not exhaustive",
        ),
        (
            "const A: u32 = match 3 { 0..=0xFFFF_FFFF if true => 1 }",
            "match is not exhaustive",
        ),
    ] {
        rejected(declaration, Code::InvalidConst, message);
    }
}

#[test]
fn arms_after_unguarded_coverage_stay_unreachable() {
    for (declaration, message) in [
        (
            "const fn f(o: Option, flag: bool) -> u32 { match o { _ => 1, Option::None if flag => 0 } }",
            "arm after wildcard is unreachable",
        ),
        (
            "const fn f(o: Option) -> u32 { match o { Option::Some(v) => v, Option::Some(v) if v > 1 => 0, Option::None => 1 } }",
            "variant `Some` is already matched",
        ),
        (
            "const fn f(c: Color, flag: bool) -> u32 { match c { Color::Red | Color::Red if flag => 1, _ => 0 } }",
            "variant `Red` is already matched",
        ),
        (
            "const fn f(n: u32) -> u32 { match n { _ => 1, 5 if n > 2 => 1 } }",
            "arm after wildcard is unreachable",
        ),
        (
            "const fn f(n: u32) -> u32 { match n { 0..=10 => 1, 5 if n > 2 => 1, _ => 2 } }",
            "match patterns overlap",
        ),
        (
            "const fn f(n: u32) -> u32 { match n { 5 if n > 2 => 1, 5 => 2, 0..=9 => 3, _ => 2 } }",
            "match patterns overlap",
        ),
        (
            "const fn f(n: u32) -> u32 { match n { 1 | 1 if n > 2 => 1, _ => 0 } }",
            "match patterns overlap",
        ),
    ] {
        rejected(declaration, Code::InvalidConst, message);
    }
}

#[test]
fn guard_types_scopes_and_evaluation_errors() {
    for (declaration, message) in [
        (
            "const fn f(n: u32, p: Point) -> u32 { match n { 1 if p => 1, _ => 0 } }",
            "condition requires bool or word",
        ),
        (
            "const fn f(n: u32, o: Option) -> u32 { match n { 1 if o => 1, _ => 0 } }",
            "condition requires bool or word",
        ),
        (
            "const fn f(o: Option, a: [u32; 2]) -> u32 { match o { Option::Some(v) if a => v, _ => 0 } }",
            "condition requires bool or word",
        ),
        (
            "const A: u32 = match Option::Some(3) { Option::Some(v) if (v, v) => v, _ => 0 }",
            "condition requires bool or word",
        ),
        (
            "const fn f(n: u64) -> u32 { match 1 { 1 if n + 1 => 1, _ => 0 } }",
            "condition requires bool or word",
        ),
        (
            "const fn f(o: Option) -> u32 { match o { Option::Some(v) if v > 3 => v, _ => v } }",
            "`v` is not a constant or local",
        ),
        (
            "const fn f(o: Option) -> u32 { match o { Option::Some(v) if v > 3 => v, _ if v > 1 => 0, _ => 1 } }",
            "`v` is not a constant or local",
        ),
        (
            "const A: u32 = match Option::Some(3) { Option::Some(v) if v > 5 => v, Option::Some(w) if v > 1 => w, _ => 0 }",
            "`v` is not a constant or local",
        ),
        (
            "const fn f(o: Option) -> u32 { let t = match o { Option::Some(v) if v > 3 => v, _ => 1 }; t + v }",
            "`v` is not a constant or local",
        ),
        (
            "const fn f(o: Option) -> u32 { match o { Option::Some(v) if 10 / v > 3 => v, _ => 1 } }\nconst A: u32 = f(Option::Some(0))",
            "division or remainder by zero",
        ),
        (
            "const A: u32 = match 0 { 0 if 1 / 0 == 1 => 1, _ => 2 }",
            "division or remainder by zero",
        ),
        (
            "const fn spin(n: u32) -> bool { let mut i: u32 = n; while true { i += 1 }; true }\nconst fn f(n: u32) -> u32 { match n { _ if spin(n) => 1, _ => 0 } }\nconst A: u32 = f(1)",
            "MAX_CONST_STEPS (100000) exceeded",
        ),
        (
            "const fn f(o: Option) -> u32 { match o { Option::Some(v) | Option::None if true => 1, _ => 0 } }",
            "OR-pattern cannot bind",
        ),
    ] {
        rejected(declaration, Code::InvalidConst, message);
    }
}

#[test]
fn false_guard_drops_payload_bindings_before_the_next_arm() {
    parse_checked(&source(
        "const fn f(o: Option) -> u32 { match o { Option::Some(v) if v > 9 => v, Option::Some(v) if v > 5 => v + 1, Option::Some(v) => v + 2, Option::None => { let v = 3; v } } }\nconst assert f(Option::Some(10)) == 10 && f(Option::Some(6)) == 7 && f(Option::Some(1)) == 3 && f(Option::None) == 3\nconst A: u32 = match Option::Some(1) { Option::Some(v) if v > 9 => v, Option::Some(v) => v + 5, Option::None => 0 }\nconst assert A == 6",
    ))
    .unwrap();
}

#[test]
fn runtime_match_arms_refuse_guards() {
    for declaration in [
        "o: Option\nfn g() { match o { Option::Some(v) if v > 0 => { x += v } Option::None => { x += 1 } } }",
        "n: u32\nfn g() { match n { 1 if x > 0 => { x += 1 } _ => { x += 2 } } }",
    ] {
        rejected(declaration, Code::Syntax, "found `if`");
    }
}

#[test]
fn imported_aliases_in_patterns_and_guards() {
    let source = "edition \"2027\"\nimport \"lib.rc\" as lib\nenum Option { None, Some(u32) }\nconst C: u32 = match lib::Option::Some(7) { lib::Option::Some(v) if v == lib::LIMIT => 70, lib::Option::Some(v) if lib::pred(v) => v, _ => 0 }\nconst fn near(o: Option) -> u32 { match o { Option::Some(lib) if lib > 3 => lib, Option::Some(v) if lib::pred(v + 3) => lib::LIMIT, Option::Some(_) => 2, Option::None => 0 } }\nconst assert C == 70 && near(Option::Some(5)) == 5 && near(Option::Some(1)) == 7 && near(Option::Some(0)) == 2\nconst assert lib::pick(lib::Option::Some(7)) == 1 && lib::pick(lib::Option::Some(5)) == 5\nconst assert lib::pick(lib::Option::Some(2)) == 2 && lib::pick(lib::Option::None) == 1000\nx: u32\nfn main() { x += C }\n";
    let read = |path: &std::path::Path| -> std::io::Result<String> {
        if path.file_name().is_some_and(|n| n == "lib.rc") {
            Ok("edition \"2027\"\nenum Option { None, Some(u32) }\nconst LIMIT: u32 = 7\nconst v: u32 = 1000\nconst fn pred(n: u32) -> bool { n > 3 }\nconst fn pick(o: Option) -> u32 { match o { Option::Some(v) if v == LIMIT => 1, Option::Some(v) if pred(v) => v, Option::Some(_) => 2, Option::None => v } }\n".into())
        } else {
            Err(std::io::ErrorKind::NotFound.into())
        }
    };
    recant_syntax::contracts::parse_file_with(std::path::Path::new("main.rc"), source, &read)
        .unwrap();
}
