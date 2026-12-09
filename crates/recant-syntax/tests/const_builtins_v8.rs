#![doc = "Edition 2027 const built-ins v8: T::BITS, skip, split_at and the seven ASCII character-class predicates."]
use recant_ast::diag::Code;
use recant_syntax::parse_checked;

const TYPES: &str = concat!(
    "edition \"2027\"\n",
    "struct Point { x: u32, y: u32 }\n",
    "enum Mode { Fast, Slow }\n",
    "const A: [u32; 3] = [1, 2, 3]\n",
    "const BY: [u8; 4] = [0x41, 0x62, 0x30, 0x20]\n",
    "const W: [u16; 2] = [0x41, 0x61]\n",
    "const I: [i8; 2] = [0x41, 0x61]\n",
    "const G: [[u8; 2]; 3] = [[1, 2], [3, 4], [5, 6]]\n",
    "const PS: [Point; 4] = [Point { x: 1, y: 2 }, Point { x: 3, y: 4 }, Point { x: 5, y: 6 }, Point { x: 7, y: 8 }]\n",
    "const TS: [(u8, u16); 2] = [(1, 10), (2, 20)]\n",
    "const MS: [Mode; 3] = [Mode::Fast, Mode::Slow, Mode::Fast]\n",
    "const P: Point = Point { x: 1, y: 2 }\n",
    "const B: bool = true\n",
    "const C: u8 = 0x61\n",
    "const WD: word = 0x61\n",
);

const INTEGERS: [(&str, u32); 8] = [
    ("u8", 8),
    ("i8", 8),
    ("u16", 16),
    ("i16", 16),
    ("u32", 32),
    ("i32", 32),
    ("u64", 64),
    ("i64", 64),
];

type Predicate = (&'static str, fn(&u8) -> bool);

const PREDICATES: [Predicate; 7] = [
    ("is_ascii_digit", u8::is_ascii_digit),
    ("is_ascii_alphabetic", u8::is_ascii_alphabetic),
    ("is_ascii_alphanumeric", u8::is_ascii_alphanumeric),
    ("is_ascii_hexdigit", u8::is_ascii_hexdigit),
    ("is_ascii_uppercase", u8::is_ascii_uppercase),
    ("is_ascii_lowercase", u8::is_ascii_lowercase),
    ("is_ascii_whitespace", u8::is_ascii_whitespace),
];

const BOUNDARIES: [u8; 26] = [
    0x00, 0x09, 0x0A, 0x0B, 0x0C, 0x0D, 0x20, b'/', b'0', b'9', b':', b'@', b'A', b'F', b'G', b'Z',
    b'[', b'`', b'a', b'f', b'g', b'z', b'{', 0x7F, 0x80, 0xFF,
];

fn source(declaration: &str) -> String {
    format!("{TYPES}{declaration}\nout: u32\nfn main() {{\n  out += 1\n}}\n")
}

fn holds(assertions: &[&str]) {
    for assertion in assertions {
        let program = source(&format!("const assert {assertion}"));
        parse_checked(&program).unwrap_or_else(|e| panic!("{assertion}\n{e:?}"));
    }
}

fn accepted(declaration: &str) {
    parse_checked(&source(declaration)).unwrap_or_else(|e| panic!("{declaration}\n{e:?}"));
}

fn rejected(declaration: &str, message: &str) {
    let errors = parse_checked(&source(declaration)).expect_err(declaration);
    assert!(
        errors
            .iter()
            .any(|e| e.code == Code::InvalidConst && e.message.contains(message)),
        "{declaration}\n{errors:?}"
    );
}

fn invalid(declaration: &str) {
    let errors = parse_checked(&source(declaration)).expect_err(declaration);
    assert!(
        errors.iter().any(|e| e.code == Code::InvalidConst),
        "{declaration}\n{errors:?}"
    );
}

#[test]
fn bits_is_the_u32_width_of_each_integer_type() {
    for (ty, width) in INTEGERS {
        holds(&[
            &format!("{ty}::BITS == {width} && {ty}::BITS == ({width} as u32)"),
            &format!("{ty}::BITS.count_ones() == 1 && {ty}::BITS.is_power_of_two()"),
            &format!("{ty}::BITS.trailing_zeros() == {}", width.trailing_zeros()),
            &format!(
                "{ty}::BITS - 1 == {} && {ty}::BITS * 2 == {}",
                width - 1,
                width * 2
            ),
            &format!("{ty}::MAX.count_ones() + {ty}::MAX.count_zeros() == {ty}::BITS"),
            &format!(
                "({ty}::BITS as u8) == {width} && {ty}::BITS.ilog2() == {}",
                width.ilog2()
            ),
        ]);
        accepted(&format!(
            "const K: u32 = {ty}::BITS\nconst assert K == {width}"
        ));
        accepted(&format!(
            "const T: [u8; {ty}::BITS] = [7; {ty}::BITS]\nconst assert T.len() == {width} && T[{ty}::BITS - 1] == 7"
        ));
        accepted(&format!(
            "const fn bits() -> u32 {{\n  let x: u32 = {ty}::BITS\n  x\n}}\nconst assert bits() == {width}"
        ));
        accepted(&format!(
            "const fn class(x: u32) -> u32 {{\n  match x {{\n    {ty}::BITS => 1,\n    _ => 0,\n  }}\n}}\nconst assert class({width}) == 1 && class({}) == 0 && class({ty}::BITS) == 1",
            width + 1
        ));
    }
    holds(&[
        "u64::BITS.trailing_zeros() == 6 && i16::BITS.is_power_of_two() && u8::BITS.pow(2) == u64::BITS",
        "u8::BITS + u16::BITS + u32::BITS + u64::BITS == 120 && i8::BITS == u8::BITS",
        "u32::BITS.to_le_bytes() == [32, 0, 0, 0] && u64::BITS.leading_zeros() == 25",
        "(1 as u64).rotate_left(u64::BITS - 1) == 0x8000_0000_0000_0000 && u8::MAX.count_ones() == u8::BITS",
    ]);
}

#[test]
fn bits_has_type_u32_and_not_the_named_type() {
    for (ty, _) in INTEGERS {
        if ty != "u32" {
            for body in [
                format!("  let x: {ty} = {ty}::BITS\n  x"),
                format!("  {ty}::BITS"),
                format!("  let x: {ty} = 1\n  x + {ty}::BITS"),
            ] {
                rejected(
                    &format!("const fn bad() -> {ty} {{\n{body}\n}}\nconst K: {ty} = bad()"),
                    "type mismatch",
                );
            }
        }
    }
    rejected(
        "const fn class(x: u8) -> u32 {\n  match x {\n    u8::BITS => 1,\n    _ => 0,\n  }\n}\nconst K: u32 = class(8)",
        "match pattern type differs from scrutinee",
    );
    accepted("const fn wide() -> u64 {\n  (u64::BITS as u64) + 1\n}\nconst assert wide() == 65");
    accepted(
        "const fn turn(x: u64) -> u64 {\n  x.rotate_left(u64::BITS - 1)\n}\nconst assert turn(1) == 0x8000_0000_0000_0000",
    );
}

#[test]
fn bits_works_in_runtime_expressions() {
    let program = concat!(
        "edition \"2027\"\n",
        "out: u32\n",
        "fn main() {\n",
        "  out += u64::BITS\n",
        "  out += u8::BITS + i16::BITS\n",
        "}\n",
        "// run: [0] -> [88]\n",
    );
    parse_checked(program).unwrap_or_else(|e| panic!("{e:?}"));
}

#[test]
fn bits_rejects_bool_and_unknown_associated_names() {
    for declaration in [
        "const K = bool::BITS",
        "const K = bool::MIN",
        "const K = bool::MAX",
        "const K = u8::FOO",
        "const K = u32::bits",
        "const K = i64::WIDTH",
        "const fn f() -> u32 {\n  bool::BITS\n}\nconst K: u32 = f()",
    ] {
        rejected(declaration, "expected MIN, MAX, BITS, or BYTES");
    }
}

#[test]
fn skip_drops_the_first_elements_of_an_array() {
    holds(&[
        "A.skip::<0>() == A && A.skip::<1>() == [2, 3] && A.skip::<2>() == [3]",
        "A.skip::<1>().len() == 2 && A.skip::<2>()[0] == 3 && A.skip::<1>().sum() == 5",
        "A.take::<1>().concat(A.skip::<1>()) == A && A.skip::<1>().skip::<1>() == A.skip::<2>()",
        "BY.skip::<3>() == [0x20] && BY.skip::<1>().to_ascii_uppercase() == [0x42, 0x30, 0x20]",
        "G.skip::<1>() == [[3, 4], [5, 6]] && G.skip::<2>()[0] == [5, 6] && G.skip::<0>() == G",
        "G.skip::<1>().flatten().skip::<1>() == [4, 5, 6] && G[2].skip::<1>() == [6]",
        "PS.skip::<1>().len() == 3 && PS.skip::<1>()[0].x == 3 && PS.skip::<3>()[0].y == 8",
        "PS.skip::<2>().first().x == 5 && PS.skip::<0>()[0].y == 2",
        "TS.skip::<1>()[0].0 == 2 && TS.skip::<1>()[0].1 == 20 && TS.skip::<1>().len() == 1",
        "MS.skip::<1>()[0] == Mode::Slow && MS.skip::<2>()[0] == Mode::Fast && MS.skip::<2>().len() == 1",
        "[1, 2, 3, 4].skip::<2>() == [3, 4] && [1 as u8, 2, 3].skip::<1>().sum() == 5",
        "W.skip::<1>() == [0x61] && I.skip::<1>()[0] == 0x61 && A.reverse().skip::<1>() == [2, 1]",
    ]);
    accepted(
        "const T: [u32; 2] = A.skip::<1>()\nconst U: [Point; 1] = PS.skip::<3>()\nconst assert T[1] == 3 && U[0].x == 7",
    );
}

#[test]
fn skip_drops_the_first_bytes_of_a_byte_string() {
    holds(&[
        "b\"hello\".skip::<0>() == b\"hello\" && b\"hello\".skip::<2>() == b\"llo\"",
        "b\"hello\".skip::<5>() == b\"\" && b\"hello\".skip::<5>().len() == 0 && b\"\".skip::<0>() == b\"\"",
        "b\"hello\".skip::<4>()[0] == 'o' && b\"hello\".skip::<1>().len() == 4",
        "b\"hello\".take::<2>().concat(b\"hello\".skip::<2>()) == b\"hello\"",
        "b\"v1 ok\".skip::<3>().is_ascii_lowercase() && b\"ab12\".skip::<2>().is_ascii_digit()",
        "b\"abc\".skip::<1>().to_ascii_uppercase() == b\"BC\" && b\"abc\".skip::<3>().is_ascii_digit()",
    ]);
}

#[test]
fn skip_rejects_out_of_range_counts_and_bad_calls() {
    for (declaration, message) in [
        (
            "const K = A.skip::<3>()",
            "would produce a zero-length array",
        ),
        (
            "const K = A.skip::<4>()",
            "`.skip::<4>()` is out of bounds for length 3",
        ),
        (
            "const K = PS.skip::<4>()",
            "would produce a zero-length array",
        ),
        (
            "const K = G.skip::<9>()",
            "`.skip::<9>()` is out of bounds for length 3",
        ),
        (
            "const K = MS.skip::<3>()",
            "would produce a zero-length array",
        ),
        (
            "const K = b\"hello\".skip::<6>()",
            "`.skip::<6>()` is out of bounds for length 5",
        ),
        (
            "const K = b\"\".skip::<1>()",
            "`.skip::<1>()` is out of bounds for length 0",
        ),
        ("const K = A.skip()", "expects 1 const argument(s), found 0"),
        (
            "const K = A.skip::<1, 2>()",
            "expects 1 const argument(s), found 2",
        ),
        ("const K = A.skip::<1>(0)", "expects 0 argument(s), found 1"),
        (
            "const K = (5 as u32).skip::<1>()",
            "requires a constant array or byte string receiver",
        ),
        (
            "const K = 5.skip::<1>()",
            "requires a constant array or byte string receiver",
        ),
        (
            "const K = B.skip::<1>()",
            "requires a constant array or byte string receiver",
        ),
    ] {
        rejected(declaration, message);
    }
    invalid("const K = P.skip::<1>()");
    invalid("const K = TS[0].skip::<1>()");
    invalid("const K = Mode::Fast.skip::<1>()");
}

#[test]
fn split_at_divides_an_array_into_two_arrays() {
    holds(&[
        "A.split_at::<1>().0 == [1] && A.split_at::<1>().1 == [2, 3]",
        "A.split_at::<2>().0 == [1, 2] && A.split_at::<2>().1 == [3]",
        "A.split_at::<2>() == ([1, 2], [3]) && A.split_at::<1>() == ([1], [2, 3])",
        "A.split_at::<1>().0.concat(A.split_at::<1>().1) == A && A.split_at::<2>().0.len() == 2",
        "A.split_at::<1>().0 == A.take::<1>() && A.split_at::<1>().1 == A.skip::<1>()",
        "BY.split_at::<2>().0.is_ascii_alphabetic() && !BY.split_at::<2>().1.is_ascii_alphabetic()",
        "G.split_at::<1>().0 == [[1, 2]] && G.split_at::<1>().1 == [[3, 4], [5, 6]]",
        "G.split_at::<2>().1[0].split_at::<1>().1 == [6]",
        "PS.split_at::<2>().0[1].x == 3 && PS.split_at::<2>().1[0].x == 5 && PS.split_at::<2>().1.len() == 2",
        "PS.split_at::<1>().0.len() == 1 && PS.split_at::<3>().1[0].y == 8",
        "TS.split_at::<1>().0[0].1 == 10 && TS.split_at::<1>().1[0].0 == 2",
        "MS.split_at::<1>().0[0] == Mode::Fast && MS.split_at::<1>().1[0] == Mode::Slow && MS.split_at::<2>().1.len() == 1",
        "[1, 2, 3, 4].split_at::<2>().1 == [3, 4] && [1 as u8, 2, 3].split_at::<1>().1.sum() == 5",
    ]);
    accepted(concat!(
        "const fn rejoin(a: [u32; 3]) -> [u32; 3] {\n",
        "  let (lo, hi) = a.split_at::<2>()\n",
        "  lo.concat(hi)\n",
        "}\n",
        "const fn weigh(ps: [Point; 4]) -> u32 {\n",
        "  let (lo, hi) = ps.split_at::<1>()\n",
        "  let pair = ps.split_at::<3>()\n",
        "  lo[0].x * 100 + hi[0].x * 10 + hi.len() + (pair.0).len() + pair.1[0].y\n",
        "}\n",
        "const fn rows(g: [[u8; 2]; 3]) -> u8 {\n",
        "  let (top, rest) = g.split_at::<1>()\n",
        "  top[0][1] + rest[1][0] + rest.flatten().sum()\n",
        "}\n",
        "const assert rejoin(A) == A && weigh(PS) == 144 && rows(G) == 25\n",
        "const PAIR = A.split_at::<1>()\n",
        "const assert PAIR.0 == [1] && (PAIR.1).len() == 2 && PAIR.1[1] == 3",
    ));
}

#[test]
fn split_at_divides_a_byte_string_into_two_byte_strings() {
    holds(&[
        "b\"hello\".split_at::<2>().0 == b\"he\" && b\"hello\".split_at::<2>().1 == b\"llo\"",
        "b\"hello\".split_at::<0>().0 == b\"\" && b\"hello\".split_at::<0>().1 == b\"hello\"",
        "b\"hello\".split_at::<5>().0 == b\"hello\" && b\"hello\".split_at::<5>().1 == b\"\"",
        "b\"\".split_at::<0>().0 == b\"\" && b\"\".split_at::<0>().1.len() == 0",
        "b\"hello\".split_at::<2>().0.len() == 2 && b\"hello\".split_at::<2>().1.len() == 3",
        "b\"hello\".split_at::<2>().0.concat(b\"hello\".split_at::<2>().1) == b\"hello\"",
        "b\"ab12\".split_at::<2>().0.is_ascii_alphabetic() && b\"ab12\".split_at::<2>().1.is_ascii_digit()",
        "b\"hello\".split_at::<1>().1.split_at::<1>().0 == b\"e\" && b\"hello\".split_at::<4>().1[0] == 'o'",
    ]);
    accepted(concat!(
        "const fn parts() -> u32 {\n",
        "  let (head, tail) = b\"hello\".split_at::<2>()\n",
        "  let whole = head.concat(tail)\n",
        "  let pair = b\"hello\".split_at::<4>()\n",
        "  if whole == b\"hello\" && head.is_ascii_alphabetic() && pair.1 == b\"o\" {\n",
        "    head.len() * 10 + tail.len() + (pair.0).len() * 100\n",
        "  } else {\n",
        "    0\n",
        "  }\n",
        "}\n",
        "const fn edge() -> bool {\n",
        "  let (none, all) = b\"hi\".split_at::<0>()\n",
        "  let (every, empty) = b\"hi\".split_at::<2>()\n",
        "  none.len() == 0 && all == b\"hi\" && every == all && empty == none\n",
        "}\n",
        "const assert parts() == 423 && edge()\n",
        "const HALVES = b\"hello\".split_at::<2>()\n",
        "const assert HALVES.0 == b\"he\" && (HALVES.1).len() == 3 && HALVES.1 == b\"llo\"",
    ));
}

#[test]
fn split_at_rejects_out_of_range_counts_and_bad_calls() {
    for (declaration, message) in [
        (
            "const K = A.split_at::<0>()",
            "would produce a zero-length array",
        ),
        (
            "const K = A.split_at::<3>()",
            "would produce a zero-length array",
        ),
        (
            "const K = A.split_at::<4>()",
            "`.split_at::<4>()` is out of bounds for length 3",
        ),
        (
            "const K = PS.split_at::<0>()",
            "would produce a zero-length array",
        ),
        (
            "const K = G.split_at::<3>()",
            "would produce a zero-length array",
        ),
        (
            "const K = b\"hello\".split_at::<6>()",
            "`.split_at::<6>()` is out of bounds for length 5",
        ),
        (
            "const K = b\"\".split_at::<1>()",
            "`.split_at::<1>()` is out of bounds for length 0",
        ),
        (
            "const K = A.split_at()",
            "expects 1 const argument(s), found 0",
        ),
        (
            "const K = A.split_at::<1, 2>()",
            "expects 1 const argument(s), found 2",
        ),
        (
            "const K = A.split_at::<1>(0)",
            "expects 0 argument(s), found 1",
        ),
        (
            "const K = (5 as u32).split_at::<1>()",
            "requires a constant array or byte string receiver",
        ),
        (
            "const K = C.split_at::<1>()",
            "requires a constant array or byte string receiver",
        ),
    ] {
        rejected(declaration, message);
    }
    invalid("const K = P.split_at::<1>()");
    rejected(
        "const fn f(a: [u32; 3]) -> u32 {\n  let (lo, hi) = a.split_at::<3>()\n  lo[0]\n}\nconst K: u32 = f(A)",
        "would produce a zero-length array",
    );
    rejected(
        "const fn f(a: [u32; 3]) -> u32 {\n  a.skip::<4>()[0]\n}\nconst K: u32 = f(A)",
        "is out of bounds for length 3",
    );
}

#[test]
fn skip_and_split_at_work_on_symbolic_length_arrays() {
    accepted(concat!(
        "const fn tail<const N: u32>(a: [u32; N]) -> u32 {\n",
        "  a.skip::<1>().sum()\n",
        "}\n",
        "const fn whole<const N: u32>(a: [u32; N]) -> [u32; N] {\n",
        "  a.skip::<0>()\n",
        "}\n",
        "const fn halves<const N: u32>(a: [u32; N]) -> u32 {\n",
        "  let (lo, hi) = a.split_at::<1>()\n",
        "  lo.sum() * 100 + hi.sum() + a.split_at::<2>().0.len()\n",
        "}\n",
        "const fn body<const N: u32>(a: [u8; N]) -> bool {\n",
        "  a.skip::<1>().is_ascii_digit() && a.split_at::<1>().0.is_ascii_alphabetic()\n",
        "}\n",
        "const fn first<const N: u32>(ps: [Point; N]) -> u32 {\n",
        "  ps.skip::<1>()[0].x + ps.split_at::<1>().1[0].y\n",
        "}\n",
        "const assert tail::<3>(A) == 5 && whole::<3>(A) == A && halves::<3>(A) == 107\n",
        "const assert tail::<4>([1, 2, 3, 4]) == 9 && halves::<4>([1, 2, 3, 4]) == 111\n",
        "const assert body::<3>([0x61, 0x31, 0x32]) && !body::<3>([0x31, 0x61, 0x32])\n",
        "const assert first::<4>(PS) == 7",
    ));
    rejected(
        "const fn f<const N: u32>(a: [u32; N]) -> u32 {\n  a.split_at::<0>().1[0]\n}\nconst K: u32 = f::<3>(A)",
        "would produce a zero-length array",
    );
    rejected(
        "const fn f<const N: u32>(a: [u32; N]) -> u32 {\n  a.skip::<N>().len()\n}\nconst K: u32 = f::<3>(A)",
        "would produce a zero-length array",
    );
    rejected(
        "const fn f<const N: u32>(a: [u32; N]) -> u32 {\n  a.skip::<5>().len()\n}\nconst K: u32 = f::<3>(A)",
        "is out of bounds for length 3",
    );
}

#[test]
fn ascii_predicates_match_rust_on_every_boundary_byte() {
    for (name, expected) in PREDICATES {
        let scalars: Vec<String> = BOUNDARIES
            .iter()
            .map(|b| format!("({b} as u8).{name}() == {}", expected(b)))
            .collect();
        for group in scalars.chunks(9) {
            holds(&[&group.join(" && ")]);
        }
        let singles: Vec<String> = BOUNDARIES
            .iter()
            .map(|b| format!("[{b} as u8].{name}() == {}", expected(b)))
            .collect();
        for group in singles.chunks(9) {
            holds(&[&group.join(" && ")]);
        }
        let all: Vec<String> = (0u16..=255)
            .filter(|b| expected(&(*b as u8)))
            .map(|b| b.to_string())
            .collect();
        accepted(&format!(
            "const HITS: [u8; {}] = [{}]\nconst assert HITS.{name}()",
            all.len(),
            all.join(", ")
        ));
        holds(&[&format!(
            "b\"\".{name}() && b\"abc\".skip::<3>().{name}() && !b\"a \".{name}() && !b\"\\x0b\".{name}() && !b\"\\xff\".{name}()"
        )]);
    }
}

#[test]
fn ascii_predicates_classify_scalars_arrays_and_byte_strings() {
    holds(&[
        "b\"0123456789\".is_ascii_digit() && !b\"12a\".is_ascii_digit() && ('7' as u8).is_ascii_digit()",
        "b\"azAZ\".is_ascii_alphabetic() && !b\"a1\".is_ascii_alphabetic() && C.is_ascii_alphabetic()",
        "b\"az09AZ\".is_ascii_alphanumeric() && !b\"a_1\".is_ascii_alphanumeric()",
        "b\"09afAF\".is_ascii_hexdigit() && !b\"0g\".is_ascii_hexdigit() && !b\"G\".is_ascii_hexdigit()",
        "b\"AZ\".is_ascii_uppercase() && !b\"Az\".is_ascii_uppercase() && !C.is_ascii_uppercase()",
        "b\"az\".is_ascii_lowercase() && !b\"aZ\".is_ascii_lowercase() && C.is_ascii_lowercase()",
        "b\" \\t\\n\\r\\x0c\".is_ascii_whitespace() && !b\" \\x0b\".is_ascii_whitespace()",
        "!(0x0B as u8).is_ascii_whitespace() && (0x0C as u8).is_ascii_whitespace() && (0x20 as u8).is_ascii_whitespace()",
        "BY.take::<2>().is_ascii_alphabetic() && !BY.is_ascii_alphabetic() && BY.skip::<2>().take::<1>().is_ascii_digit()",
        "BY[0].is_ascii_uppercase() && BY[1].is_ascii_lowercase() && BY[2].is_ascii_digit() && BY[3].is_ascii_whitespace()",
        "BY.first().is_ascii_hexdigit() && BY.to_ascii_uppercase().take::<2>().is_ascii_uppercase()",
        "[0x41 as u8, 0x5A].is_ascii_uppercase() && ![0x41 as u8, 0x5B].is_ascii_uppercase()",
        "C.to_ascii_uppercase().is_ascii_uppercase() && C.is_ascii_hexdigit() && !C.is_ascii_digit()",
    ]);
    accepted(concat!(
        "const fn digits<const N: u32>(a: [u8; N]) -> bool {\n",
        "  a.is_ascii_digit()\n",
        "}\n",
        "const fn class(c: u8) -> u32 {\n",
        "  if c.is_ascii_digit() { 1 } else if c.is_ascii_uppercase() { 2 } else if c.is_ascii_lowercase() { 3 } else if c.is_ascii_whitespace() { 4 } else { 0 }\n",
        "}\n",
        "const fn word(c: u8) -> bool {\n",
        "  let ok: bool = c.is_ascii_alphanumeric()\n",
        "  ok && c.is_ascii_hexdigit() == c.is_ascii_hexdigit() && c.is_ascii_alphabetic()\n",
        "}\n",
        "const assert digits::<3>([0x30, 0x35, 0x39]) && !digits::<2>([0x30, 0x2F])\n",
        "const assert class('5') == 1 && class('Q') == 2 && class('q') == 3 && class(' ') == 4 && class(0x0B) == 0\n",
        "const assert word('k') && !word('5') && !word('-')",
    ));
}

#[test]
fn ascii_predicates_reject_other_receivers_and_arguments() {
    for (name, _) in PREDICATES {
        for receiver in [
            "65",
            "b\"hi\"[0]",
            "(65 as i8)",
            "(65 as u16)",
            "(65 as u32)",
            "(65 as u64)",
            "(65 as i64)",
            "WD",
            "B",
            "W",
            "I",
            "PS",
            "G",
            "A",
            "[65, 66]",
        ] {
            rejected(
                &format!("const K = {receiver}.{name}()"),
                "requires a u8, [u8; N], or byte string receiver",
            );
        }
        invalid(&format!("const K = P.{name}()"));
        invalid(&format!("const K = Mode::Fast.{name}()"));
        rejected(
            &format!("const K = C.{name}(1)"),
            "expects 0 argument(s), found 1",
        );
        rejected(
            &format!("const K = BY.{name}(BY)"),
            "expects 0 argument(s), found 1",
        );
        rejected(
            &format!("const K = C.{name}::<1>()"),
            "takes no const arguments",
        );
        rejected(
            &format!("const fn f(u: u32) -> bool {{\n  u.{name}()\n}}\nconst K: bool = f(1)"),
            "requires a u8, [u8; N], or byte string receiver",
        );
        rejected(
            &format!("const fn f(w: [u16; 2]) -> bool {{\n  w.{name}()\n}}\nconst K: bool = f(W)"),
            "requires a u8, [u8; N], or byte string receiver",
        );
    }
}
