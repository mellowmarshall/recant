#![doc = "Edition 2027 const built-ins v9: T::BYTES, overflowing and carry/borrow methods, and multi-index and tuple-index method receivers through the source compiler."]
use recant_ast::diag::Code;
use recant_syntax::parse_checked;

const TYPES: &str = "edition \"2027\"\nstruct Holder { items: [[i8; 2]; 2], pair: ([u8; 2], u32) }\nstruct Cell { v: u32 }\nconst GRID: [[u8; 2]; 2] = [[1, 2], [3, 4]]\nconst PAIR: ([u8; 3], u32) = ([1, 2, 3], 7)\nconst ROWS: [([u8; 2], u32); 2] = [([1, 2], 3), ([4, 5], 6)]\nconst HELD: Holder = Holder { items: [[1, -2], [3, 4]], pair: ([5, 6], 7) }\n";
const TAIL: &str = "cells: [Cell; 2]\ngrid: [[u32; 2]; 2]\nduo: (Cell, u32)\nout: u32\nimpl Cell {\n  fn bump(&mut self) { self.v += 1 }\n}\n";

fn source(declarations: &str, body: &str) -> String {
    format!("{TYPES}{declarations}\n{TAIL}fn main() {{\n  {body}\n}}\n")
}

fn accepted(declarations: &str, body: &str) {
    parse_checked(&source(declarations, body))
        .unwrap_or_else(|e| panic!("{declarations}\n{body}\n{e:?}"));
}

fn holds(assertion: &str) {
    accepted(&format!("const assert {assertion}"), "out += 1");
}

fn rejected(declarations: &str, body: &str, code: Code, message: &str) {
    let errors = parse_checked(&source(declarations, body)).expect_err(declarations);
    assert!(
        errors
            .iter()
            .any(|e| e.code == code && e.message.contains(message)),
        "{declarations}\n{body}\n{errors:?}"
    );
}

fn invalid(expression: &str, message: &str) {
    let declaration = format!(
        "const fn probe(a: u8, s: i8, w: u64, flag: bool) -> u32 {{\n  let value = {expression}\n  1\n}}"
    );
    rejected(&declaration, "out += 1", Code::InvalidConst, message);
}

macro_rules! literal {
    ($t:ty, $value:expr) => {{
        let value: $t = $value;
        if value == <$t>::MIN && <$t>::MIN != 0 {
            format!("{}::MIN", stringify!($t))
        } else if value == <$t>::MAX {
            format!("{}::MAX", stringify!($t))
        } else {
            format!("({value} as {})", stringify!($t))
        }
    }};
}

macro_rules! overflowing {
    ($($t:ty),*) => {{
        let mut cases = Vec::new();
        $(
            let edges: [$t; 6] = [<$t>::MIN, <$t>::MIN + 1, 0, 1, <$t>::MAX - 1, <$t>::MAX];
            let mut terms = Vec::new();
            for a in edges {
                let (value, flag) = a.overflowing_neg();
                terms.push(format!(
                    "{}.overflowing_neg() == ({}, {flag})",
                    literal!($t, a),
                    literal!($t, value)
                ));
                for b in edges {
                    for (name, (value, flag)) in [
                        ("overflowing_add", a.overflowing_add(b)),
                        ("overflowing_sub", a.overflowing_sub(b)),
                        ("overflowing_mul", a.overflowing_mul(b)),
                    ] {
                        terms.push(format!(
                            "{}.{name}({}) == ({}, {flag})",
                            literal!($t, a),
                            literal!($t, b),
                            literal!($t, value)
                        ));
                    }
                }
            }
            cases.push((stringify!($t), terms));
        )*
        cases
    }};
}

macro_rules! carrying {
    ($($t:ty),*) => {{
        let mut cases = Vec::new();
        $(
            let edges: [$t; 4] = [0, 1, <$t>::MAX - 1, <$t>::MAX];
            let mut terms = Vec::new();
            for a in edges {
                for b in edges {
                    for flag in [false, true] {
                        let (sum, carry) = a.overflowing_add(b);
                        let (sum, again) = sum.overflowing_add(<$t>::from(flag));
                        terms.push(format!(
                            "{}.carrying_add({}, {flag}) == ({}, {})",
                            literal!($t, a),
                            literal!($t, b),
                            literal!($t, sum),
                            carry || again
                        ));
                        let (diff, borrow) = a.overflowing_sub(b);
                        let (diff, again) = diff.overflowing_sub(<$t>::from(flag));
                        terms.push(format!(
                            "{}.borrowing_sub({}, {flag}) == ({}, {})",
                            literal!($t, a),
                            literal!($t, b),
                            literal!($t, diff),
                            borrow || again
                        ));
                    }
                }
            }
            cases.push((stringify!($t), terms));
        )*
        cases
    }};
}

fn all_hold(cases: Vec<(&str, Vec<String>)>) {
    for (ty, terms) in cases {
        let declarations: String = terms
            .chunks(16)
            .map(|chunk| format!("const assert {}\n", chunk.join(" && ")))
            .collect();
        parse_checked(&source(&declarations, "out += 1"))
            .unwrap_or_else(|e| panic!("{ty}: {e:?}\n{declarations}"));
    }
}

#[test]
fn overflowing_methods_match_rust_on_every_integer_type() {
    all_hold(overflowing!(u8, u16, u32, u64, i8, i16, i32, i64));
    for assertion in [
        "i8::MIN.overflowing_neg() == (i8::MIN, true) && (5 as i8).overflowing_neg() == (-5, false)",
        "(0 as u8).overflowing_neg() == (0, false) && (1 as u8).overflowing_neg() == (255, true)",
        "i64::MIN.overflowing_sub(1) == (i64::MAX, true) && i64::MIN.overflowing_mul(-1) == (i64::MIN, true)",
        "u64::MAX.overflowing_mul(u64::MAX) == (1, true) && u64::MAX.overflowing_add(1) == (0, true)",
        "(250 as u8).overflowing_add(10) == (4, true) && (250 as u8).overflowing_add(5) == (255, false)",
        "(100 as i8).overflowing_add(100) == (-56, true) && (-100 as i8).overflowing_sub(100) == (56, true)",
        "i32::MIN.overflowing_mul(-1) == (i32::MIN, true) && (7 as i16).overflowing_mul(-3) == (-21, false)",
    ] {
        holds(assertion);
    }
}

#[test]
fn carry_and_borrow_methods_match_rust_on_every_unsigned_type() {
    all_hold(carrying!(u8, u16, u32, u64));
    for assertion in [
        "u64::MAX.carrying_add(u64::MAX, true) == (u64::MAX, true)",
        "(0 as u8).borrowing_sub(0, true) == (255, true) && (0 as u8).borrowing_sub(1, false) == (255, true)",
        "(0 as u64).borrowing_sub(u64::MAX, true) == (0, true) && (9 as u16).borrowing_sub(4, true) == (4, false)",
        "(255 as u8).carrying_add(0, true) == (0, true) && (254 as u8).carrying_add(0, true) == (255, false)",
    ] {
        holds(assertion);
    }
    accepted(
        "const fn add128(a: (u64, u64), b: (u64, u64)) -> (u64, u64) {\n  let (low, carry) = a.0.carrying_add(b.0, false)\n  let (high, lost) = a.1.carrying_add(b.1, carry)\n  let total = (low, high)\n  assert !lost\n  total\n}\nconst fn sub128(a: (u64, u64), b: (u64, u64)) -> (u64, u64) {\n  let low = a.0.borrowing_sub(b.0, false)\n  (low.0, a.1.borrowing_sub(b.1, low.1).0)\n}\nconst SUM: (u64, u64) = add128((u64::MAX, 1), (1, 2))\nconst assert SUM == (0, 4) && sub128(SUM, (1, 2)) == (u64::MAX, 1)",
        "out += 1",
    );
}

#[test]
fn untyped_integers_calculate_as_a_word() {
    for assertion in [
        "5.overflowing_add(6) == (11, false) && 0xffffffff.overflowing_add(1) == (0, true)",
        "0.overflowing_sub(1) == (0xffffffff, true) && 65536.overflowing_mul(65536) == (0, true)",
        "0.overflowing_neg() == (0, false) && 1.overflowing_neg() == (0xffffffff, true)",
        "3.carrying_add(4, true) == (8, false) && 0xffffffff.carrying_add(0, true) == (0, true)",
        "0.borrowing_sub(0, true) == (0xffffffff, true) && 9.borrowing_sub(4, false) == (5, false)",
        "5.overflowing_add(250 as u8) == (255, false) && 6.overflowing_add(250 as u8) == (0, true)",
        "5.overflowing_add(6).0.count_ones() == 3 && !5.overflowing_add(6).1",
    ] {
        holds(assertion);
    }
    for (declaration, method) in [
        (
            "const K = 0x100000000.overflowing_add(1)",
            "overflowing_add",
        ),
        (
            "const K = 1.overflowing_mul(0x100000000)",
            "overflowing_mul",
        ),
        ("const K = (-1).overflowing_sub(1)", "overflowing_sub"),
        ("const K = (-1).overflowing_neg()", "overflowing_neg"),
        ("const K = 0x100000000.overflowing_neg()", "overflowing_neg"),
        (
            "const K = 0x100000000.carrying_add(1, true)",
            "carrying_add",
        ),
        (
            "const K = 1.borrowing_sub(0x100000000, false)",
            "borrowing_sub",
        ),
    ] {
        let message = format!("`.{method}()` needs a typed integer receiver");
        rejected(declaration, "out += 1", Code::InvalidConst, &message);
    }
}

#[test]
fn bad_receivers_and_arguments_are_invalid_constants() {
    for method in ["overflowing_add", "overflowing_sub", "overflowing_mul"] {
        invalid(&format!("flag.{method}(a)"), "not bool");
        invalid(&format!("a.{method}(flag)"), "not bool");
        invalid(&format!("a.{method}(s)"), "type");
        invalid(&format!("a.{method}()"), "expects 1 argument(s), found 0");
        invalid(
            &format!("a.{method}(a, a)"),
            "expects 1 argument(s), found 2",
        );
        invalid(&format!("a.{method}::<1>(a)"), "takes no const arguments");
        invalid(&format!("[a, a].{method}(a)"), "integer scalar receiver");
        invalid(
            &format!("(a, flag).{method}(a)"),
            "unknown const receiver method",
        );
    }
    invalid("flag.overflowing_neg()", "not bool");
    invalid("a.overflowing_neg(a)", "expects 0 argument(s), found 1");
    invalid("a.overflowing_neg::<1>()", "takes no const arguments");
    invalid("[a].overflowing_neg()", "integer scalar receiver");
    for (method, flag) in [("carrying_add", "carry"), ("borrowing_sub", "borrow")] {
        let unsigned = format!("`.{method}()` requires an unsigned u8, u16, u32, or u64 receiver");
        let boolean = format!("`.{method}(rhs, {flag})` requires a bool {flag}");
        invalid(&format!("s.{method}(s, flag)"), &unsigned);
        invalid(&format!("(1 as i64).{method}(2, true)"), &unsigned);
        invalid(&format!("3.{method}(s, flag)"), &unsigned);
        invalid(&format!("flag.{method}(a, flag)"), "not bool");
        invalid(&format!("a.{method}(flag, flag)"), "not bool");
        invalid(&format!("a.{method}(a, a)"), &boolean);
        invalid(&format!("a.{method}(a, 1)"), &boolean);
        invalid(&format!("a.{method}(a, [flag])"), &boolean);
        invalid(&format!("a.{method}(w, flag)"), "type");
        invalid(&format!("a.{method}(a)"), "expects 2 argument(s), found 1");
        invalid(
            &format!("a.{method}(a, flag, flag)"),
            "expects 2 argument(s), found 3",
        );
        invalid(
            &format!("a.{method}::<1>(a, flag)"),
            "takes no const arguments",
        );
        invalid(&format!("[a].{method}(a, flag)"), "integer scalar receiver");
        let declaration = format!("const K = (1 as u8).{method}(1, 1)");
        rejected(&declaration, "out += 1", Code::InvalidConst, &boolean);
        let declaration = format!("const K = (1 as i16).{method}(1, true)");
        rejected(&declaration, "out += 1", Code::InvalidConst, &unsigned);
    }
    rejected(
        "const K = (1 as u8).overflowing_add(1 as u16)",
        "out += 1",
        Code::InvalidConst,
        "type mismatch",
    );
    rejected(
        "const K = (1 as u8).overflowing_add(256)",
        "out += 1",
        Code::InvalidConst,
        "outside the scalar type range",
    );
}

#[test]
fn pair_results_compose_in_const_fn_bodies() {
    accepted(
        "const fn sum(a: u8, b: u8) -> (u8, bool) { a.overflowing_add(b) }\nconst fn parts(a: u8, b: u8) -> u32 {\n  let (value, flag) = a.overflowing_add(b)\n  let pair = a.overflowing_sub(b)\n  let mut total = value as u32\n  if flag { total += 1000 }\n  if pair.1 { total += 2000 }\n  total + pair.0 as u32 + a.overflowing_add(b).0.count_ones() + (if a.carrying_add(b, true).1 { 10000 } else { 0 })\n}\nconst fn loose(n: u32) -> u32 {\n  let pair = 5.overflowing_add(6)\n  let (low, high) = 7.overflowing_mul(3)\n  let wide = n.overflowing_add(pair.0)\n  if high || pair.1 || wide.1 { 0 } else { low + pair.0 + wide.0 }\n}\nconst fn each<const N: u32>(items: [u8; N], rhs: u8) -> u32 {\n  let mut carries = 0\n  for item in items {\n    let (_, flag) = item.overflowing_add(rhs)\n    if flag { carries += 1 }\n    if items[0].overflowing_mul(item).1 { carries += 10 }\n  }\n  carries\n}\nconst fn negated(s: i16) -> (i16, bool) {\n  let result: (i16, bool) = s.overflowing_neg()\n  result\n}\nconst assert sum(200, 100) == (44, true) && sum(1, 2) == (3, false) && sum(200, 100).0.count_ones() == 3\nconst assert parts(200, 100) == 44 + 1000 + 100 + 3 + 10000 && parts(1, 2) == 3 + 2000 + 255 + 2\nconst assert loose(4) == 21 + 11 + 15 && each([200, 100, 1], 100) == 1 + 10 + 10\nconst assert negated(i16::MIN) == (i16::MIN, true) && negated(3).0 == -3\nconst FLAG: bool = (1 as u8).borrowing_sub(2, false).1\nconst LOW: u8 = (1 as u8).borrowing_sub(2, false).0\nconst BOTH: (u8, bool) = (1 as u8).borrowing_sub(2, false)\nconst assert FLAG && LOW == 255 && BOTH == (255, true) && BOTH.0.count_ones() == 8",
        "out += LOW.count_ones()",
    );
    for (declaration, message) in [
        ("const fn bad(a: u8) -> u8 { a.overflowing_add(a) }", ""),
        (
            "const fn bad(a: u8) -> (u16, bool) { a.overflowing_add(a) }",
            "",
        ),
        (
            "const fn bad(a: u8) -> u32 { a.overflowing_add(a).1.count_ones() }",
            "not bool",
        ),
        (
            "const fn bad(a: u8) -> u32 { a.overflowing_add(a).count_ones() }",
            "unknown const receiver method",
        ),
        ("const fn bad(a: u8) -> u8 { a.overflowing_add(a).2 }", ""),
    ] {
        let errors = parse_checked(&source(declaration, "out += 1")).expect_err(declaration);
        assert!(
            errors.iter().any(|e| e.message.contains(message)),
            "{declaration}: {errors:?}"
        );
    }
}

#[test]
fn byte_widths_are_u32_constants_of_every_integer_type() {
    for (ty, bytes) in [
        ("u8", 1),
        ("i8", 1),
        ("u16", 2),
        ("i16", 2),
        ("u32", 4),
        ("i32", 4),
        ("u64", 8),
        ("i64", 8),
    ] {
        accepted(
            &format!(
                "const N: u32 = {ty}::BYTES\nconst fn width() -> u32 {{\n  let n: u32 = {ty}::BYTES\n  n * 8\n}}\nconst fn class(n: u32) -> u32 {{\n  match n {{\n    {ty}::BYTES => 1,\n    0..{ty}::BYTES => 0,\n    u16::BITS..=u64::BITS => 2,\n    _ => 3,\n  }}\n}}\nconst assert N == {bytes} && {ty}::BYTES * 8 == {ty}::BITS && width() == {ty}::BITS\nconst assert {ty}::BYTES.count_ones() == 1 && {ty}::BYTES.trailing_zeros() == {bytes}.ilog2()\nconst assert class({bytes}) == 1 && class(0) == 0 && class(16) == 2 && class(64) == 2 && class(65) == 3 && class(9) == 3\nconst assert {ty}::BYTES.overflowing_sub(9) == ({bytes} - 9, true)\nbuffer: [u8; {ty}::BYTES]"
            ),
            &format!("out += {ty}::BYTES + {ty}::BYTES.count_ones()"),
        );
        rejected(
            &format!("const fn wide() -> u64 {{\n  let n: u64 = {ty}::BYTES\n  n\n}}"),
            "out += 1",
            Code::InvalidConst,
            "type",
        );
    }
    for declaration in [
        "const K = bool::BYTES",
        "const K = bool::BYTES.count_ones()",
        "const K = u8::BYTE",
        "const fn k() -> u32 { bool::BYTES }",
        "const fn k(n: u32) -> u32 { match n { bool::BYTES => 1, _ => 0 } }",
    ] {
        rejected(
            declaration,
            "out += 1",
            Code::InvalidConst,
            "expected MIN, MAX, BITS, or BYTES",
        );
    }
}

#[test]
fn indexed_and_tuple_indexed_receivers_take_methods() {
    for assertion in [
        "GRID[0][1].count_ones() == 1 && GRID[1][0].min(9) == 3 && GRID[1].first() == 3",
        "PAIR.0.len() == 3 && PAIR.1.count_ones() == 3 && PAIR.0.reverse().first() == 3",
        "ROWS[0].0.len() == 2 && ROWS[1].1.ilog2() == 2 && ROWS[1].0[1].count_ones() == 2",
        "ROWS[1].0.reverse()[1].count_ones() == 1 && ROWS[0].0.sum() == 3",
        "HELD.items[0].len() == 2 && HELD.items[0][1].abs() == 2 && HELD.items[1][0].signum() == 1",
        "HELD.pair.0.len() == 2 && HELD.pair.0[1].count_ones() == 2 && HELD.pair.1.count_ones() == 3",
        "GRID[0][1].overflowing_add(255) == (1, true) && PAIR.0[2].carrying_add(252, true).0 == 0",
        "GRID[1 - 1][3 - 2].count_ones() + GRID[GRID[0][0].count_ones()][0].count_ones() == 3",
        "len(GRID[0]) == 2 && len(PAIR.0.reverse()) == 3 && -(GRID[0][1].count_ones() as i32) == -1",
        "match 1 { GRID[0][1].count_ones() => true, _ => false }",
        "match 3 { PAIR.0.len()..=ROWS[1].1.leading_zeros() => true, _ => false }",
    ] {
        holds(assertion);
    }
    accepted(
        "const A: u32 = GRID[0][1].count_ones()\nconst B: u32 = PAIR.0.len() + ROWS[0].0.len()\nconst C: [u32; PAIR.0.len()] = [GRID[1][1].count_ones(); 3]\nconst fn probe<const N: u32>(grid: [[u8; N]; N], pair: ([u8; N], u32), held: Holder) -> u32 {\n  let cell = grid[0][1].count_ones()\n  let size = pair.0.len()\n  let mut total = cell + size + pair.1.count_ones() + held.items[0][1].abs() as u32\n  for i in 0..pair.0.len() {\n    total += grid[i][i].leading_zeros()\n  }\n  let rows = [(grid[0], 1), (grid[1], 2)]\n  total + rows[1].0[0].count_ones() + rows[0].0.len()\n}\nconst assert A == 1 && B == 5 && C == [1, 1, 1]\nconst assert probe(GRID, ([1, 2], 7), HELD) == 1 + 2 + 3 + 2 + 7 + 5 + 2 + 2\nbuffer: [u8; ROWS[1].0.len()]",
        "out += GRID[0][1].count_ones() + PAIR.0.len()\n  for i in 0..ROWS[0].0.len() { out += i }\n  with { let t = HELD.items[1][1].count_ones() } do { out += t }",
    );
}

#[test]
fn a_bracket_on_a_later_line_is_no_index_suffix() {
    accepted(
        "const fn rows(grid: [[u8; 2]; 2], pair: ([u8; 2], u32)) -> u32 {\n  let cell = grid[1][0].count_ones()\n  [7, 2][0].count_ones() + cell + pair.0.len()\n}\nconst fn tail(pair: ([u8; 2], u32)) -> [u32; 1] {\n  let size = pair.0.len()\n  [size]\n}\nconst assert rows(GRID, ([1, 2], 3)) == 3 + 2 + 2 && tail(([1, 2], 3)) == [2]",
        "out += 1",
    );
    let errors = parse_checked(&source(
        "const fn head(grid: [[u8; 2]; 2]) -> u32 {\n  let ones = grid[0][1].count_ones()\n  [1]\n}",
        "out += 1",
    ))
    .unwrap_err();
    assert!(errors.iter().all(|e| e.code != Code::Syntax), "{errors:?}");
}

#[test]
fn a_very_long_receiver_chain_is_refused_without_a_crash() {
    let chain = format!("const K = GRID{}.count_ones()", "[0]".repeat(1200));
    let errors = parse_checked(&source(&chain, "out += 1")).unwrap_err();
    assert!(!errors.is_empty());
    let fields = format!("const K = PAIR{}.count_ones()", ".0".repeat(1200));
    let errors = parse_checked(&source(&fields, "out += 1")).unwrap_err();
    assert!(!errors.is_empty());
}

#[test]
fn reversible_calls_keep_their_method_targets() {
    accepted("", "cant cells[0].bump()\n  recant cells[1].bump()");
    for call in [
        "cant grid[0][1].bump()",
        "recant grid[0][1].bump()",
        "cant duo.0.bump()",
        "recant duo.0.bump()",
        "cant cells[0].0.bump()",
    ] {
        rejected("", call, Code::Syntax, "expected");
    }
    for (body, message) in [
        ("out += cells[0].v.count_ones()", "not constant"),
        ("out += grid[0][1].count_ones()", "not constant"),
        ("out += duo.1.count_ones()", "not constant"),
    ] {
        rejected("", body, Code::InvalidConst, message);
    }
}

#[test]
fn imported_constants_are_indexed_receivers() {
    let source = "edition \"2027\"\nimport \"lib.rc\" as lib\nconst A: u32 = lib::GRID[0][1].count_ones() + lib::PAIR.0.len() + lib::PAIR.1.count_ones()\nconst assert A == 7 && lib::cell() == 4 && lib::GRID[1][0].overflowing_add(253) == (0, true)\nfn main() {}";
    let read = |path: &std::path::Path| -> std::io::Result<String> {
        if path.file_name().is_some_and(|n| n == "lib.rc") {
            Ok("edition \"2027\"\nconst GRID: [[u8; 2]; 2] = [[1, 2], [3, 4]]\nconst PAIR: ([u8; 3], u32) = ([1, 2, 3], 7)\nconst fn cell() -> u32 { GRID[0][1].count_ones() + PAIR.0.len() }".into())
        } else {
            Err(std::io::ErrorKind::NotFound.into())
        }
    };
    recant_syntax::contracts::parse_file_with(std::path::Path::new("main.rc"), source, &read)
        .unwrap();
}
