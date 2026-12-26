#![doc = "Invalid constant enum variant values and payload patterns through the source compiler."]

use crate::check_harness::reject_const;

const TYPES: &str = "edition \"2027\"\nenum Color { Red, Green }\nenum Option { None, Some(u32) }\nenum Op { Nop, Add { a: u32, b: u32 }, Both(u32, u32) }\nenum Sec { A { v: secret u32 } }\n";

fn rejected(declaration: &str, message: &str) {
    reject_const(TYPES, declaration, message);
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
