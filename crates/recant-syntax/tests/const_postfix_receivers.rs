#![doc = "Postfix suffixes on literal and parenthesized constant receivers through the source compiler."]
use recant_ast::diag::Code;
use recant_syntax::parse_checked;

const TYPES: &str = "edition \"2027\"\nstruct Point { x: u32, y: u32 }\nconst A: u32 = 5\nconst B: u32 = 3\nconst FLAG: bool = true\n";
const IMPL: &str = "impl Point {\n  const fn norm(self) -> u32 { self.x * self.x + self.y * self.y }\n  const fn translate(self, dx: u32, dy: u32) -> Point { Point { x: self.x + dx, y: self.y + dy } }\n  const fn bump(mut self) -> Point {\n    self.x += 1\n    self\n  }\n}\n";

fn source(declaration: &str, body: &str) -> String {
    format!("{TYPES}{declaration}\nout: u32\n{IMPL}fn main() {{\n  {body}\n}}\n")
}

fn accepted(declaration: &str, body: &str) {
    parse_checked(&source(declaration, body))
        .unwrap_or_else(|e| panic!("{declaration}\n{body}\n{e:?}"));
}

fn rejected(declaration: &str, body: &str, code: Code, message: &str) {
    let errors = parse_checked(&source(declaration, body)).expect_err(declaration);
    assert!(
        errors
            .iter()
            .any(|e| e.code == code && e.message.contains(message)),
        "{declaration}\n{body}\n{errors:?}"
    );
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
    rejected(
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
        rejected("", body, Code::InvalidConst, message);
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
        rejected(declaration, "out += 1", Code::InvalidConst, message);
    }
    rejected(
        "const K = [1, 2]\n[0]",
        "out += 1",
        Code::Syntax,
        "found `[`",
    );
    rejected(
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
