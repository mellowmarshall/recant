#![doc = "Constant match arm guards and postfix constant receivers through the source compiler."]

use crate::check_harness::{check_ok, reject_msg};
use recant_ast::diag::Code;
use recant_syntax::parse_checked;

const MATCH_TYPES: &str = "edition \"2027\"\nenum Color { Red, Green, Blue }\nenum Option { None, Some(u32) }\nenum Op { Nop, Add { a: u32, b: u32 }, Both(u32, u32) }\nstruct Point { x: u32, y: u32 }\n";

const POSTFIX_TYPES: &str = "edition \"2027\"\nstruct Point { x: u32, y: u32 }\nconst A: u32 = 5\nconst B: u32 = 3\nconst FLAG: bool = true\n";
const IMPL: &str = "impl Point {\n  const fn norm(self) -> u32 { self.x * self.x + self.y * self.y }\n  const fn translate(self, dx: u32, dy: u32) -> Point { Point { x: self.x + dx, y: self.y + dy } }\n  const fn bump(mut self) -> Point {\n    self.x += 1\n    self\n  }\n}\n";

fn match_source(declaration: &str) -> String {
    format!("{MATCH_TYPES}{declaration}\nx: u32\nfn main() {{ x += 1 }}\n")
}

fn reject_match(declaration: &str, code: Code, message: &str) {
    reject_msg(&match_source(declaration), code, message);
}

fn postfix_source(declaration: &str, body: &str) -> String {
    format!("{POSTFIX_TYPES}{declaration}\nout: u32\n{IMPL}fn main() {{\n  {body}\n}}\n")
}

fn accepted(declaration: &str, body: &str) {
    check_ok(&postfix_source(declaration, body));
}

fn reject_postfix(declaration: &str, body: &str, code: Code, message: &str) {
    reject_msg(&postfix_source(declaration, body), code, message);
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
        check_ok(&match_source(declaration));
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
        reject_match(declaration, Code::InvalidConst, message);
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
        reject_match(declaration, Code::InvalidConst, message);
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
        reject_match(declaration, Code::InvalidConst, message);
    }
}

#[test]
fn false_guard_drops_payload_bindings_before_the_next_arm() {
    parse_checked(&match_source(
        "const fn f(o: Option) -> u32 { match o { Option::Some(v) if v > 9 => v, Option::Some(v) if v > 5 => v + 1, Option::Some(v) => v + 2, Option::None => { let v = 3; v } } }\nconst assert f(Option::Some(10)) == 10 && f(Option::Some(6)) == 7 && f(Option::Some(1)) == 3 && f(Option::None) == 3\nconst A: u32 = match Option::Some(1) { Option::Some(v) if v > 9 => v, Option::Some(v) => v + 5, Option::None => 0 }\nconst assert A == 6",
    ))
    .unwrap();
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

#[test]
fn every_receiver_kind_evaluates_in_const_assert() {
    for assertion in [
        "(A + B).count_ones() == 1 && (A - B).abs_diff(7) == 5",
        "(-3 as i8).pow(3) == -27 && (-5 as i32).abs() == 5 && (-5 as i32).signum() == -1",
        "(1 as u64 << 63).ilog2() == 63 && 0x100000000.ilog2() == 32",
        "(if FLAG { [1, 2] } else { [3, 4] }).reverse() == [2, 1]",
        "(match A { 5 => (1, 2), _ => (3, 4) }).1 == 2 && ((1, 2)).0 == 1",
        "[1, 2, 3].reverse() == [3, 2, 1] && [1, 2, 3].sum() == 6 && [1, 2, 3].first() == 1",
        "[1, 2, 3][1] == 2 && [i * 2 for i in 0..4].sum() == 12 && [[1, 2], [3, 4]][1].sum() == 7",
        "[[1, 2], [3, 4]].reverse()[0] == [3, 4]",
        "b\"hello\".starts_with(b\"he\") && b\"abc\".reverse() == b\"cba\" && b\"abc\".len() == 3",
        "b\"abc\".first() == 97 && b\"abc\".reverse()[0] == 99 && b\"abc\"[0] == 97",
        "b\"abc\"[0].count_ones() == 3",
        "16.ilog2() == 4 && 255.count_ones() == 8 && 10.min(4) == 4 && 2.pow(10) == 1024",
        "Point { x: 3, y: 4 }.norm() == 25 && (Point { x: 3, y: 4 }).norm() == 25",
        "Point { x: 3, y: 4 }.x == 3 && (1, true).0 == 1 && (10, 20).1 == 20",
        "[1, 2, 3].reverse().first().ilog2() == 1 && (A + B).abs_diff(B).count_ones() == 2",
        "Point { x: 1, y: 2 }.translate(3, 4).x == 4 && Point { x: 1, y: 2 }.bump().x == 2",
        "[Point { x: 1, y: 2 }, Point { x: 3, y: 4 }][1].bump().x == 4",
    ] {
        accepted(&format!("const assert {assertion}"), "out += 1");
    }
}

#[test]
fn postfix_binds_tighter_than_prefix_operators_and_casts() {
    for assertion in [
        "255.count_ones() as u8 == 8",
        "-(16.ilog2() as i32) == -4",
        "-10.min(4) == -4",
        "~0.max(1) == 0xfffffffe",
        "!0.min(1) == 1",
        "2.pow(3) * 2 + 1 == 17",
        "(2 + 3).pow(2) == 25 && 2 + 3.pow(2) == 11",
    ] {
        accepted(&format!("const assert {assertion}"), "out += 1");
    }
    reject_postfix(
        "const K = -16.ilog2()",
        "out += 1",
        Code::InvalidConst,
        "negation requires a signed scalar or word",
    );
}

#[test]
fn top_level_const_values_keep_literals_and_read_postfix_chains() {
    accepted(
        "const X: u32 = [1, 2, 3].sum()\nconst R: [u32; 3] = [1, 2, 3].reverse()\nconst T: u32 = (1, 2).0\nconst N: u32 = Point { x: 3, y: 4 }.norm()\nconst ARR: [u32; 3] = [1, 2, 3]\nconst P: Point = Point { x: 1, y: 2 }\nconst Q: Point = Point { x: 1, y: 2 }.bump()\nconst PAIR: (u32, bool) = [(1, true), (2, false)][1]\nconst ROW: [u32; 2] = [[1, 2], [3, 4]].reverse()[0]\nconst U = 16.ilog2()\nconst NEST: [[u32; 2]; 2] = [[1, 2].reverse(), [3, 4]]\nconst REC: Point = Point { x: [1, 2].sum(), y: (4, 5).1 }\nconst TUP: (u32, u32) = ([1, 2].first(), 2.pow(2))\nconst assert X == 6 && R == [3, 2, 1] && T == 1 && N == 25 && U == 4\nconst assert ARR == [1, 2, 3] && P.x == 1 && Q.x == 2 && PAIR.0 == 2 && ROW == [3, 4]\nconst assert NEST == [[2, 1], [3, 4]] && REC.x == 3 && REC.y == 5 && TUP.1 == 4",
        "out += X + R[0] + T + N + Q.x + U",
    );
    accepted(
        "const LEN: [u32; 2.pow(3)] = [7; 8]\nconst HALF: [u32; (1 + 3).ilog2()] = [1, 2]\nconst fn zeros<const N: u32>() -> [u32; N] { [0; N] }\nconst Z = zeros::<4.min(2)>()\nconst assert len(LEN) == 8 && len(HALF) == 2 && len(Z) == 2",
        "out += LEN[2.pow(2)] + HALF[1]",
    );
}

#[test]
fn const_fn_bodies_accept_postfix_receivers_in_every_statement() {
    accepted(
        "const fn f(a: u32, flag: bool) -> u32 {\n  let s = [a, 2, 3].sum()\n  let mut t = (a + 1).count_ones()\n  if (a, flag).1 { t += 16.ilog2() }\n  for v in [1, 2].reverse() { t += v }\n  for v in [1, 2].rev() { t += v }\n  for v in [1, 2, 3, 4].step_by(2) { t += v }\n  for i in 0..2 { t += i }\n  for i in 0..=2 { t += i }\n  while t < [8, 8, 8].sum() { t += 1 }\n  assert b\"abc\".len() == 3\n  if t == 0 { return (0, 1).0 }\n  match (a, 1).0 { 0 => 0, _ => s + t + [i for i in 0..=3].sum() }\n}\nconst fn tail(a: u32) -> [u32; 1] {\n  let pair = [a, 6]\n  [pair[1]]\n}\nconst fn chained(a: u32) -> u32 {\n  [a, 6]\n    .reverse()\n    .first()\n}\nconst assert f(1, true) == 6 + 24 + 6 && tail(5) == [6] && chained(1) == 6",
        "out += f(1, true)",
    );
}

#[test]
fn runtime_operands_fold_constant_receivers_and_reject_variables() {
    for body in [
        "out += [1, 2, 3].sum()",
        "out += 16.ilog2()",
        "out += (10 + 6).ilog2()",
        "out += b\"abc\".len() + b\"abc\".reverse()[0]",
        "out += Point { x: 3, y: 4 }.norm() + (1, 2).1 + [1, 2, 3][2]",
        "local t: u32 = [1, 2, 3].sum() {\n    out += t\n  } delocal t = (2, 6).1",
        "match (3 + 4).min(9) {\n    7 => { out += 1 },\n    _ => { out += 2 }\n  }",
        "for i in 0..10 { out += 1 }\n  for i in 0..=10 { out += 1 }",
    ] {
        accepted("", body);
    }
    for (body, message) in [
        ("out += (out + 1).count_ones()", "is not constant"),
        ("out += (out, 1).0", "is not constant"),
        ("out += [out, 1].sum()", "is not constant"),
        ("out += [1, 2][5]", "index out of bounds"),
        (
            "out += b\"\".first()",
            "cannot take .first() of an empty byte string",
        ),
        ("out += (1 + 2).nope()", "unknown built-in const method"),
        (
            "out += (if FLAG { 3 } else { 4 }).pow(2)",
            "require a compile-time context",
        ),
    ] {
        reject_postfix("", body, Code::InvalidConst, message);
    }
}

#[test]
fn invalid_constant_receivers_are_rejected() {
    for (declaration, message) in [
        ("const K = [1, 2][5]", "index out of bounds"),
        (
            "const K = b\"\".first()",
            "cannot take .first() of an empty byte string",
        ),
        ("const K = 0.ilog2()", "`.ilog2()` of zero is undefined"),
        ("const K = (1, 2).7", "unknown constant field `7`"),
        (
            "const K = 5.x",
            "field selection requires a constant record or tuple",
        ),
        (
            "const K = Point { x: 1, y: 2 }.first()",
            "unknown const receiver method `Point::first`",
        ),
        ("const K = [1, 2].sum(1)", "expects 0 argument(s), found 1"),
    ] {
        reject_postfix(declaration, "out += 1", Code::InvalidConst, message);
    }
    reject_postfix(
        "const K = [1, 2]\n[0]",
        "out += 1",
        Code::Syntax,
        "found `[`",
    );
    reject_postfix(
        "const K = (1, 2).01",
        "out += 1",
        Code::UnknownField,
        "canonical decimal",
    );
}

#[test]
fn edition_2026_has_no_postfix_receivers() {
    parse_checked("x\nprocedure main\n  x += 16\n").unwrap();
    for body in ["x += 16.ilog2()", "x += (1 + 2).count_ones()"] {
        let errors = parse_checked(&format!("x\nprocedure main\n  {body}\n")).expect_err(body);
        assert!(errors.iter().any(|e| e.code == Code::Syntax), "{errors:?}");
    }
}
