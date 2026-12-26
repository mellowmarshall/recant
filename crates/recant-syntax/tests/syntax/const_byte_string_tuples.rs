#![doc = "Edition 2027 byte strings in constant tuples and declared `[u8; N]` aggregates (v12)."]

use crate::check_harness::{check_decls, ed2027_with, reject_const, reject_msg};
use recant_ast::diag::Code;
use recant_syntax::parse_checked;

const TYPES: &str = "edition \"2027\"\n";

const BYTES: &str = "struct Hdr { magic: [u8; 4], ver: u8 }\nconst P: ([u8; 2], u32) = (b\"hi\", 1)\nconst G: [[u8; 2]; 2] = [b\"ab\", b\"cd\"]\nconst H: Hdr = Hdr { magic: b\"RECA\", ver: 1 }\nconst B: [u8; 2] = b\"hi\"\nconst N: ([[u8; 2]; 2], (u8, [u8; 1])) = ([b\"ab\", b\"cd\"], (7, b\"x\"))\nconst HS: [Hdr; 2] = [Hdr { magic: b\"RECA\", ver: 1 }, Hdr { magic: b\"NT00\", ver: 2 }]\nconst fn split_pair() -> ([u8; 2], [u8; 2]) { b\"abcd\".split_at::<2>() }\nconst fn split_head() -> (u8, [u8; 2]) { b\"abc\".split_first() }\nconst fn split_tail() -> ([u8; 2], u8) { b\"abc\".split_last() }\nconst fn tag(p: ([u8; 2], u32)) -> u8 { p.0[0] }\nconst fn word(w: [u8; 2]) -> u32 { w[0] as u32 + w[1] as u32 }\nconst fn magic(h: Hdr) -> [u8; 4] { h.magic }\nconst fn rows(g: [[u8; 2]; 2]) -> u8 { g[1][0] }\nconst fn made(n: u32) -> ([u8; 2], u32) { (b\"hi\", n) }\nconst fn grid() -> [[u8; 2]; 2] { [b\"ab\", b\"cd\"] }\nconst fn header(v: u8) -> Hdr { Hdr { magic: b\"RECA\", ver: v } }\n";

fn source(declarations: &str) -> String {
    ed2027_with(TYPES, declarations, "out += 1")
}

fn accepted(declarations: &str) {
    check_decls(TYPES, declarations);
}

fn holds(assertion: &str) {
    accepted(&format!("const assert {assertion}"));
    accepted(&format!(
        "const fn probe(n: u32) -> bool {{\n  {assertion}\n}}\nconst assert probe(1)"
    ));
}

fn holds_with(prelude: &str, assertion: &str) {
    accepted(&format!("{prelude}\nconst assert {assertion}"));
    accepted(&format!(
        "{prelude}\nconst fn probe(n: u32) -> bool {{\n  {assertion}\n}}\nconst assert probe(1)"
    ));
}

fn rejected_with(text: &str, code: Code, message: &str) {
    reject_msg(text, code, message);
}

fn rejected(declarations: &str, message: &str) {
    reject_const(TYPES, declarations, message);
}

fn invalid(expression: &str, message: &str) {
    rejected(&format!("const K = {expression}"), message);
    rejected(
        &format!("const fn probe(n: u32) -> u32 {{\n  let value = {expression}\n  1\n}}"),
        message,
    );
}

#[test]
fn byte_string_tuples_compare_structurally() {
    for assertion in [
        "b\"abc\".split_first() == ('a', b\"bc\")",
        "b\"abc\".split_last() == (b\"ab\", 'c')",
        "b\"x\".split_first() == ('x', b\"\")",
        "b\"x\".split_last() == (b\"\", 'x')",
        "b\"ab\".split_at::<1>() == (b\"a\", b\"b\")",
        "b\"ab\".split_at::<0>() == (b\"\", b\"ab\")",
        "b\"ab\".split_at::<2>() == (b\"ab\", b\"\")",
        "(b\"hi\", 1) == (b\"hi\", 1)",
        "(b\"hi\", 1) != (b\"ho\", 1)",
        "(b\"hi\", 1) != (b\"hi\", 2)",
        "(b\"hi\", 1) != (b\"hi!\", 1)",
        "(b\"hi\", b\"lo\") != (b\"hi\", b\"x\")",
        "(b\"hi\", b\"lo\") == (b\"hi\", b\"lo\")",
        "!((b\"hi\", 1) == (b\"ho\", 1)) && !((b\"hi\", 1) != (b\"hi\", 1))",
        "((b\"a\", b\"b\"), 2) == ((b\"a\", b\"b\"), 2)",
        "((b\"a\", b\"b\"), 2) != ((b\"a\", b\"c\"), 2)",
        "(b\"hi\", (b\"a\", 1)) == (b\"hi\", (b\"a\", 1))",
        "(b\"hi\", 42 as u32) == (b\"hi\", 42)",
        "(b\"hi\", 1) == (b\"hi\", 1 as u8) && ('a', b\"\") != ('b', b\"\")",
        "([1, 2], b\"x\") == ([1, 2], b\"x\") && ([1, 2], b\"x\") != ([1, 3], b\"x\")",
        "[(b\"hi\", 1)] == [(b\"hi\", 1)] && [(b\"hi\", 1)] != [(b\"hi\", 2)]",
        "(b\"hi\", n) == (b\"hi\", 1) && (b\"hi\", n) != (b\"ho\", n)",
        "((b\"a\", b\"b\"), n) == ((b\"a\", b\"b\"), 1)",
    ] {
        if assertion.contains(", n)") {
            accepted(&format!(
                "const fn probe(n: u32) -> bool {{\n  {assertion}\n}}\nconst assert probe(1)"
            ));
        } else {
            holds(assertion);
        }
    }
}

#[test]
fn byte_string_tuples_read_fields_bind_and_destructure() {
    for assertion in [
        "(b\"hi\", 1).0.len() == 2",
        "(b\"hi\", 1).0.is_ascii_lowercase()",
        "(b\"hi\", 1).0 == b\"hi\" && (b\"hi\", 1).1 == 1",
        "(b\"hi\", 1).0[0] == 'h' && (b\"hi\", 1).0.first() == 104",
        "((b\"a\", b\"bc\"), 2).0.1.len() == 2 && ((b\"a\", b\"bc\"), 2).0.1.reverse() == b\"cb\"",
        "(b\"Hi\", 1).0.to_ascii_uppercase() == b\"HI\"",
    ] {
        holds(assertion);
    }
    accepted(
        "const PAIR = (b\"hi\", 42 as u32)\nconst LIST = [(b\"hi\", 1), (b\"ho\", 2)]\nconst Q: u32 = PAIR.0[1] + PAIR.1\nconst assert PAIR.0 == b\"hi\" && PAIR.1 == 42 && Q == 147 && PAIR == (b\"hi\", 42) && PAIR != (b\"hi\", 2)\nconst assert LIST[1].0 == b\"ho\" && LIST[1].0[1] == 'o' && LIST[0].1 == 1",
    );
    accepted(
        "const fn bound(k: u32) -> u32 {\n  let p = (b\"hi\", 42 as u32)\n  let (a, b) = (b\"hi\", k)\n  let ((x, y), n) = ((b\"a\", b\"b\"), 2)\n  let (c, r) = b\"abc\".split_first()\n  assert p.0 == b\"hi\" && p.1 == 42\n  assert a == b\"hi\" && b == k && x == b\"a\" && y == b\"b\" && n == 2\n  assert (c, r) == ('a', b\"bc\") && p == (a, 42)\n  a.len() + x.len() + r.len()\n}\nconst assert bound(1) == 5",
    );
    accepted(
        "const fn updated(k: u32) -> bool {\n  let mut p = (b\"hi\", k)\n  p.0 = b\"xyz\"\n  p.1 += 1\n  let before = p == (b\"xyz\", k + 1) && p.0.len() == 3\n  p = (b\"ho\", 9)\n  while p.1 < 12 { p = (b\"zz\", p.1 + 1) }\n  if k == 1 { p.0 = b\"longer\" }\n  before && p == (b\"longer\", 12)\n}\nconst assert updated(1)",
    );
    accepted(
        "const fn chosen(k: u32) -> bool {\n  let q = if k == 1 { (b\"a\", 1) } else { (b\"bc\", 2) }\n  let w = match k { 1 => (b\"a\", 1), _ => (b\"bc\", 2) }\n  q == w && q.0.len() == w.1\n}\nconst assert chosen(1) && chosen(2)",
    );
    accepted(
        "const fn walked(k: u32) -> u32 {\n  let list = [(b\"a\", k), (b\"bc\", 2)]\n  let mut total = 0\n  for (text, weight) in list { total += text.len() + weight }\n  total + list[1].0.len() + list[1].0[1]\n}\nconst assert walked(1) == 6 + 2 + 99",
    );
}

#[test]
fn byte_string_tuples_reject_other_operators_and_mismatched_elements() {
    for op in [
        "<", "<=", ">", ">=", "+", "-", "*", "&", "|", "^", "&&", "||",
    ] {
        invalid(
            &format!("(b\"hi\", 1) {op} (b\"hi\", 1)"),
            "aggregate values support only `==` and `!=`",
        );
    }
    invalid(
        "(b\"hi\", 1).0 < b\"hi\"",
        "byte strings support only `==` and `!=`",
    );
    for expression in [
        "(b\"hi\", 1) == (1, 1)",
        "(b\"hi\", 1) == (b\"hi\", 1, 2)",
        "((b\"a\", b\"b\"), 2) == ((b\"a\", 1), 2)",
        "(b\"hi\", 1) == [(b\"hi\", 1)]",
    ] {
        invalid(expression, "constant structural type mismatch");
    }
    invalid("(1, 1) != (b\"hi\", 1)", "constant");
    invalid("(b\"hi\", 1) == (b\"hi\", b\"x\")", "constant");
    rejected("const K = (b\"hi\", 1) == b\"hi\"", "mismatch");
    rejected(
        "const fn probe(n: u32) -> bool { (b\"hi\", n) == b\"hi\" }",
        "a byte string compares only with a byte string",
    );
    invalid("(b\"hi\", 1) == 1", "");
    invalid("!(b\"hi\", 1)", "expected a constant scalar");
    invalid("-(b\"hi\", 1)", "expected a constant scalar");
    invalid("(b\"hi\", 1) as u32", "expected a constant scalar");
    invalid("(b\"hi\", 1).2", "unknown constant field");
    invalid("(b\"hi\", 1).0.count_ones()", "count_ones");
}

#[test]
fn byte_strings_keep_other_declared_types_rejected() {
    rejected(
        "const P: (u32, u32) = (b\"hi\", 1)",
        "expected a constant scalar",
    );
    rejected(
        "const fn stored(n: u32) -> bool {\n  let mut p = (b\"hi\", n)\n  p.0 = 5\n  true\n}",
        "constant structural type mismatch",
    );
    rejected(
        "const fn stored(n: u32) -> bool {\n  let mut p = (b\"hi\", n)\n  p.1 = b\"x\"\n  true\n}",
        "expected a constant scalar",
    );
    rejected(
        "struct S { t: u32 }\nconst X = S { t: b\"hi\" }",
        "expected a constant scalar",
    );
    rejected(
        "const P = [b\"hi\", b\"ho\"]",
        "an array literal requires an array type",
    );
    rejected_with(
        &source("const B: u32 = b\"hi\""),
        Code::TypeMismatch,
        "const initializer does not match its declared type",
    );
}

#[test]
fn byte_strings_initialize_declared_u8_arrays() {
    for assertion in [
        "P.0 == b\"hi\" && P.1 == 1 && P.0[0] == 'h' && P.0.len() == 2 && P.0[1] == 105",
        "P == (b\"hi\", 1) && (b\"hi\", 1) == P && P != (b\"ho\", 1) && P != (b\"hi\", 2)",
        "P == (['h' as u8, 'i' as u8], 1) && P.0 == [104, 105] && P.0 == [104 as u8, 105]",
        "G == [b\"ab\", b\"cd\"] && G[1] == b\"cd\" && G[0][1] == 'b' && G != [b\"ab\", b\"ce\"]",
        "G == [[97, 98], [99, 100]] && G.len() == 2 && G[1].len() == 2 && G.flatten() == b\"abcd\"",
        "H.magic == b\"RECA\" && b\"RECA\" == H.magic && H.magic != b\"RECB\" && H.ver == 1",
        "H == Hdr { magic: b\"RECA\", ver: 1 } && H != Hdr { magic: b\"RECB\", ver: 1 }",
        "B == b\"hi\" && B == [104, 105] && B.reverse() == b\"ih\" && B.first() == 104",
        "N.0 == G && N.1 == (7, b\"x\") && N.1.1[0] == 'x' && N.0[1] == b\"cd\"",
        "HS[1].magic == b\"NT00\" && HS[0] == H && HS[1].magic[3] == '0'",
        "split_pair() == (b\"ab\", b\"cd\") && split_pair().1 == b\"cd\" && split_pair().0[1] == 'b'",
        "split_head() == (97, b\"bc\") && split_head().1 == b\"bc\" && split_tail() == (b\"ab\", 'c')",
        "tag((b\"hi\", 1)) == 104 && tag(P) == 104 && tag(made(3)) == 'h'",
        "word(b\"hi\") == 209 && word(B) == 209 && word(P.0) == 209 && word(G[0]) == 195",
        "magic(H) == b\"RECA\" && magic(header(2)) == H.magic && header(1) == H",
        "rows(G) == 'c' && rows([b\"ab\", b\"cd\"]) == 99 && grid() == G && made(1) == P",
        "(b\"hi\", 1) == ([104 as u8, 105 as u8], 1) && ([104 as u8, 105 as u8], 1) == (b\"hi\", 1)",
        "(b\"hi\", 1) != ([1 as u8, 2 as u8], 1) && b\"hi\" != [104 as u8, 106 as u8]",
        "!(b\"hi\" != [104 as u8, 105 as u8]) && !(P.0 == b\"ho\")",
    ] {
        holds_with(BYTES, assertion);
    }
    accepted(&format!(
        "{BYTES}const fn bound(k: u32) -> u8 {{\n  let pair: ([u8; 2], u32) = (b\"hi\", k)\n  let g: [[u8; 2]; 2] = [b\"ab\", b\"cd\"]\n  let h: Hdr = Hdr {{ magic: b\"RECA\", ver: 1 }}\n  let w: [u8; 2] = b\"ok\"\n  let (text, n): ([u8; 2], u32) = (b\"hi\", k)\n  let list = [b\"hi\", b\"ho\"]\n  assert pair == (b\"hi\", k) && pair.0 == text && n == k && g == G && h == H\n  assert w == b\"ok\" && w[1] == 'k' && list[1] == b\"ho\" && list.len() == 2\n  pair.0[1] + g[1][0] - h.magic[0]\n}}\nconst assert bound(1) == 105 + 99 - 82"
    ));
    accepted(&format!(
        "{BYTES}const fn stored(k: u32) -> bool {{\n  let mut pair: ([u8; 2], u32) = (b\"hi\", k)\n  let mut g: [[u8; 2]; 2] = [b\"ab\", b\"cd\"]\n  let mut h = H\n  pair.0 = b\"ho\"\n  pair = (b\"yo\", k + 1)\n  g[0] = b\"zz\"\n  h.magic = b\"NT00\"\n  pair == (b\"yo\", 2) && g == [b\"zz\", b\"cd\"] && h.magic == b\"NT00\" && h.ver == 1\n}}\nconst assert stored(1)"
    ));
}

#[test]
fn byte_strings_reject_other_lengths_and_element_types() {
    for (declaration, message) in [
        (
            "const P: ([u8; 3], u32) = (b\"hi\", 1)",
            "constant array length mismatch",
        ),
        (
            "const P: ([u8; 1], u32) = (b\"hi\", 1)",
            "constant array length mismatch",
        ),
        (
            "const P: ([u8; 1], u32) = (b\"\", 1)",
            "constant array length mismatch",
        ),
        ("const B: [u8; 1] = b\"\"", "constant array length mismatch"),
        (
            "const B: [u8; 3] = b\"hi\"",
            "constant array length mismatch",
        ),
        (
            "const G: [[u8; 2]; 2] = [b\"ab\", b\"c\"]",
            "constant array length mismatch",
        ),
        (
            "const G: [[u8; 2]; 3] = [b\"ab\", b\"cd\"]",
            "constant array length mismatch",
        ),
        (
            "struct Hdr { magic: [u8; 4], ver: u8 }\nconst H: Hdr = Hdr { magic: b\"REC\", ver: 1 }",
            "constant array length mismatch",
        ),
        (
            "const fn made() -> ([u8; 3], u32) { (b\"hi\", 1) }\nconst K = made()",
            "constant array length mismatch",
        ),
        (
            "const fn tag(p: ([u8; 3], u32)) -> u8 { p.0[0] }\nconst K = tag((b\"hi\", 1))",
            "constant array length mismatch",
        ),
        (
            "const fn split() -> ([u8; 2], [u8; 2]) { b\"abcde\".split_at::<2>() }\nconst K = split()",
            "constant array length mismatch",
        ),
        (
            "const fn bound() -> u8 {\n  let p: ([u8; 3], u32) = (b\"hi\", 1)\n  p.0[0]\n}",
            "constant array length mismatch",
        ),
        (
            "const fn listed(n: u32) -> u32 {\n  let a = [b\"hi\", b\"h\"]\n  n\n}\nconst K = listed(1)",
            "constant array length mismatch",
        ),
        (
            "const P: ([u8; 2], u32) = (b\"hi\", 1)\nconst K = P.0 == b\"hi!\"",
            "constant array length mismatch",
        ),
        (
            "const P: ([u32; 2], u32) = (b\"hi\", 1)",
            "constant structural type mismatch",
        ),
        (
            "const P: ([i8; 2], u32) = (b\"hi\", 1)",
            "constant structural type mismatch",
        ),
        (
            "const P: ([bool; 2], u32) = (b\"hi\", 1)",
            "constant structural type mismatch",
        ),
        (
            "const G: [[u16; 2]; 2] = [b\"ab\", b\"cd\"]",
            "constant structural type mismatch",
        ),
        (
            "const B: [u32; 2] = b\"hi\"",
            "constant structural type mismatch",
        ),
        (
            "const B: [[u8; 1]; 2] = b\"hi\"",
            "constant structural type mismatch",
        ),
        (
            "struct Wide { magic: [u16; 2] }\nconst H: Wide = Wide { magic: b\"RE\" }",
            "constant structural type mismatch",
        ),
        (
            "const fn made() -> ([u64; 2], u32) { (b\"hi\", 1) }\nconst K = made()",
            "constant structural type mismatch",
        ),
        (
            "const fn tag(p: ([i8; 2], u32)) -> i8 { p.0[0] }\nconst K = tag((b\"hi\", 1))",
            "constant structural type mismatch",
        ),
        (
            "const fn bound() -> u8 {\n  let p: ([u16; 2], u32) = (b\"hi\", 1)\n  1\n}",
            "constant structural type mismatch",
        ),
        (
            "const K = b\"hi\" == [104 as u16, 105 as u16]",
            "constant structural type mismatch",
        ),
        (
            "const K = b\"hi\" == [[104 as u8], [105 as u8]]",
            "constant structural type mismatch",
        ),
        ("const K = b\"hi\" == [300, 105]", "mismatch"),
    ] {
        rejected(declaration, message);
    }
    let zero = parse_checked(&source("const P: ([u8; 0], u32) = (b\"\", 1)")).expect_err("zero");
    assert!(zero.iter().any(|e| e.code == Code::ArraySize), "{zero:?}");
}
