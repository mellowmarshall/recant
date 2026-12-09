#![doc = "Edition 2027 const polish v12: byte strings as elements of constant tuples and as `[u8; N]` in typed aggregates, chained index-after-field constant reads, and the sign-cast, power and wrapping-division integer built-ins, through the source compiler."]
use recant_ast::diag::Code;
use recant_syntax::parse_checked;

const TYPES: &str = "edition \"2027\"\nstruct Arr { arr: [u32; 2], n: u8 }\nconst ROWS: [([u32; 2], u8); 2] = [([1, 2], 3), ([4, 5], 6)]\nconst PS: [Arr; 2] = [Arr { arr: [1, 2], n: 3 }, Arr { arr: [4, 5], n: 6 }]\nconst DEEP: [([[u32; 3]; 2], u8); 1] = [([[1, 2, 3], [4, 5, 6]], 7)]\nconst NEST: [(([u32; 2], u8), u8); 1] = [(([7, 8], 1), 2)]\n";

fn source(declarations: &str) -> String {
    format!("{TYPES}{declarations}\nout: u32\nfn main() {{\n  out += 1\n}}\n")
}

fn accepted(declarations: &str) {
    parse_checked(&source(declarations)).unwrap_or_else(|e| panic!("{declarations}\n{e:?}"));
}

fn holds(assertion: &str) {
    accepted(&format!("const assert {assertion}"));
    accepted(&format!(
        "const fn probe(n: u32) -> bool {{\n  {assertion}\n}}\nconst assert probe(1)"
    ));
}

fn rejected_with(text: &str, code: Code, message: &str) {
    let errors = parse_checked(text).expect_err(text);
    assert!(
        errors
            .iter()
            .any(|e| e.code == code && e.message.contains(message)),
        "{text}\n{errors:?}"
    );
}

fn rejected(declarations: &str, message: &str) {
    rejected_with(&source(declarations), Code::InvalidConst, message);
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

const BYTES: &str = "struct Hdr { magic: [u8; 4], ver: u8 }\nconst P: ([u8; 2], u32) = (b\"hi\", 1)\nconst G: [[u8; 2]; 2] = [b\"ab\", b\"cd\"]\nconst H: Hdr = Hdr { magic: b\"RECA\", ver: 1 }\nconst B: [u8; 2] = b\"hi\"\nconst N: ([[u8; 2]; 2], (u8, [u8; 1])) = ([b\"ab\", b\"cd\"], (7, b\"x\"))\nconst HS: [Hdr; 2] = [Hdr { magic: b\"RECA\", ver: 1 }, Hdr { magic: b\"NT00\", ver: 2 }]\nconst fn split_pair() -> ([u8; 2], [u8; 2]) { b\"abcd\".split_at::<2>() }\nconst fn split_head() -> (u8, [u8; 2]) { b\"abc\".split_first() }\nconst fn split_tail() -> ([u8; 2], u8) { b\"abc\".split_last() }\nconst fn tag(p: ([u8; 2], u32)) -> u8 { p.0[0] }\nconst fn word(w: [u8; 2]) -> u32 { w[0] as u32 + w[1] as u32 }\nconst fn magic(h: Hdr) -> [u8; 4] { h.magic }\nconst fn rows(g: [[u8; 2]; 2]) -> u8 { g[1][0] }\nconst fn made(n: u32) -> ([u8; 2], u32) { (b\"hi\", n) }\nconst fn grid() -> [[u8; 2]; 2] { [b\"ab\", b\"cd\"] }\nconst fn header(v: u8) -> Hdr { Hdr { magic: b\"RECA\", ver: v } }\n";

fn holds_with(prelude: &str, assertion: &str) {
    accepted(&format!("{prelude}\nconst assert {assertion}"));
    accepted(&format!(
        "{prelude}\nconst fn probe(n: u32) -> bool {{\n  {assertion}\n}}\nconst assert probe(1)"
    ));
}

fn fails(expression: &str, message: &str) {
    rejected(&format!("const K = {expression}"), message);
    rejected(
        &format!(
            "const fn probe(n: u32) -> u32 {{\n  let value = {expression}\n  n\n}}\nconst K = probe(1)"
        ),
        message,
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

macro_rules! literal {
    ($t:ident, $v:expr) => {{
        let v: $t = $v;
        if v == <$t>::MIN && <$t>::MIN != 0 {
            format!("{}::MIN", stringify!($t))
        } else {
            format!("({v} as {})", stringify!($t))
        }
    }};
}

macro_rules! samples {
    ($t:ident) => {{
        let zero: $t = 0;
        vec![
            <$t>::MIN,
            <$t>::MIN + 1,
            <$t>::MIN / 2,
            zero.wrapping_sub(7),
            zero.wrapping_sub(2),
            zero.wrapping_sub(1),
            0,
            1,
            2,
            3,
            4,
            7,
            10,
            <$t>::MAX / 2,
            <$t>::MAX - 1,
            <$t>::MAX,
        ]
    }};
}

const EXPONENTS: [u32; 18] = [
    0,
    1,
    2,
    3,
    5,
    7,
    8,
    9,
    15,
    16,
    31,
    32,
    33,
    63,
    64,
    65,
    u32::MAX - 1,
    u32::MAX,
];

macro_rules! powers_and_divisions {
    ($($t:ident)*) => {$({
        let mut lines = String::new();
        for a in samples!($t) {
            let x = literal!($t, a);
            for e in EXPONENTS {
                let (low, overflow) = a.overflowing_pow(e);
                lines += &format!(
                    "const assert {x}.wrapping_pow({e}) == {} && {x}.saturating_pow({e}) == {} && {x}.overflowing_pow({e}) == ({}, {overflow})\n",
                    literal!($t, a.wrapping_pow(e)),
                    literal!($t, a.saturating_pow(e)),
                    literal!($t, low),
                );
            }
            for b in samples!($t) {
                let y = literal!($t, b);
                if b == 0 {
                    for method in ["wrapping_div", "wrapping_rem", "wrapping_div_euclid", "wrapping_rem_euclid"] {
                        rejected(
                            &format!("const K = {x}.{method}({y})"),
                            &format!("`.{method}()` with a zero divisor is undefined"),
                        );
                    }
                    continue;
                }
                lines += &format!(
                    "const assert {x}.wrapping_div({y}) == {} && {x}.wrapping_rem({y}) == {} && {x}.wrapping_div_euclid({y}) == {} && {x}.wrapping_rem_euclid({y}) == {}\n",
                    literal!($t, a.wrapping_div(b)),
                    literal!($t, a.wrapping_rem(b)),
                    literal!($t, a.wrapping_div_euclid(b)),
                    literal!($t, a.wrapping_rem_euclid(b)),
                );
            }
        }
        accepted(&lines);
    })*};
}

#[test]
fn powers_and_wrapping_divisions_match_rust_on_each_integer_type() {
    powers_and_divisions!(u8 i8 u16 i16 u32 i32 u64 i64);
}

macro_rules! sign_casts {
    ($($u:ident $i:ident)*) => {$({
        let mut lines = String::new();
        for a in samples!($u) {
            lines += &format!(
                "const assert {}.cast_signed() == {}\n",
                literal!($u, a),
                literal!($i, a as $i),
            );
        }
        for a in samples!($i) {
            lines += &format!(
                "const assert {}.cast_unsigned() == {} && {}.cast_unsigned().cast_signed() == {}\n",
                literal!($i, a),
                literal!($u, a as $u),
                literal!($i, a),
                literal!($i, a),
            );
        }
        accepted(&lines);
    })*};
}

#[test]
fn sign_casts_keep_the_bits_on_each_width() {
    sign_casts!(u8 i8 u16 i16 u32 i32 u64 i64);
}

#[test]
fn integer_built_ins_hold_in_each_constant_position() {
    for assertion in [
        "(255 as u8).cast_signed() == (-1 as i8) && u64::MAX.cast_signed() == (-1 as i64)",
        "(0x80 as u8).cast_signed() == i8::MIN && u32::MAX.cast_signed() == (-1 as i32)",
        "(-1 as i8).cast_unsigned() == (255 as u8) && (-1 as i32).cast_unsigned() == u32::MAX",
        "i64::MIN.cast_unsigned() == (0x8000000000000000 as u64) && i16::MIN.cast_unsigned() == 32768",
        "(0 as u8).wrapping_pow(0) == 1 && (-2 as i8).wrapping_pow(7) == -128",
        "(-2 as i8).wrapping_pow(8) == 0 && (2 as u64).wrapping_pow(64) == 0",
        "(-2 as i8).saturating_pow(8) == 127 && (-2 as i8).saturating_pow(9) == -128",
        "(-1 as i8).saturating_pow(u32::MAX) == -1 && (0 as i8).saturating_pow(0) == 1",
        "(1 as i8).saturating_pow(u32::MAX) == 1 && (3 as u8).saturating_pow(6) == u8::MAX",
        "(-128 as i8).overflowing_pow(1) == (-128, false) && (-128 as i8).overflowing_pow(2) == (0, true)",
        "(1 as u8).overflowing_pow(u32::MAX) == (1, false) && (2 as u8).overflowing_pow(8) == (0, true)",
        "i8::MIN.wrapping_div(-1) == i8::MIN && i64::MIN.wrapping_div(-1) == i64::MIN",
        "i8::MIN.wrapping_rem(-1) == 0 && i64::MIN.wrapping_rem(-1) == 0",
        "i8::MIN.wrapping_div_euclid(-1) == i8::MIN && (-7 as i8).wrapping_div_euclid(4) == -2",
        "(-7 as i8).wrapping_div_euclid(-4) == 2 && i8::MIN.wrapping_rem_euclid(-1) == 0",
        "(-7 as i8).wrapping_rem_euclid(4) == 1 && (-7 as i8).wrapping_rem_euclid(-4) == 1",
        "u8::MAX.cast_signed().wrapping_div(-1).cast_unsigned() == 1",
        "(-2 as i8).overflowing_pow(8).0.cast_unsigned() == 0 && (-2 as i8).overflowing_pow(8).1",
        "i8::MIN.wrapping_div(-1).unsigned_abs() == 128 && u8::MAX.cast_signed().is_negative()",
        "GRID[0][1].cast_signed() == -1 && GRID[1][0].wrapping_pow(3) == 27 && PAIR.0.wrapping_pow(3) == 125",
        "PAIR.1.cast_unsigned() == 253 && PAIR.1.wrapping_div_euclid(2) == -2 && PAIR.1.saturating_pow(9) == i8::MIN",
        "u8::BITS.wrapping_pow(2) == 64 && u64::BYTES.wrapping_div(3) == 2 && i16::BITS.cast_signed() == 16",
        "(2 as u8).wrapping_pow(SHIFT) == 0 && (2 as u8).overflowing_pow(SHIFT + 1) == (0, true)",
        "(7 as u32).wrapping_div(2) == 3 && (7 as u32).wrapping_rem(SHIFT) == 7",
    ] {
        holds_with(
            "const GRID: [[u8; 2]; 2] = [[1, 255], [3, 4]]\nconst PAIR: (u16, i8) = (5, -3)\nconst SHIFT: u32 = 8",
            assertion,
        );
    }
    let mut state = 3u64;
    for round in 0..4u32 {
        let (raised, lost) = state.overflowing_pow(round + 2);
        state = raised
            .wrapping_div(3)
            .wrapping_rem(u64::MAX - u64::from(round));
        if lost {
            state = state.saturating_pow(2);
        }
    }
    let expected = (state as i64)
        .wrapping_div_euclid(-7)
        .wrapping_rem_euclid(1000);
    accepted(&format!(
        "const fn hash(seed: u64, rounds: u32) -> i64 {{\n  let mut state = seed\n  let mut round = 0\n  while round < rounds {{\n    let (raised, lost) = state.overflowing_pow(round + 2)\n    state = raised.wrapping_div(3).wrapping_rem(u64::MAX - round as u64)\n    if lost {{ state = state.saturating_pow(2) }}\n    round += 1\n  }}\n  state.cast_signed().wrapping_div_euclid(-7).wrapping_rem_euclid(1000)\n}}\nconst fn each(values: [i16; 3], exp: u32) -> [u16; 3] {{\n  [v.wrapping_pow(exp).cast_unsigned() for v in values]\n}}\nconst assert hash(3, 4) == {expected}\nconst assert each([-2, 3, i16::MIN], 3) == [65528, 27, 0]"
    ));
}

#[test]
fn integer_built_ins_reject_other_receivers_and_arguments() {
    let unsigned = "requires an unsigned u8, u16, u32, or u64 receiver";
    let signed = "requires a signed i8, i16, i32, or i64 receiver";
    let untyped = "needs a typed integer receiver";
    let scalar = "requires an integer scalar receiver";
    for (expression, message) in [
        ("(5 as i8).cast_signed()", unsigned),
        ("i64::MIN.cast_signed()", unsigned),
        ("(5 as i16).cast_signed()", unsigned),
        ("(5 as i32).cast_signed()", unsigned),
        ("5.cast_signed()", unsigned),
        ("(-5).cast_signed()", unsigned),
        ("(5 as u8).cast_unsigned()", signed),
        ("u64::MAX.cast_unsigned()", signed),
        ("(5 as u16).cast_unsigned()", signed),
        ("(5 as u32).cast_unsigned()", signed),
        ("5.cast_unsigned()", signed),
        ("(-5).cast_unsigned()", signed),
        ("[1 as u8, 2].cast_signed()", scalar),
        ("b\"hi\".cast_signed()", scalar),
        ("(1 as i8, 2).cast_unsigned()", ""),
        ("(5 as u8).cast_signed(1)", "expects 0 argument(s), found 1"),
        ("(5 as i8).cast_unsigned::<1>()", "takes no const arguments"),
        ("5.wrapping_pow(2)", untyped),
        ("5.saturating_pow(2)", untyped),
        ("(-5).overflowing_pow(2)", untyped),
        ("5.wrapping_div(2)", untyped),
        ("5.wrapping_rem(2 as u8)", untyped),
        ("(-5).wrapping_div_euclid(2)", untyped),
        ("5.wrapping_rem_euclid(2)", untyped),
        ("[1 as u8, 2].saturating_pow(2)", scalar),
        ("b\"hi\".wrapping_div(2)", scalar),
        ("(5 as u8).wrapping_pow(-1)", "requires a u32 exponent"),
        (
            "(5 as u8).saturating_pow(4294967296)",
            "requires a u32 exponent",
        ),
        ("(5 as u8).overflowing_pow(2 as u8)", ""),
        ("(5 as i8).wrapping_pow(2 as i32)", ""),
        ("(5 as i8).wrapping_pow(true)", ""),
        ("(5 as u8).wrapping_pow()", "expects 1 argument(s), found 0"),
        (
            "(5 as u8).wrapping_pow(1, 2)",
            "expects 1 argument(s), found 2",
        ),
        (
            "(5 as u8).wrapping_div(0)",
            "with a zero divisor is undefined",
        ),
        (
            "(5 as i64).wrapping_rem(0)",
            "with a zero divisor is undefined",
        ),
        (
            "i8::MIN.wrapping_div_euclid(0)",
            "with a zero divisor is undefined",
        ),
        (
            "(5 as u16).wrapping_rem_euclid(0 as u16)",
            "with a zero divisor is undefined",
        ),
        ("(5 as u8).wrapping_div(2 as u16)", "type mismatch"),
        ("(5 as i8).wrapping_rem(2 as u8)", "type mismatch"),
        (
            "(5 as u8).wrapping_div(300)",
            "outside the scalar type range",
        ),
        (
            "(5 as u8).wrapping_rem_euclid(-1)",
            "outside the scalar type range",
        ),
        ("(5 as u8).wrapping_div(true)", ""),
        ("(5 as u8).wrapping_div()", "expects 1 argument(s), found 0"),
    ] {
        fails(expression, message);
    }
    for method in [
        "cast_signed()",
        "cast_unsigned()",
        "wrapping_pow(2)",
        "saturating_pow(2)",
        "overflowing_pow(2).0",
        "wrapping_div(flag)",
        "wrapping_rem(flag)",
        "wrapping_div_euclid(flag)",
        "wrapping_rem_euclid(flag)",
    ] {
        rejected(
            &format!("const fn probe(flag: bool) -> bool {{ flag.{method} }}"),
            "requires an integer receiver, not bool",
        );
    }
}

#[test]
fn chained_reads_need_no_parentheses_in_constant_positions() {
    for assertion in [
        "ROWS[0].0[1] == 2",
        "ROWS[1].0[0] == 4 && ROWS[1].0[1] == 5",
        "PS[0].arr[1] == 2 && PS[1].arr[0] == 4",
        "DEEP[0].0[1][2] == 6 && DEEP[0].0[0][1] == 2",
        "NEST[0].0.0[1] == 8",
        "ROWS[0].0[1] == (ROWS[0].0)[1]",
        "ROWS[0].0[1] + ROWS[1].0[0] == 6",
        "ROWS[1].0[1] as u8 == 5 && -(ROWS[0].0[0] as i32) == -1",
        "ROWS[0].0[1].count_ones() == 1 && PS[1].arr[1].pow(2) == 25",
        "DEEP[0].0[1].len() == 3 && DEEP[0].0[1] == [4, 5, 6]",
        "DEEP[0].0[1].reverse()[0] == 6",
        "ROWS[ROWS[0].0[0]].0[ROWS[0].0[0] - 1] == 4",
        "[ROWS[0].0[1], PS[0].arr[0]] == [2, 1]",
        "(ROWS[0].0[1], PS[1].arr[1]) == (2, 5)",
        "len(DEEP[0].0[1]) == 3",
    ] {
        holds(assertion);
    }
    accepted(
        "const K = ROWS[0].0[1]\nconst L: u32 = PS[0].arr[1]\nconst M = DEEP[0].0[1][2]\nconst A: [u32; ROWS[0].0[1]] = [K, L]\nconst R: [u32; 3] = DEEP[0].0[1]\nconst assert K == 2 && L == 2 && M == 6 && A == [2, 2] && R[2] == 6",
    );
    accepted(
        "const fn pick(i: u32, j: u32) -> u32 {\n  let rows = ROWS\n  let ps = PS\n  let cell = rows[i].0[j]\n  let lengths: [u32; ROWS[0].0[1]] = [cell; 2]\n  let size = match ps[i].arr[j] {\n    ROWS[1].0[1] => 50,\n    _ => 0,\n  }\n  if rows[i].0[j] != ROWS[i].0[j] { return 0 }\n  let mut total = 0\n  for step in 0..ps[0].arr[1] { total += step + rows[i].0[j].count_ones() }\n  while total < rows[1].0[1] { total += 1 }\n  cell + lengths[1] + size + total\n}\nconst assert pick(1, 1) == 5 + 5 + 50 + 5 && pick(0, 0) == 1 + 1 + 0 + 5",
    );
    parse_checked(&format!(
        "{TYPES}struct Cell {{ n: u32 }}\ncells: [Cell; 2]\nout: u32\nfn main() {{\n  out += ROWS[0].0[1] + PS[1].arr[0] + DEEP[0].0[1][2]\n  if ROWS[0].0[1] == 2 {{ out += cells[0].n }}\n  for i in 0..PS[0].arr[1] {{ out += i }}\n  match PS[0].arr[1] {{ 2 => {{ out += 1 }}, _ => {{ out += 2 }} }}\n  cells[0].n += ROWS[1].0[1]\n  out <=> cells[1].n\n}}\n"
    ))
    .unwrap();
}

#[test]
fn chained_reads_report_invalid_accesses() {
    invalid("ROWS[0].0[2]", "constant index out of bounds");
    invalid("ROWS[2].0[0]", "constant index out of bounds");
    invalid("ROWS[0].1[0]", "constant index");
    invalid("ROWS[0].0[1][0]", "constant index");
    invalid("ROWS[0].2[0]", "unknown constant field `2`");
    invalid("PS[0].nope[0]", "unknown constant field `nope`");
    invalid("NOPE[0].0[1]", "constant");
    invalid("PS[0].arr[1].len()", "`.len()` requires a constant array");
    rejected_with(
        &format!(
            "{TYPES}struct Cell {{ n: u32 }}\ncells: [Cell; 2]\nout: u32\nfn main() {{\n  out += cells[0].n[1]\n}}\n"
        ),
        Code::InvalidConst,
        "is not constant",
    );
}

#[test]
fn chained_reads_keep_statement_places_calls_and_line_boundaries() {
    let runtime = |body: &str| {
        format!(
            "{TYPES}struct Cell {{ n: u32 }}\nps: [Cell; 2]\ngrid: [[u32; 2]; 2]\nout: u32\nimpl Cell {{ fn bump(&mut self) {{ self.n += 1 }} }}\nfn main() {{\n  {body}\n}}\n"
        )
    };
    parse_checked(&runtime(
        "cant ps[0].bump()\n  recant ps[0].bump()\n  out += ps[1].n + grid[0][1]",
    ))
    .unwrap();
    for body in [
        "cant ps[0].arr[1].bump()",
        "recant ps[0].arr[1].bump()",
        "cant grid[0][1].bump()",
        "cant PS[0].arr[1].bump()",
        "ps[0].n[1] += 1",
        "out <=> ps[0].n[1]",
        "out += ROWS[0].0\n    [1]",
        "out += ROWS[0].0[1]\n    [2]",
    ] {
        rejected_with(&runtime(body), Code::Syntax, "found `[`");
    }
    rejected_with(
        &source("const K = ROWS[0].0\n[1]"),
        Code::Syntax,
        "found `[`",
    );
    rejected_with(
        &source(
            "const fn f() -> u32 {\n  let mut rows = ROWS\n  rows[0].0[1] = 9\n  rows[0].0[1]\n}",
        ),
        Code::Syntax,
        "found `=`",
    );
    accepted(
        "const fn tail() -> [u32; 1] {\n  let rows = ROWS\n  let head = rows[0].0[1]\n  [head]\n}\nconst fn first() -> u32 {\n  let rows = ROWS\n  let row = rows[0].0\n  [row[1], 7][0]\n}\nconst K = ROWS[0]\n  .0[1]\nconst assert tail() == [2] && first() == 2 && K == 2",
    );
    for declaration in [
        "const K = ROWS[0].0[1]",
        "const K = (b\"hi\", 1) == (b\"hi\", 1)",
    ] {
        let text = format!("{declaration}\nx\nprocedure main\n  x += 1\n");
        let errors = parse_checked(&text).expect_err(declaration);
        assert!(errors.iter().any(|e| e.code == Code::Syntax), "{errors:?}");
    }
}
