#![doc = "Edition 2027 const built-ins v7: set, swap, fill, is_ascii, to_ascii_uppercase, to_ascii_lowercase and eq_ignore_ascii_case."]
use recant_ast::diag::Code;
use recant_syntax::parse_checked;

const TYPES: &str = concat!(
    "edition \"2027\"\n",
    "struct Point { x: u32, y: u32 }\n",
    "enum Mode { Fast, Slow }\n",
    "const A: [u32; 3] = [1, 2, 3]\n",
    "const BY: [u8; 4] = [0x41, 0x62, 0x80, 0xFF]\n",
    "const W: [u16; 2] = [0x41, 0x61]\n",
    "const I: [i8; 2] = [0x41, 0x61]\n",
    "const G: [[u8; 2]; 2] = [[1, 2], [3, 4]]\n",
    "const PS: [Point; 2] = [Point { x: 1, y: 2 }, Point { x: 3, y: 4 }]\n",
    "const TS: [(u8, u16); 2] = [(1, 10), (2, 20)]\n",
    "const MS: [Mode; 2] = [Mode::Fast, Mode::Slow]\n",
    "const P: Point = Point { x: 1, y: 2 }\n",
    "const T: (u8, u16) = (1, 2)\n",
    "const B: bool = true\n",
    "const C: u8 = 0x61\n",
    "const U16: u16 = 0x61\n",
    "const WD: word = 0x61\n",
);

fn source(declaration: &str) -> String {
    format!("{TYPES}{declaration}\nout: u32\nfn main() {{\n  out += 1\n}}\n")
}

fn holds(assertions: &[&str]) {
    for assertion in assertions {
        let program = source(&format!("const assert {assertion}"));
        parse_checked(&program).unwrap_or_else(|e| panic!("{assertion}\n{e:?}"));
    }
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
fn set_replaces_one_element_and_keeps_the_sequence_type() {
    holds(&[
        "A.set(0, 9) == [9, 2, 3] && A.set(2, 9) == [1, 2, 9] && A.set(1, 2) == A",
        "A.set(1, 7).len() == 3 && A.set(1, 7).sum() == 11 && A == [1, 2, 3]",
        "A.set(2 as u8, 5) == [1, 2, 5] && A.set(1 as i32, 5) == [1, 5, 3]",
        "BY.set(0, 0x7A) == [0x7A, 0x62, 0x80, 0xFF] && BY.set(3, 255)[3] == 255 && BY.set(1, C)[1] == 0x61",
        "b\"abc\".set(0, 'Z') == b\"Zbc\" && b\"abc\".set(2, 0) == b\"ab\\0\" && b\"abc\".set(1, 255)[1] == 255",
        "b\"abc\".set(1, C) == b\"aac\" && b\"abc\".set(1, WD) == b\"aac\" && b\"abc\".set(0, 'x').len() == 3",
        "G.set(0, [9, 8]) == [[9, 8], [3, 4]] && G.set(1, G[0]) == [[1, 2], [1, 2]]",
        "PS.set(0, Point { x: 7, y: 8 })[0].x == 7 && PS.set(0, Point { x: 7, y: 8 })[1].y == 4",
        "PS.set(1, P)[1].x == 1 && PS.set(1, P).len() == 2",
        "TS.set(1, (5, 50))[1].0 == 5 && TS.set(1, (5, 50))[1].1 == 50 && TS.set(1, T)[0].1 == 10",
        "MS.set(0, Mode::Slow)[0] == Mode::Slow && MS.set(1, Mode::Fast)[1] == Mode::Fast",
        "[1, 2, 3].set(1, 9) == [1, 9, 3] && [1 as u8, 2].set(1, 255) == [1, 255]",
    ]);
}

#[test]
fn swap_exchanges_two_elements() {
    holds(&[
        "A.swap(0, 2) == [3, 2, 1] && A.swap(1, 1) == A && A.swap(2, 0) == A.swap(0, 2)",
        "A.swap(0, 1).swap(0, 1) == A && A.swap(0 as u8, 2 as u16) == [3, 2, 1]",
        "BY.swap(0, 3) == [0xFF, 0x62, 0x80, 0x41] && b\"abc\".swap(0, 2) == b\"cba\" && b\"a\".swap(0, 0) == b\"a\"",
        "G.swap(0, 1) == [[3, 4], [1, 2]] && G.swap(1, 1) == G",
        "PS.swap(0, 1)[0].x == 3 && PS.swap(0, 1)[1].y == 2 && TS.swap(0, 1)[0].1 == 20",
        "MS.swap(0, 1)[0] == Mode::Slow && [1, 2].swap(0, 1) == [2, 1]",
        "[Mode::Fast, Mode::Slow].set(0, Mode::Slow)[0] == Mode::Slow && [Mode::Fast, Mode::Slow].fill(Mode::Fast)[1] == Mode::Fast",
    ]);
}

#[test]
fn fill_sets_every_element() {
    holds(&[
        "A.fill(7) == [7, 7, 7] && A.fill(7).len() == 3 && A.fill(0).sum() == 0",
        "BY.fill(0x41) == [0x41, 0x41, 0x41, 0x41] && BY.fill(C).is_ascii()",
        "b\"abc\".fill('z') == b\"zzz\" && b\"\".fill(0) == b\"\" && b\"\".fill(0).len() == 0 && b\"ab\".fill(255)[1] == 255",
        "G.fill([7, 8]) == [[7, 8], [7, 8]] && G.fill(G[1])[0] == [3, 4]",
        "PS.fill(P)[1].x == 1 && PS.fill(Point { x: 9, y: 9 })[0].y == 9 && TS.fill((3, 30))[1].1 == 30",
        "MS.fill(Mode::Slow)[0] == Mode::Slow && [1, 2].fill(5) == [5, 5]",
    ]);
}

#[test]
fn ascii_predicates_and_case_maps_match_rust() {
    holds(&[
        "C.is_ascii() && (0x7F as u8).is_ascii() && !(0x80 as u8).is_ascii() && !(0xFF as u8).is_ascii() && (0 as u8).is_ascii()",
        "b\"\".is_ascii() && b\"hello\".is_ascii() && !b\"h\\x80\".is_ascii() && !b\"\\xFF\".is_ascii()",
        "!BY.is_ascii() && BY.take::<2>().is_ascii() && [0x41 as u8, 0x7F].is_ascii() && !G[0].set(0, 200).is_ascii()",
        "C.to_ascii_uppercase() == 0x41 && ('A' as u8).to_ascii_lowercase() == 'a' && ('z' as u8).to_ascii_uppercase() == 'Z'",
        "('@' as u8).to_ascii_lowercase() == '@' && ('[' as u8).to_ascii_lowercase() == '[' && ('`' as u8).to_ascii_uppercase() == '`' && ('{' as u8).to_ascii_uppercase() == '{'",
        "(0x80 as u8).to_ascii_uppercase() == 0x80 && (0xFF as u8).to_ascii_lowercase() == 0xFF && (0xE1 as u8).to_ascii_uppercase() == 0xE1",
        "b\"Hello, World\".to_ascii_uppercase() == b\"HELLO, WORLD\" && b\"Hello, World\".to_ascii_lowercase() == b\"hello, world\"",
        "b\"\".to_ascii_uppercase() == b\"\" && b\"a\\x80\\xFFz\".to_ascii_uppercase() == b\"A\\x80\\xFFZ\"",
        "BY.to_ascii_uppercase() == [0x41, 0x42, 0x80, 0xFF] && BY.to_ascii_lowercase() == [0x61, 0x62, 0x80, 0xFF]",
        "BY.to_ascii_lowercase().len() == 4 && G[0].to_ascii_uppercase() == [1, 2]",
    ]);
}

#[test]
fn eq_ignore_ascii_case_compares_bytes_and_sequences() {
    holds(&[
        "('a' as u8).eq_ignore_ascii_case('A') && (97 as u8).eq_ignore_ascii_case(65 as u8) && C.eq_ignore_ascii_case(C)",
        "!('a' as u8).eq_ignore_ascii_case('B') && !('@' as u8).eq_ignore_ascii_case('`') && !('[' as u8).eq_ignore_ascii_case('{')",
        "!(0xC0 as u8).eq_ignore_ascii_case(0xE0) && (0xFF as u8).eq_ignore_ascii_case(255) && C.eq_ignore_ascii_case(WD)",
        "b\"Hello\".eq_ignore_ascii_case(b\"hELLO\") && !b\"Hello\".eq_ignore_ascii_case(b\"Hellp\") && b\"\".eq_ignore_ascii_case(b\"\")",
        "!b\"Hello\".eq_ignore_ascii_case(b\"Hell\") && !b\"\".eq_ignore_ascii_case(b\"a\") && !b\"ab\".eq_ignore_ascii_case(b\"abc\")",
        "BY.eq_ignore_ascii_case([0x61 as u8, 0x42, 0x80, 0xFF]) && !BY.eq_ignore_ascii_case([0x61 as u8, 0x42, 0x80, 0xDF])",
        "!BY.eq_ignore_ascii_case(G[0]) && BY.take::<2>().eq_ignore_ascii_case(b\"aB\") && b\"Ab\".eq_ignore_ascii_case(BY.take::<2>())",
        "!b\"\\xC0\".eq_ignore_ascii_case(b\"\\xE0\") && b\"\\xC0\".eq_ignore_ascii_case(b\"\\xC0\")",
    ]);
}

#[test]
fn methods_chain_and_work_in_const_fn_bodies() {
    holds(&[
        "b\"ab\".set(0, 'Z').swap(0, 1).to_ascii_lowercase() == b\"bz\"",
        "b\"ab\".to_ascii_uppercase().len() == 2 && b\"ab\".fill('Q').to_ascii_lowercase().eq_ignore_ascii_case(b\"QQ\")",
        "A.set(0, 9).reverse() == [3, 2, 9] && A.fill(2).swap(0, 1).set(2, 5).sum() == 9",
        "BY.set(2, 'c').set(3, 'd').to_ascii_uppercase().is_ascii() && BY.swap(0, 1).first() == 0x62",
        "A.set(0, 5).concat(A.swap(0, 2)) == [5, 2, 3, 3, 2, 1] && A.set(1, 4).sort() == [1, 3, 4]",
    ]);
    let program = source(concat!(
        "const UP = b\"shout\".to_ascii_uppercase()\n",
        "const FILLED: [u32; 3] = A.fill(4)\n",
        "const MOVED: [Point; 2] = PS.swap(0, 1)\n",
        "const fn put<const N: u32>(a: [u32; N], i: u32, v: u32) -> [u32; N] { a.set(i, v) }\n",
        "const fn flip<const N: u32>(a: [u8; N]) -> [u8; N] { a.swap(0, N - 1).to_ascii_uppercase() }\n",
        "const fn blank<const N: u32>(a: [Point; N], p: Point) -> [Point; N] { a.fill(p) }\n",
        "const fn same<const N: u32>(a: [u8; N], b: [u8; N]) -> bool { a.eq_ignore_ascii_case(b) && a.is_ascii() }\n",
        "const fn shout(c: u8) -> u8 { if c.is_ascii() { c.to_ascii_uppercase() } else { c } }\n",
        "const fn title(s: [u8; 4]) -> [u8; 4] {\n",
        "  let low = s.to_ascii_lowercase()\n",
        "  let head = low[0].to_ascii_uppercase()\n",
        "  let mut out = low.set(0, head)\n",
        "  out = out.swap(1, 1)\n",
        "  out\n",
        "}\n",
        "const fn sorted(a: [u32; 3]) -> [u32; 3] {\n",
        "  let mut r = a\n",
        "  for i in 0..3 {\n",
        "    for j in 0..2 {\n",
        "      if r[j] > r[j + 1] { r = r.swap(j, j + 1) }\n",
        "    }\n",
        "  }\n",
        "  r\n",
        "}\n",
        "const fn bytes() -> u32 { b\"xy\".set(0, 'A').swap(0, 1).fill('q').len() }\n",
        "const fn pairs(t: [(u8, u16); 2]) -> u16 { t.set(0, (9, 90)).swap(0, 1)[1].1 }\n",
        "const assert UP == b\"SHOUT\" && FILLED == [4, 4, 4] && MOVED[0].x == 3\n",
        "const assert put::<3>([1, 2, 3], 1, 8) == [1, 8, 3] && put([1, 2], 0, 8) == [8, 2]\n",
        "const assert flip::<3>([0x61, 0x62, 0x63]) == [0x43, 0x42, 0x41]\n",
        "const assert blank::<2>(PS, P)[1].y == 2\n",
        "const assert same::<2>([0x41, 0x62], [0x61, 0x42]) && !same::<1>([0x80], [0x80])\n",
        "const assert shout('a') == 'A' && shout(0xE1) == 0xE1\n",
        "const assert title([0x41, 0x42, 0x43, 0x44]) == [0x41, 0x62, 0x63, 0x64]\n",
        "const assert sorted([3, 1, 2]) == [1, 2, 3] && bytes() == 2 && pairs(TS) == 90\n",
    ));
    parse_checked(&program).unwrap_or_else(|e| panic!("{e:?}"));
}

#[test]
fn out_of_bounds_and_non_integer_indices_are_rejected() {
    for (declaration, message) in [
        (
            "const K = A.set(3, 1)",
            "index 3 is out of bounds for length 3",
        ),
        ("const K = A.set(-1, 1)", "index -1 is out of bounds"),
        ("const K = A.set(4294967296, 1)", "is out of bounds"),
        (
            "const K = b\"ab\".set(2, 1)",
            "index 2 is out of bounds for length 2",
        ),
        (
            "const K = b\"\".set(0, 1)",
            "index 0 is out of bounds for length 0",
        ),
        ("const K = BY.set(-1 as i8, 1)", "index -1 is out of bounds"),
        ("const K = A.swap(0, 3)", "index 3 is out of bounds"),
        ("const K = A.swap(3, 0)", "index 3 is out of bounds"),
        ("const K = A.swap(-1, 0)", "index -1 is out of bounds"),
        ("const K = b\"ab\".swap(0, 2)", "index 2 is out of bounds"),
        ("const K = b\"\".swap(0, 0)", "index 0 is out of bounds"),
        ("const K = PS.swap(0, 2)", "index 2 is out of bounds"),
        ("const K = A.set(B, 1)", "requires an integer index"),
        ("const K = A.set(A, 1)", "requires an integer index"),
        ("const K = A.swap(P, 0)", "requires an integer index"),
        ("const K = A.swap(0, b\"a\")", "requires an integer index"),
        (
            "const K = b\"ab\".swap(true, 0)",
            "requires an integer index",
        ),
        (
            "const fn f(a: [u32; 2], i: bool) -> [u32; 2] { a.set(i, 1) }",
            "requires an integer index",
        ),
        (
            "const fn f(a: [u32; 2], i: [u32; 2]) -> [u32; 2] { a.swap(0, i) }",
            "requires an integer index",
        ),
        (
            "const fn f(a: [u32; 2], p: Point) -> [u32; 2] { a.set(p, 1) }",
            "requires an integer index",
        ),
        (
            "const fn f(a: [u32; 2], i: u32) -> [u32; 2] { a.set(i, 1) }\nconst K = f([1, 2], 2)",
            "index 2 is out of bounds for length 2",
        ),
        (
            "const fn f(i: u32) -> u32 { b\"\".set(i, 1).len() }\nconst K = f(0)",
            "index 0 is out of bounds for length 0",
        ),
    ] {
        rejected(declaration, message);
    }
}

#[test]
fn wrong_element_types_are_rejected() {
    for declaration in [
        "const K = b\"ab\".set(0, 256)",
        "const K = b\"ab\".set(0, -1)",
        "const K = b\"ab\".set(0, U16)",
        "const K = b\"ab\".set(0, 1 as i8)",
        "const K = b\"ab\".set(0, true)",
        "const K = b\"ab\".set(0, b\"a\")",
        "const K = b\"ab\".fill(256)",
        "const K = b\"ab\".fill(-1)",
        "const K = b\"ab\".fill(U16)",
        "const K = b\"\".fill(256)",
        "const K = BY.set(0, 256)",
        "const K = BY.set(0, -1)",
        "const K = BY.set(0, U16)",
        "const K = BY.set(0, 1 as i8)",
        "const K = BY.fill(256)",
        "const K = BY.fill(-1)",
        "const K = BY.fill(1 as u16)",
        "const K = A.set(0, C)",
        "const K = A.set(0, true)",
        "const K = A.set(0, P)",
        "const K = A.set(0, [1, 2, 3])",
        "const K = A.fill(B)",
        "const K = A.fill(A)",
        "const K = W.set(0, 65536)",
        "const K = I.fill(128)",
        "const K = G.set(0, 1)",
        "const K = G.set(0, [1, 2, 3])",
        "const K = G.set(0, [1, 256])",
        "const K = G.fill([1 as u16, 2])",
        "const K = PS.set(0, 1)",
        "const K = PS.set(0, T)",
        "const K = PS.fill([1, 2])",
        "const K = TS.set(0, P)",
        "const K = TS.set(0, (1, 2, 3))",
        "const K = TS.fill((1 as u16, 2 as u16))",
        "const K = MS.set(0, 1 as u8)",
        "const K = MS.fill(P)",
        "const K = [1 as u8, 2].set(1, 7 as u16)",
        "const K = [1 as u8, 2].set(1, 256)",
        "const K = [1, 2].set(0, true)",
        "const K = [1, 2].fill(P)",
        "const K = [Mode::Fast, Mode::Slow].set(0, 5)",
        "const K = [Mode::Fast, Mode::Slow].fill(1 as u8)",
        "const K = [Mode::Fast, Mode::Slow].set(0, B)",
        "const K = [1, 2].set(0, Mode::Fast)",
        "const fn f(a: [u8; 2], v: u16) -> [u8; 2] { a.set(0, v) }",
        "const fn f(a: [u32; 2], v: bool) -> [u32; 2] { a.fill(v) }",
        "const fn f(v: i8) -> u32 { b\"ab\".set(0, v).len() }",
        "const fn f(a: [Point; 2], v: u32) -> [Point; 2] { a.set(0, v) }",
        "const fn f<const N: u32>(a: [u8; N], v: u16) -> [u8; N] { a.fill(v) }",
    ] {
        invalid(declaration);
    }
}

#[test]
fn updates_require_a_sequence_receiver() {
    for method in ["set(0, 1)", "swap(0, 1)", "fill(1)"] {
        for receiver in ["5", "C", "(5 as u32)", "WD", "B"] {
            rejected(
                &format!("const K = {receiver}.{method}"),
                "requires a constant array or byte string receiver",
            );
        }
        for receiver in ["P", "T", "Mode::Fast", "MS[0]"] {
            invalid(&format!("const K = {receiver}.{method}"));
        }
        rejected(
            &format!("const fn f(x: u32) -> u32 {{ x.{method} }}"),
            "requires a constant array or byte string receiver",
        );
    }
}

#[test]
fn ascii_methods_require_byte_receivers() {
    for method in [
        "is_ascii()",
        "to_ascii_uppercase()",
        "to_ascii_lowercase()",
        "eq_ignore_ascii_case(65)",
    ] {
        for receiver in [
            "65",
            "(65 as i8)",
            "U16",
            "(65 as u32)",
            "(65 as i32)",
            "(65 as u64)",
            "(65 as i64)",
            "WD",
            "B",
            "W",
            "I",
            "A",
            "G",
            "PS",
            "TS",
            "MS",
            "[65, 66]",
        ] {
            rejected(
                &format!("const K = {receiver}.{method}"),
                "requires a u8, [u8; N], or byte string receiver",
            );
        }
        for receiver in ["P", "T", "Mode::Fast"] {
            invalid(&format!("const K = {receiver}.{method}"));
        }
        for parameter in [
            "i8",
            "u16",
            "u32",
            "i32",
            "u64",
            "i64",
            "word",
            "bool",
            "[u16; 2]",
            "[i8; 2]",
            "[u32; 2]",
            "[Point; 2]",
        ] {
            rejected(
                &format!("const fn f(x: {parameter}) -> u32 {{ let y = x.{method}\n 1 }}"),
                "requires a u8, [u8; N], or byte string receiver",
            );
        }
        rejected(
            &format!("const fn f<const N: u32>(x: [u16; N]) -> u32 {{ let y = x.{method}\n 1 }}"),
            "requires a u8, [u8; N], or byte string receiver",
        );
    }
}

#[test]
fn eq_ignore_ascii_case_checks_its_argument() {
    for argument in ["-1", "256", "U16", "(65 as i8)", "b\"a\"", "BY", "B", "P"] {
        invalid(&format!("const K = C.eq_ignore_ascii_case({argument})"));
    }
    for receiver in ["b\"ab\"", "BY"] {
        for argument in ["C", "65", "W", "I", "A", "G", "PS", "B", "[65, 66]"] {
            rejected(
                &format!("const K = {receiver}.eq_ignore_ascii_case({argument})"),
                "requires a [u8; N] or byte string argument",
            );
        }
    }
    for declaration in [
        "const fn f(c: u8, o: u16) -> bool { c.eq_ignore_ascii_case(o) }",
        "const fn f(c: u8, o: [u8; 1]) -> bool { c.eq_ignore_ascii_case(o) }",
        "const fn f(c: [u8; 2], o: u8) -> bool { c.eq_ignore_ascii_case(o) }",
        "const fn f(c: [u8; 2], o: [u16; 2]) -> bool { c.eq_ignore_ascii_case(o) }",
        "const fn f(o: [i8; 2]) -> bool { b\"ab\".eq_ignore_ascii_case(o) }",
    ] {
        invalid(declaration);
    }
}

#[test]
fn const_arguments_and_wrong_arity_are_rejected() {
    for call in [
        "A.set::<1>(0, 1)",
        "A.swap::<1>(0, 1)",
        "A.fill::<1>(1)",
        "C.is_ascii::<1>()",
        "C.to_ascii_uppercase::<1>()",
        "b\"a\".to_ascii_lowercase::<1>()",
        "C.eq_ignore_ascii_case::<1>(C)",
    ] {
        rejected(&format!("const K = {call}"), "takes no const arguments");
    }
    for (call, message) in [
        ("A.set(0)", "expects 2 argument(s), found 1"),
        ("A.set(0, 1, 2)", "expects 2 argument(s), found 3"),
        ("A.set()", "expects 2 argument(s), found 0"),
        ("A.swap(0)", "expects 2 argument(s), found 1"),
        ("b\"ab\".swap(0, 1, 1)", "expects 2 argument(s), found 3"),
        ("A.fill()", "expects 1 argument(s), found 0"),
        ("A.fill(1, 2)", "expects 1 argument(s), found 2"),
        ("C.is_ascii(1)", "expects 0 argument(s), found 1"),
        ("C.to_ascii_uppercase(1)", "expects 0 argument(s), found 1"),
        (
            "b\"a\".to_ascii_lowercase(1)",
            "expects 0 argument(s), found 1",
        ),
        ("C.eq_ignore_ascii_case()", "expects 1 argument(s), found 0"),
        (
            "C.eq_ignore_ascii_case(C, C)",
            "expects 1 argument(s), found 2",
        ),
    ] {
        rejected(&format!("const K = {call}"), message);
    }
}
